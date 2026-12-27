// SPDX-License-Identifier: MPL-2.0
use alloc::{sync::Arc, vec, vec::Vec};
use core::{
    num::{NonZeroU8, NonZeroU64},
    sync::atomic::{AtomicU64, Ordering},
};
use top_cheats::{Patch, Patches, Support};
use top_core::{
    CdMedia, CdSector, CdTrack,
    tdo::{PREGAP_FRAMES, ROM_LEN, TdoController, TdoProfile},
};
use top_host_api::{AudioSink, Effect, EffectSink, Parity, PcmBatch};

use super::*;
use crate::WriteAck;

mod enhance;
mod live_debug;

const SRAM_BYTE: usize = 0x100;
const TEST_VALUE: u8 = 0x5a;

fn fixture_firmware(marker: u8) -> TdoFirmware {
    // Poll CLIO VCNT.F0 until the odd field, then write one SlowBus word.
    // The first field is empty, so this write can occur first in prediction.
    let words = [
        0xe59f_001c_u32, // ldr r0, vcnt
        0xe59f_101c,     // ldr r1, sram
        0xe3a0_205a,     // mov r2, #0x5a
        0xe590_3000,     // poll: ldr r3, [r0]
        0xe313_0b02,     // tst r3, #0x800
        0x0aff_fffc,     // beq poll
        0xe581_2000,     // str r2, [r1]
        0xeaff_fffe,     // b .
        u32::from(marker),
        0x0340_0034,
        0x0314_0400,
    ];
    firmware(&words)
}

fn firmware(words: &[u32]) -> TdoFirmware {
    let mut rom = vec![0; ROM_LEN].into_boxed_slice();
    for (slot, word) in rom.chunks_exact_mut(4).zip(words) {
        slot.copy_from_slice(&word.to_be_bytes());
    }
    TdoFirmware::synthetic(rom, None).unwrap()
}

fn disc(marker: u8) -> TdoDisc {
    let tracks = vec![CdTrack {
        start: 0,
        index_one: PREGAP_FRAMES,
        data: false,
    }];
    let lead_out = PREGAP_FRAMES + 2;
    let mut sectors = Vec::new();
    for _ in 0..lead_out {
        sectors.push(CdSector {
            raw: [marker; 2352],
            subcode: [0; 96],
        });
    }
    let media = CdMedia::try_new(tracks.into_boxed_slice(), lead_out)
        .unwrap()
        .with_sectors(sectors.into_boxed_slice())
        .unwrap();
    TdoDisc::from_media(media).unwrap()
}

fn boot(marker: u8, disc: Option<TdoDisc>, initial: Option<&[u8]>, instance: u64) -> TdoSession {
    TdoSession::boot(
        TdoConfig::default(),
        fixture_firmware(marker),
        disc,
        NonZeroU64::new(instance).unwrap(),
        initial,
    )
    .unwrap()
}

#[derive(Default)]
struct Output {
    first: Option<u64>,
    pcm: Vec<[i16; 2]>,
}

impl AudioSink for Output {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.first = Some(batch.first);
        self.pcm.extend_from_slice(batch.frames);
    }
}

struct IgnoreEffects;

impl EffectSink for IgnoreEffects {
    fn stage(&mut self, _: Effect) {}
}

fn run(session: &mut TdoSession, phase: ExecutionPhase) -> (Option<FrameDigests>, Output) {
    let mut audio = Output::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut IgnoreEffects,
    };
    assert_eq!(
        session.run_frame(
            RunControl {
                video: true,
                audio: true,
                audio_never_needed: false,
                phase,
            },
            &mut out
        ),
        RunOutcome::FrameDone
    );
    if phase == ExecutionPhase::Retained {
        assert!(matches!(out.video, VideoOut::Software(_)));
    }
    (session.digests(), audio)
}

struct Sink(Vec<u8>);

impl StateSink for Sink {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

#[test]
fn ram_cheats_apply_at_field_start_and_survive_state_load_and_rewind() {
    let mut session = boot(0, None, None, 1);
    let clean = session.save_bytes(StateContext::SameBinary).unwrap();
    let support = session.set_cheats(Patches::from_patches([
        Patch::RamByte {
            address: 0x10,
            value: 0x5a,
        },
        Patch::RamWord {
            address: 0x0020_0000,
            value: 0xabcd,
        },
    ]));
    assert!(support.ram && !support.rom);
    assert_eq!(session.gate.outside_writes, 1);
    assert_eq!(session.save_bytes(StateContext::SameBinary).unwrap(), clean);
    assert_eq!(session.system.tdo_dram()[0x10], 0);

    session.run_to_cut(Time::tdo(1)).unwrap();
    assert!(session.system.tdo_overlay_active());
    assert_eq!(session.system.tdo_dram()[0x10], 0x5a);
    assert_eq!(&session.system.tdo_vram()[..2], &[0xab, 0xcd]);
    // Completing a partial field must not apply the cheats a second time.
    assert!(session.system.tdo_write_host_ram(0x10, &[0]));
    run(&mut session, ExecutionPhase::Retained);
    assert_eq!(session.system.tdo_dram()[0x10], 0);

    session
        .load_bytes(StateContext::SameBinary, &clean)
        .unwrap();
    assert_eq!(session.system.tdo_dram()[0x10], 0);
    assert_eq!(&session.system.tdo_vram()[..2], &[0, 0]);
    assert!(session.configure_rewind(24 * 1024 * 1024, 4));
    let _ = session.capture_rewind().unwrap();
    run(&mut session, ExecutionPhase::Retained);
    assert_eq!(session.system.tdo_dram()[0x10], 0x5a);
    let _ = session.capture_rewind().unwrap();
    session.rewind(1).unwrap();
    assert_eq!(session.system.tdo_dram()[0x10], 0);
    run(&mut session, ExecutionPhase::Speculative);
    assert_eq!(session.system.tdo_dram()[0x10], 0x5a);
    assert_eq!(&session.system.tdo_vram()[..2], &[0xab, 0xcd]);
}

#[test]
fn ram_cheat_installation_validates_the_set_and_taints_the_cold_cut() {
    let mut session = boot(0, None, None, 1);
    let byte = Patch::RamByte {
        address: 0x10,
        value: 0x5a,
    };
    let crossing = Patch::RamWord {
        address: 0x001f_ffff,
        value: 0xabcd,
    };
    assert_eq!(
        session.set_cheats(Patches::from_patches([byte, crossing])),
        Support::NONE
    );
    assert!(session.cheats.is_empty());
    assert_eq!(session.gate.check_entry(session.cut().edge), Ok(()));

    session.gate.enter(IntegrityClaim::Verify);
    assert_eq!(
        session.set_cheats(Patches::from_patches([byte])),
        Support::NONE
    );
    session.gate = IntegrityGate::default();
    assert!(session.set_cheats(Patches::from_patches([byte])).ram);
    assert!(session.set_cheats(Patches::new()).ram);
    assert_eq!(
        session.gate.check_entry(session.cut().edge),
        Err(DebugError::IntegrityRequiresColdBoot),
    );
}

#[test]
fn claims_refuse_active_cheats_on_entry_and_while_held() {
    let byte = Patch::RamByte {
        address: 0x10,
        value: 0x5a,
    };
    let claims = [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ];
    for claim in claims {
        // Active cheat refuses entry with the named IntegrityOption.
        let mut cheated = boot(0, None, None, 1);
        assert!(cheated.set_cheats(Patches::from_patches([byte])).ram);
        assert_eq!(
            cheated.enter_integrity_claim(claim),
            Err(DebugError::IntegrityOption(CLAIM_CHEATS))
        );
        assert_eq!(cheated.gate.active_claim(), None);

        // Clearing the cheat leaves the timeline tainted and no longer hits CLAIM_CHEATS.
        assert!(cheated.set_cheats(Patches::new()).ram);
        assert_eq!(
            cheated.gate.check_entry(cheated.cut().edge),
            Err(DebugError::IntegrityRequiresColdBoot)
        );
        assert_eq!(
            cheated.enter_integrity_claim(claim),
            Err(DebugError::IntegrityOption(TDO_OPEN_FIRMWARE_CLAIM_REFUSAL))
        );

        // Enabling a cheat while the claim is held is refused without dropping the claim.
        let mut held = boot(0, None, None, 1);
        held.gate.enter(claim);
        assert_eq!(
            held.set_cheats(Patches::from_patches([byte])),
            Support::NONE
        );
        assert!(held.cheats().is_empty());
        assert_eq!(held.gate.active_claim(), Some(claim));
    }
}

#[test]
fn state_forms_round_trip_queue_and_reject_corruption_atomically() {
    let mut session = boot(0, Some(disc(0)), None, 1);
    let at = Time::tdo(session.system.next_tdo_field_cut().edge + 1);
    session.submit_input(at, TdoInput::OpenTray).unwrap();
    let hash = session.state_hash().unwrap();
    let token = session
        .save_state(StateContext::SameInstanceManaged, &mut Sink(Vec::new()))
        .unwrap();
    let StateToken::Managed(id) = token else {
        panic!("expected managed Slot")
    };
    let positional = session.save_bytes(StateContext::SameBinary).unwrap();
    let file = session.save_bytes(StateContext::File).unwrap();

    run(&mut session, ExecutionPhase::Retained);
    let now = session.state_hash().unwrap();
    for (context, bytes) in [
        (StateContext::SameBinary, &positional),
        (StateContext::File, &file),
    ] {
        let mut corrupt = bytes.clone();
        let byte = corrupt.len() / 2;
        corrupt[byte] ^= 0x80;
        assert_eq!(
            session.load_bytes(context, &corrupt),
            Err(StateError::Invalid)
        );
        assert_eq!(session.state_hash().unwrap(), now);
        assert!(session.retained_picture().is_some());
        assert_eq!(session.nvram_status(), TdoNvramStatus::Attached);
    }
    session
        .load_state(StateContext::SameInstanceManaged, StateSource::Managed(id))
        .unwrap();
    assert_eq!(session.state_hash().unwrap(), hash);
    assert_eq!(session.pending.front().unwrap().at, at);
    session.release_state(token);
    assert_eq!(
        session.load_state(StateContext::SameInstanceManaged, StateSource::Managed(id)),
        Err(StateError::Invalid)
    );

    for (context, bytes) in [
        (StateContext::SameBinary, &positional),
        (StateContext::File, &file),
    ] {
        run(&mut session, ExecutionPhase::Retained);
        session.load_bytes(context, bytes).unwrap();
        assert_eq!(session.state_hash().unwrap(), hash);
        assert_eq!(session.pending.front().unwrap().at, at);
        let mut foreign = boot(0, Some(disc(1)), None, 2);
        let other_hash = foreign.state_hash().unwrap();
        assert_eq!(
            foreign.load_bytes(context, bytes),
            Err(StateError::Incompatible)
        );
        assert_eq!(foreign.state_hash().unwrap(), other_hash);
    }
}

#[test]
fn a_typed_checkpoint_keeps_the_partial_av_prefix() {
    let mut session = boot(0, None, None, 1);
    let cut = Time::tdo(u64::from(session.system.tdo_timebase().line()) * 4 + 1);
    session.run_to_cut(cut).unwrap();
    let mut checkpoint = session.checkpoint().unwrap();
    let file = session.save_bytes(StateContext::File).unwrap();
    let (digest, pcm) = run(&mut session, ExecutionPhase::Retained);
    assert!(digest.is_some());
    assert_eq!(pcm.first, Some(0));

    session.restore_checkpoint(&mut checkpoint).unwrap();
    let (replayed, restored_pcm) = run(&mut session, ExecutionPhase::Retained);
    assert_eq!(replayed, digest);
    assert_eq!(restored_pcm.pcm, pcm.pcm);

    session.load_bytes(StateContext::File, &file).unwrap();
    let (partial, tail) = run(&mut session, ExecutionPhase::Retained);
    assert!(partial.is_none());
    assert_eq!(
        Some(tail.pcm.as_slice()),
        pcm.pcm.get(pcm.pcm.len() - tail.pcm.len()..)
    );
}

#[test]
fn run_ahead_and_rewind_keep_private_sram_off_the_durable_timeline() {
    let mut session = boot(0, None, None, 1);
    let mut plain = boot(0, None, None, 2);
    session.set_run_ahead(NonZeroU8::new(1)).unwrap();
    assert!(session.configure_rewind(24 * 1024 * 1024, 4));
    let initial = session.export_nvram()[SRAM_BYTE];
    let (predicted, _) = run(&mut session, ExecutionPhase::Retained);
    assert_eq!(run(&mut plain, ExecutionPhase::Retained).0, predicted);
    assert_eq!(plain.state_hash().unwrap(), session.state_hash().unwrap());
    assert_eq!(session.export_nvram()[SRAM_BYTE], initial);
    assert!(session.nvram_write().is_none());
    let _ = session.capture_rewind().unwrap();

    // Prove the predicted field actually performs the guest write.
    let mut retained = session.checkpoint().unwrap();
    run(&mut session, ExecutionPhase::Speculative);
    assert_eq!(session.export_nvram()[SRAM_BYTE], TEST_VALUE);
    assert!(session.nvram_write().is_none());
    session.restore_checkpoint(&mut retained).unwrap();
    let _ = session.capture_rewind().unwrap();

    run(&mut session, ExecutionPhase::Retained);
    assert_eq!(session.export_nvram()[SRAM_BYTE], TEST_VALUE);
    let id = session.nvram_write().unwrap().id();
    assert!(session.acknowledge_nvram(id, WriteAck::Complete));
    let _ = session.capture_rewind().unwrap();
    session.rewind(1).unwrap();
    assert_eq!(session.nvram_status(), TdoNvramStatus::Detached);
    assert_eq!(session.export_nvram()[SRAM_BYTE], initial);
    assert_eq!(session.persisted_nvram()[SRAM_BYTE], TEST_VALUE);
    assert!(session.retained_picture().is_some());
    run(&mut session, ExecutionPhase::Retained);
    assert!(session.nvram_write().is_none());
}

#[test]
fn movie_replays_ports_tray_and_exact_replay_checkpoint() {
    let mut recording = boot(0, Some(disc(0)), None, 1);
    recording.begin_movie().unwrap();
    let first = recording.cut();
    recording
        .submit_input(
            first,
            TdoInput::Controller {
                slot: 1,
                state: Some(TdoController::Mouse {
                    buttons: 3,
                    dx: 21,
                    dy: -54,
                }),
            },
        )
        .unwrap();
    recording.submit_input(first, TdoInput::OpenTray).unwrap();
    let first_digest = run(&mut recording, ExecutionPhase::Retained).0;
    assert_eq!(recording.tray(), (true, false));
    let second = recording.cut();
    recording
        .submit_input(second, TdoInput::CloseEmpty)
        .unwrap();
    let at = Time::tdo(second.edge + 6_000_000);
    recording.submit_input(at, TdoInput::CloseTray).unwrap();
    recording
        .submit_input(
            at,
            TdoInput::Controller {
                slot: 0,
                state: Some(TdoController::Pad { buttons: 0x108 }),
            },
        )
        .unwrap();
    let final_digest = run(&mut recording, ExecutionPhase::Retained).0;
    let final_hash = recording.state_hash().unwrap();
    let movie = recording.finish_movie().unwrap();
    let encoded = movie.encode().unwrap();
    let decoded = Arc::new(TdoMovie::decode(&encoded).unwrap());
    assert_eq!(decoded.entries(), movie.entries());

    let mut replay = boot(0, Some(disc(0)), None, 2);
    replay.play_movie(decoded).unwrap();
    assert_eq!(run(&mut replay, ExecutionPhase::Retained).0, first_digest);
    assert_eq!(replay.tray(), (true, false));
    let mut checkpoint = replay.checkpoint().unwrap();
    assert_eq!(run(&mut replay, ExecutionPhase::Retained).0, final_digest);
    assert!(replay.movie_finished());
    assert_eq!(replay.tray(), (false, true));
    assert_eq!(replay.state_hash().unwrap(), final_hash);
    assert!(replay.nvram_write().is_none());
    replay.restore_checkpoint(&mut checkpoint).unwrap();
    assert!(!replay.movie_finished());
    assert_eq!(run(&mut replay, ExecutionPhase::Replay).0, final_digest);
    assert!(replay.movie_finished());
    assert_eq!(replay.state_hash().unwrap(), final_hash);
}

#[test]
fn durable_writer_retries_only_the_primary_image_after_an_old_file_load() {
    let mut session = boot(0, Some(disc(0)), None, 1);
    let old = session.save_bytes(StateContext::File).unwrap();
    let initial = session.export_nvram()[SRAM_BYTE];
    run(&mut session, ExecutionPhase::Retained);
    run(&mut session, ExecutionPhase::Retained);
    let id = session.nvram_write().unwrap().id();
    session.load_bytes(StateContext::File, &old).unwrap();
    assert_eq!(session.nvram_status(), TdoNvramStatus::Detached);
    assert_eq!(session.export_nvram()[SRAM_BYTE], initial);

    assert!(session.acknowledge_nvram(id, WriteAck::Incomplete));
    let retry = session.nvram_write().unwrap().clone();
    assert_ne!(retry.id(), id);
    assert_eq!(retry.pages()[0].bytes[SRAM_BYTE], TEST_VALUE);
    assert!(session.acknowledge_nvram(retry.id(), WriteAck::Complete));
    assert!(session.nvram_write().is_none());

    let saved = session.persisted_nvram().to_vec();
    let mut reopened = boot(1, Some(disc(1)), Some(&saved), 2);
    assert_eq!(reopened.export_nvram(), saved);
    assert_eq!(tdo_nvram_filename(TdoProfile::Fz1Usa), "tdo-fz1-usa.nvram");
    reopened.nvram_conflict();
    assert_eq!(reopened.nvram_status(), TdoNvramStatus::Conflict);
    run(&mut reopened, ExecutionPhase::Retained);
    assert!(reopened.nvram_write().is_none());
}

#[test]
fn scheduler_profiler_counts_reference_ticks_without_changing_digests() {
    static TICKS: AtomicU64 = AtomicU64::new(0);
    let mut measured = boot(0, None, None, 1);
    let mut plain = boot(0, None, None, 2);
    measured.set_profiling(Some(Callbacks {
        enter: |_| {},
        exit: |_| {},
        work: |stage, count| {
            if stage == Stage::Scheduler {
                TICKS.fetch_add(count, Ordering::Relaxed);
            }
        },
        sampling: None,
        inclusive_regions: false,
    }));
    assert_eq!(
        run(&mut measured, ExecutionPhase::Retained).0,
        run(&mut plain, ExecutionPhase::Retained).0
    );
    assert_eq!(TICKS.load(Ordering::Relaxed), plain.cut().edge);
    assert_eq!(measured.state_hash().unwrap(), plain.state_hash().unwrap());
}

#[test]
fn sampled_3do_field_splits_arm_scheduler_and_video_without_changing_digests() {
    use crate::profile::SampleCallbacks;
    use core::sync::atomic::Ordering::Relaxed;

    static ARM: AtomicU64 = AtomicU64::new(0);
    static GAPS: AtomicU64 = AtomicU64::new(0);
    static DOTS: AtomicU64 = AtomicU64::new(0);
    static SCANOUT: AtomicU64 = AtomicU64::new(0);
    static SCHEDULER: AtomicU64 = AtomicU64::new(0);
    let mut measured = boot(0, None, None, 1);
    let mut plain = boot(0, None, None, 2);
    measured.set_profiling(Some(Callbacks {
        enter: |stage| {
            if stage == Stage::Scheduler {
                SCHEDULER.fetch_add(1, Relaxed);
            }
        },
        exit: |_| {},
        work: |stage, work| {
            if stage == Stage::Video {
                DOTS.fetch_add(work, Relaxed);
            }
        },
        sampling: Some(SampleCallbacks {
            boundary: |_, _| {},
            totals: |stage, segments, work| match stage {
                Stage::TdoArm if segments > 0 => {
                    ARM.fetch_add(work, Relaxed);
                }
                Stage::Scheduler => {
                    GAPS.fetch_add(segments, Relaxed);
                }
                Stage::Video => {
                    SCANOUT.fetch_add(segments, Relaxed);
                }
                _ => {}
            },
        }),
        inclusive_regions: false,
    }));
    let (expected, pcm) = run(&mut plain, ExecutionPhase::Retained);
    let (actual, measured_pcm) = run(&mut measured, ExecutionPhase::Retained);
    assert!(expected.is_some());
    assert_eq!(actual, expected);
    assert_eq!(measured_pcm.pcm, pcm.pcm);
    assert_eq!(measured.state_hash().unwrap(), plain.state_hash().unwrap());
    assert_eq!(SCHEDULER.load(Relaxed), 1);
    assert!(ARM.load(Relaxed) > 0);
    assert!(GAPS.load(Relaxed) > 1);
    assert!(SCANOUT.load(Relaxed) > 1);
    assert_eq!(DOTS.load(Relaxed), 640 * 240);
}

#[test]
fn stock_claims_refuse_synthetic_firmware_and_foreign_input_times() {
    let mut session = boot(0, None, None, 1);
    assert_eq!(
        session.enter_integrity_claim(IntegrityClaim::Verify),
        Err(DebugError::IntegrityOption(TDO_OPEN_FIRMWARE_CLAIM_REFUSAL))
    );
    assert_eq!(
        session.submit_input(Time::md(0), TdoInput::OpenTray),
        Err(EventError::Unsupported)
    );
    assert_eq!(
        session.submit_input(Time::tdo(u64::MAX), TdoInput::OpenTray),
        Err(EventError::Unsupported)
    );
    assert!(session.pending.is_empty());
}

#[test]
fn option_schema_reflects_board_cd_speed_ceilings_and_live_values() {
    let (cats, defs) = tdo_option_schema(TdoProfile::Fz1Usa, TdoFirmwareClass::Stock);
    assert_eq!(cats.len(), 2);
    assert_eq!(cats[0].key, "general");
    assert_eq!(cats[1].key, "video");
    assert_eq!(defs.len(), 4);
    assert_eq!(defs[0].key, TDO_CD_SPEED_KEY);
    assert_eq!(defs[0].values.len(), 5);
    assert_eq!(defs[0].default, "native");
    assert_eq!(defs[1].key, TDO_ARM_CLOCK_KEY);
    assert_eq!(defs[1].values.len(), 8);
    assert_eq!(defs[1].default, "1x");
    assert_eq!(defs[2].key, TDO_CEL_SPEED_KEY);
    assert_eq!(defs[2].values.len(), 2);
    assert_eq!(defs[2].default, "exact");
    assert_eq!(defs[3].key, TDO_CEL_RESOLUTION_KEY);
    assert_eq!(defs[3].values.len(), 3);
    assert_eq!(defs[3].default, "off");
    assert!(!defs[3].takes_effect_on_load);
    assert_eq!(
        defs[3].enhancement,
        Some(EnhancementClass::InformedPresentation)
    );
    assert!(!defs[3].allowed_in_integrity_mode());

    // GoldStar GDO-101M exposes Native..=8x only; Anvil/Sanyo/FZ-1E expose Native only.
    let gs_cd = tdo_cd_speed_option(TdoProfile::GoldStarGdo101mUsa, TdoFirmwareClass::Stock);
    assert_eq!(gs_cd.values.len(), 3);
    assert!(gs_cd.description.contains("8×"));

    for native_only in [
        TdoProfile::Fz10EuropeAnvil,
        TdoProfile::Fz10JapanAnvil,
        TdoProfile::SanyoTryJapan,
        TdoProfile::Fz1Europe,
    ] {
        let def = tdo_cd_speed_option(native_only, TdoFirmwareClass::Stock);
        assert_eq!(def.values.len(), 1);
        assert_eq!(def.values[0].key, "native");
    }

    // Live OptionSet values and EnhancementClass updates for on/off options.
    let mut stock = boot(0, None, None, 1);
    assert_eq!(stock.options().value(TDO_CD_SPEED_KEY), Some("native"));
    assert_eq!(stock.options().value(TDO_ARM_CLOCK_KEY), Some("1x"));
    assert_eq!(stock.options().value(TDO_CEL_SPEED_KEY), Some("exact"));
    assert_eq!(stock.options().value(TDO_CEL_RESOLUTION_KEY), Some("off"));
    assert!(
        stock
            .options()
            .schema()
            .iter()
            .filter(|d| d.key != TDO_CEL_RESOLUTION_KEY)
            .all(|d| d.enhancement == Some(EnhancementClass::Configuration))
    );

    let enhanced_cfg = TdoConfig::stock(TdoProfile::Fz1Usa)
        .with_cd_speed(top_core::tdo::TdoCdSpeed::Fast8x)
        .with_cel_speed(top_core::tdo::TdoCelSpeed::Fast)
        .with_multiplier_ratio(top_core::tdo::TdoClockMultiplier::X2.ratio())
        .unwrap();
    let mut enhanced = TdoSession::boot(
        enhanced_cfg,
        fixture_firmware(0),
        None,
        NonZeroU64::new(2).unwrap(),
        None,
    )
    .unwrap();
    assert_eq!(enhanced.options().value(TDO_CD_SPEED_KEY), Some("8x"));
    assert_eq!(enhanced.options().value(TDO_ARM_CLOCK_KEY), Some("2x"));
    assert_eq!(enhanced.options().value(TDO_CEL_SPEED_KEY), Some("fast"));
    assert_eq!(
        enhanced.options().value(TDO_CEL_RESOLUTION_KEY),
        Some("off")
    );
    assert!(
        enhanced
            .options()
            .schema()
            .iter()
            .filter(|d| d.key != TDO_CEL_RESOLUTION_KEY)
            .all(|d| d.enhancement == Some(EnhancementClass::MachineAltering))
    );
}

#[test]
fn per_option_claim_refusals_and_integrity_reports_on_and_off() {
    use top_core::tdo::{TdoCdSpeed, TdoCelSpeed, TdoClockMultiplier};

    let claims = [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ];
    let stock_cfg = TdoConfig::stock(TdoProfile::Fz1Usa);

    // ADR-0026 claim table: Stock + Native CD + 1x ARM + Exact CEL is eligible for all claims.
    let stock_settings = ResolvedTdoSettings::from_config(stock_cfg, TdoFirmwareClass::Stock);
    assert!(stock_settings.all_claim_refusal_reasons().is_empty());
    for claim in claims {
        assert_eq!(stock_settings.claim_refusal_reason(claim), None);
    }

    // PatchedNoRsa carries its own explicit refusal reason.
    let norsa = ResolvedTdoSettings::from_config(stock_cfg, TdoFirmwareClass::PatchedNoRsa);
    for claim in claims {
        assert_eq!(
            norsa.claim_refusal_reason(claim),
            Some(TDO_PATCHED_NORSA_CLAIM_REFUSAL)
        );
    }

    // The project's open boot ROM is a class of its own with its own reason,
    // distinct from the fixture class.
    let open_rom = ResolvedTdoSettings::from_config(stock_cfg, TdoFirmwareClass::TopEmuOpenRom);
    assert_eq!(
        open_rom.all_claim_refusal_reasons(),
        [TDO_TOPEMU_OPEN_ROM_CLAIM_REFUSAL]
    );
    for claim in claims {
        assert_eq!(
            open_rom.claim_refusal_reason(claim),
            Some(TDO_TOPEMU_OPEN_ROM_CLAIM_REFUSAL)
        );
    }
    assert_ne!(
        TDO_TOPEMU_OPEN_ROM_CLAIM_REFUSAL,
        TDO_OPEN_FIRMWARE_CLAIM_REFUSAL
    );

    // Each machine-altering option (Fast CD, ARM overclock, Fast CEL, Play) carries its own
    // distinct refusal reason on live sessions across Hardcore/Ranked/Verify — including
    // Fast CEL at tick 0 with zero CEL draws.
    let cases = [
        (
            stock_cfg.with_cd_speed(TdoCdSpeed::Fast4x),
            TDO_CD_SPEED_CLAIM_REFUSAL,
            TDO_CD_SPEED_KEY,
            "4x",
        ),
        (
            TdoConfig {
                multiplier: TdoClockMultiplier::X6_5,
                ..stock_cfg
            },
            TDO_ARM_OVERCLOCK_CLAIM_REFUSAL,
            TDO_ARM_CLOCK_KEY,
            "6/5",
        ),
        (
            stock_cfg.with_cel_speed(TdoCelSpeed::Fast),
            TDO_FAST_CEL_CLAIM_REFUSAL,
            TDO_CEL_SPEED_KEY,
            "fast",
        ),
        (
            stock_cfg.with_execution(TdoExecutionProfile::Play),
            TDO_PLAY_PROFILE_CLAIM_REFUSAL,
            TDO_EXECUTION_KEY,
            "play",
        ),
    ];

    for (idx, (cfg, expected_reason, expected_key, expected_val)) in cases.into_iter().enumerate() {
        let mut session = TdoSession::boot(
            cfg,
            fixture_firmware(0),
            None,
            NonZeroU64::new(u64::try_from(idx + 10).unwrap()).unwrap(),
            None,
        )
        .unwrap();
        assert_eq!(session.cut().edge, 0);
        let report = session.integrity();
        assert!(
            report
                .options
                .contains(&(expected_key.into(), expected_val.into()))
        );
        assert!(
            report
                .enhancements
                .contains(&EnhancementClass::MachineAltering)
        );
        for claim in claims {
            assert_eq!(
                session.enter_integrity_claim(claim),
                Err(DebugError::IntegrityOption(expected_reason))
            );
        }
    }

    // Turning all four options off yields no MachineAltering enhancement class.
    let plain = boot(0, None, None, 20);
    let plain_report = plain.integrity();
    assert!(
        !plain_report
            .enhancements
            .contains(&EnhancementClass::MachineAltering)
    );
}

#[test]
fn state_and_movie_identity_separate_when_any_option_flips() {
    use top_core::tdo::{TdoCdSpeed, TdoCelSpeed, TdoClockMultiplier};

    let stock_cfg = TdoConfig::stock(TdoProfile::Fz1Usa);
    let mut recording = TdoSession::boot(
        stock_cfg,
        fixture_firmware(0),
        Some(disc(0)),
        NonZeroU64::new(30).unwrap(),
        None,
    )
    .unwrap();
    recording.begin_movie().unwrap();
    let _ = run(&mut recording, ExecutionPhase::Retained);
    let movie = Arc::new(recording.finish_movie().unwrap());
    let file_bytes = recording.save_bytes(StateContext::File).unwrap();
    let pos_bytes = recording.save_bytes(StateContext::SameBinary).unwrap();
    let base_replay = recording.replay_identity().clone();

    let flipped_configs = [
        stock_cfg.with_cd_speed(TdoCdSpeed::Fast8x),
        TdoConfig {
            multiplier: TdoClockMultiplier::X3_2,
            ..stock_cfg
        },
        stock_cfg.with_cel_speed(TdoCelSpeed::Fast),
    ];

    for (idx, cfg) in flipped_configs.into_iter().enumerate() {
        let mut other = TdoSession::boot(
            cfg,
            fixture_firmware(0),
            Some(disc(0)),
            NonZeroU64::new(u64::try_from(idx + 31).unwrap()).unwrap(),
            None,
        )
        .unwrap();
        assert_ne!(other.replay_identity(), &base_replay);
        assert_ne!(other.machine_identity().0, recording.machine_identity().0);
        assert_eq!(
            other.play_movie(Arc::clone(&movie)),
            Err(StateError::Incompatible)
        );
        assert_eq!(
            other.load_bytes(StateContext::File, &file_bytes),
            Err(StateError::Incompatible)
        );
        assert_eq!(
            other.load_bytes(StateContext::SameBinary, &pos_bytes),
            Err(StateError::Incompatible)
        );
    }
}

/// The debugger page reaches the detectors through the probe. A new session has them off.
#[test]
fn debugger_guest_faults_are_off_until_asked_for() {
    use top_host_api::{DebugError, guest::GuestDiagnosticKind};

    let mut session = boot_swi_and_fault_session();
    let probe = session.probe().unwrap();
    let tdo = probe.tdo_ext_mut().unwrap();
    assert!(!tdo.tdo_faults_tracking());
    assert_eq!(tdo.tdo_faults_view(), Err(DebugError::Unavailable));
    assert_eq!(tdo.clear_tdo_faults(), Err(DebugError::Unavailable));

    tdo.set_tdo_faults(true).unwrap();
    assert!(session.lighter_execution().is_none());
    run(&mut session, ExecutionPhase::Retained);
    assert_eq!(session.take_guest_diagnostics().len(), 1);
    let probe = session.probe().unwrap();
    let tdo = probe.tdo_ext_mut().unwrap();
    let found = tdo.tdo_faults_view().unwrap().found;
    assert_eq!(found[0].kind, GuestDiagnosticKind::TdoRomWrite);
    tdo.clear_tdo_faults().unwrap();
    assert!(tdo.tdo_faults_view().unwrap().found.is_empty());

    tdo.set_tdo_faults(false).unwrap();
    assert!(!tdo.tdo_faults_tracking());
    assert!(session.lighter_execution().is_some());
}

#[test]
fn guest_faults_keep_retained_state_and_av_identical_to_play() {
    use top_host_api::guest::{GuestDetail, GuestDiagnosticKind};

    // Write to the permanent ROM aperture and loop on the abort vector.
    let words = [
        0xe59f_1010_u32, // ldr r1, [pc, #16]
        0xe581_0000,     // str r0, [r1]
        0xeaff_fffe,     // b .
        0xeaff_fffe,     // prefetch abort
        0xeaff_fffe,     // data abort
        0xeaff_fffe,
        0x0300_0000,
    ];
    let mut rom = vec![0; ROM_LEN].into_boxed_slice();
    for (bytes, word) in rom.chunks_exact_mut(4).zip(words) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    let firmware = TdoFirmware::synthetic(rom, None).unwrap();
    let boot = || {
        TdoSession::boot(
            TdoConfig::default(),
            firmware.clone(),
            None,
            NonZeroU64::MIN,
            None,
        )
        .unwrap()
    };
    let mut play = boot();
    let mut watched = boot();
    let mut private = boot();
    assert!(!play.tdo_faults_enabled());
    watched.set_tdo_faults(true).unwrap();
    private.set_tdo_faults(true).unwrap();
    let mut checkpoint = watched.checkpoint().unwrap();

    let (play_digests, play_audio) = run(&mut play, ExecutionPhase::Retained);
    let (watched_digests, watched_audio) = run(&mut watched, ExecutionPhase::Retained);
    assert!(play_digests.is_some());
    assert_eq!(watched_digests, play_digests);
    assert_eq!(watched_audio.pcm, play_audio.pcm);
    assert_eq!(
        watched.save_bytes(StateContext::File).unwrap(),
        play.save_bytes(StateContext::File).unwrap()
    );

    assert!(play.take_guest_diagnostics().is_empty());
    let found = watched.take_guest_diagnostics();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].kind, GuestDiagnosticKind::TdoRomWrite);
    assert_eq!(
        found[0].detail,
        GuestDetail::TdoArm {
            pc: Some(4),
            value: 0
        }
    );
    assert!(watched.take_guest_diagnostics().is_empty());
    assert_eq!(watched.tdo_faults_view().unwrap().found, found);

    // Prediction and replay have no developer-facing findings.
    run(&mut private, ExecutionPhase::Speculative);
    assert!(private.take_guest_diagnostics().is_empty());
    watched.restore_checkpoint(&mut checkpoint).unwrap();
    assert!(watched.tdo_faults_view().unwrap().found.is_empty());
    run(&mut watched, ExecutionPhase::Retained);
    assert_eq!(watched.take_guest_diagnostics(), found);
}

fn boot_swi_and_fault_session() -> TdoSession {
    let mut rom = vec![0; ROM_LEN];
    for (offset, word) in [
        (0, 0xe59f_f010_u32), // ldr pc, =0x03000040
        (8, 0xe1b0_f00e),     // movs pc, lr
        (0x10, 0xeaff_fffe),  // b . (data abort)
        (0x18, 0x0300_0040),
        (0x40, 0xef00_0010), // swi #OS_GetEnv
        (0x44, 0xe59f_1004), // ldr r1, =0x03000000
        (0x48, 0xe581_0000), // str r0, [r1]
        (0x4c, 0xeaff_fffe), // b .
        (0x50, 0x0300_0000),
    ] {
        rom[offset..offset + 4].copy_from_slice(&word.to_be_bytes());
    }
    TdoSession::boot(
        TdoConfig::default(),
        TdoFirmware::synthetic(rom.into_boxed_slice(), None).unwrap(),
        None,
        NonZeroU64::MIN,
        None,
    )
    .unwrap()
}

#[test]
fn portfolio_swi_follows_retained_session_and_checkpoint() {
    let mut traced = boot_swi_and_fault_session();
    let mut plain = boot_swi_and_fault_session();
    traced.record_portfolio_swi(true).unwrap();
    let mut before_swi = traced.checkpoint().unwrap();
    let cut = Time::tdo(12_000_000);
    traced.run_to_cut(cut).unwrap();
    plain.run_to_cut(cut).unwrap();
    let trace = traced.portfolio_trace().unwrap();
    assert_eq!(trace.entries.len(), 1);
    assert_eq!(trace.entries[0].function_name, Some("OS_GetEnv"));
    assert!(plain.portfolio_trace().unwrap().entries.is_empty());
    assert_eq!(traced.state_hash().unwrap(), plain.state_hash().unwrap());
    assert!(traced.portfolio_view().unwrap().kernel.is_none());
    traced.restore_checkpoint(&mut before_swi).unwrap();
    assert!(traced.portfolio_trace().unwrap().entries.is_empty());
    traced.run_to_cut(cut).unwrap();
    assert_eq!(traced.portfolio_trace().unwrap(), trace);
}

#[test]
fn portfolio_swi_and_guest_faults_share_retained_execution() {
    use top_host_api::guest::{GuestDetail, GuestDiagnosticKind};

    let cut = Time::tdo(12_000_000);
    let mut plain = boot_swi_and_fault_session();
    plain.run_to_cut(cut).unwrap();
    let expected = plain.state_hash().unwrap();
    for (faults, swi) in [(true, false), (false, true), (true, true)] {
        let mut watched = boot_swi_and_fault_session();
        watched.set_tdo_faults(faults).unwrap();
        watched.record_portfolio_swi(swi).unwrap();
        watched.run_to_cut(cut).unwrap();

        let found = watched.take_guest_diagnostics();
        assert_eq!(found.len(), usize::from(faults));
        if let Some(fault) = found.first() {
            assert_eq!(fault.kind, GuestDiagnosticKind::TdoRomWrite);
            assert_eq!(
                fault.detail,
                GuestDetail::TdoArm {
                    pc: Some(0x0300_0048),
                    value: 0
                }
            );
        }
        let trace = watched.portfolio_trace().unwrap();
        assert_eq!(trace.entries.len(), usize::from(swi));
        if let Some(entry) = trace.entries.first() {
            assert_eq!(entry.pc, 0x0300_0040);
            assert_eq!(entry.function_name, Some("OS_GetEnv"));
        }
        assert_eq!(watched.state_hash().unwrap(), expected);
    }
}

/// Boot code that fills the framebuffer with white, then installs a display
/// list shaped like Portfolio's: `lead` blank lines, one bitmap line for the
/// vertical reference, two blank lines, `rows` picture lines, blank.
fn reference_line_firmware(pal: bool, hdelay: u32, lead: u32, rows: u32) -> TdoFirmware {
    const BITMAP: u32 = 1 << 21;
    let program = [
        0xe28f_f403_u32, // add pc, pc, #0x03000000 ; the first DRAM write drops the overlay
        0xe1a0_0000,     // nop
        0xe28f_8048,     // adr r8, consts
        0xe8b8_00cf,     // ldmia r8!, {r0-r3, r6, r7}
        0xe1a0_9002,     // mov r9, r2
        0xe1a0_a002,     // mov r10, r2
        0xe1a0_b002,     // mov r11, r2
        0xe8a0_0e04,     // fill: stmia r0!, {r2, r9-r11}
        0xe150_0001,     // cmp r0, r1
        0x3aff_fffc,     // blo fill
        0xe1a0_4003,     // mov r4, r3
        0xe3a0_5028,     // mov r5, #40
        0xe498_2004,     // copy: ldr r2, [r8], #4
        0xe484_2004,     // str r2, [r4], #4
        0xe255_5001,     // subs r5, r5, #1
        0x1aff_fffb,     // bne copy
        0xe3a0_1634,     // mov r1, #0x03400000
        0xe3a0_2000 | hdelay, // mov r2, #hdelay
        0xe581_2080,     // str r2, [r1, #0x80] ; HDELAY
        0xe586_3580,     // str r3, [r6, #0x580]
        0xe586_7008,     // str r7, [r6, #8]
        0xeaff_fffe,     // b .
        0x0020_0000,     // framebuffer
        0x0024_0000,     // framebuffer end
        0x7fff_7fff,     // white
        0x0025_0000,     // display list
        0x0330_0000,     // MADAM
        0x0000_6000,     // MCTL: CLUT and video DMA
    ];
    let (modulo, wide) = if pal { (1 << 23, 1 << 27) } else { (0, 0) };
    let mut words = program.to_vec();
    for (lines, bitmap) in [(lead, 0), (1, BITMAP), (2, 0), (rows, BITMAP), (0, 0)] {
        words.extend([
            // Relative link, load both row addresses, four palette words.
            modulo | bitmap | 1 << 18 | 1 << 16 | 1 << 15 | 4 << 9 | lines,
            0x0020_0000,
            0x0020_0000,
            16,
            0x1eff_ffff,
            0x1fff_ffff,
            0xe000_0000,
            0xc000_0000 | wide,
        ]);
    }
    firmware(&words)
}

/// Runs until the boot code has installed its display list, then one more
/// whole field.
fn show_picture(session: &mut TdoSession) {
    let lit = |session: &mut TdoSession| {
        let _ = run(session, ExecutionPhase::Retained);
        let picture = session.retained_picture().unwrap();
        picture.pixels.chunks_exact(4).any(|dot| dot[0] != 0)
    };
    assert!(
        (0..60).any(|_| lit(session)),
        "the display list never showed"
    );
    assert!(lit(session));
}

#[test]
fn the_picture_is_the_active_area_without_the_reference_line() {
    for (profile, [width, height]) in [
        (TdoProfile::Fz1Usa, [640_u16, 240_u16]),
        (TdoProfile::Fz10EuropeAnvil, [768, 288]),
    ] {
        let pal = profile == TdoProfile::Fz10EuropeAnvil;
        // One line short at each end shows that the window has no slack.
        for short in [0, 1] {
            let rows = u32::from(height) - 2 * short;
            let mut session = TdoSession::boot(
                TdoConfig::stock(profile),
                reference_line_firmware(pal, 32, 13 + short, rows),
                None,
                NonZeroU64::MIN,
                None,
            )
            .unwrap();
            show_picture(&mut session);
            for _field in 0..2 {
                let _ = run(&mut session, ExecutionPhase::Retained);
                let picture = session.retained_picture().unwrap();
                assert_eq!(picture.width, u32::from(width));
                assert_eq!(picture.height, u32::from(height));
                let pitch = usize::from(width) * 4;
                let lit = |row: &[u8]| row.chunks_exact(4).any(|dot| dot[0] != 0);
                let mut rows = picture.pixels.chunks_exact(pitch);
                let first = rows.clone().position(lit);
                let last = rows.rposition(lit);
                for (y, row) in picture.pixels.chunks_exact(pitch).enumerate() {
                    let edge = y == 0 || y + 1 == usize::from(height);
                    let lit = !(short == 1 && edge);
                    assert!(
                        row.chunks_exact(4).all(|dot| (dot[0] != 0) == lit),
                        "{profile:?} short {short} row {y}, lit rows {first:?} to {last:?}"
                    );
                }
            }
            let gun = session.gun_geometry().unwrap();
            let [left, top] = if pal { [94, 25] } else { [0, 0] };
            assert_eq!(gun.source, [u32::from(width), u32::from(height)]);
            assert_eq!(gun.active, [left, top, 640, 240]);
            assert_eq!(gun.beam, [320, 240]);
            let info = session.av_info();
            assert_eq!([info.max_width, info.max_height], [768 * 4, 288 * 4]);
        }
    }
}

#[test]
fn a_static_vdl_keeps_the_same_row_pair_and_audio_grid_across_fields() {
    for execution in [TdoExecutionProfile::Exact, TdoExecutionProfile::Play] {
        let config = TdoConfig {
            execution,
            ..TdoConfig::stock(TdoProfile::Fz1Usa)
        };
        let mut session = TdoSession::boot(
            config,
            reference_line_firmware(false, 32, 13, 240),
            None,
            NonZeroU64::MIN,
            None,
        )
        .unwrap();
        show_picture(&mut session);
        // Enable vertical interpolation in the picture entry and darken
        // row 11 at column zero (low half of the sixth LR pair).
        let system = &mut session.system;
        assert!(system.tdo_write_host_ram(0x0025_007c, &0xc000_0008_u32.to_be_bytes()));
        assert!(system.tdo_write_host_ram(0x0020_0002 + 5 * 320 * 4, &[0, 0]));
        let mut next = system.tdo_audio().output_index;
        let period = u64::from(system.tdo_timebase().output_pair());
        let mut previous = None;
        for _ in 0..4 {
            let (_, pcm) = run(&mut session, ExecutionPhase::Retained);
            assert_eq!(pcm.first, Some(next));
            next += pcm.pcm.len() as u64;
            assert_eq!(next, session.cut().edge.div_ceil(period));
            let picture = session.retained_picture().unwrap();
            let field = picture.field.unwrap();
            assert!(field.complete && field.aligned && field.start_cut.is_none());
            if let Some(index) = previous {
                assert_eq!(field.index, index + 1);
            }
            previous = Some(field.index);
            let levels = [10, 11, 12, 13].map(|row| {
                let offset = row * picture.pitch as usize;
                let dot = picture.pixels[offset..offset + 4].try_into().unwrap();
                u32::from_ne_bytes(dot) & 255
            });
            if field.index % 2 == 1 {
                assert_eq!(field.parity, Parity::Even);
                assert_eq!(levels, [255, 127, 127, 255]);
            } else {
                assert_eq!(field.parity, Parity::Odd);
                assert_eq!(levels, [255, 0, 255, 255]);
            }
        }
    }
}

/// `F0` starts at 0 and changes with each field, so it is 1 in the fields with
/// an odd index. The field with `F0` = 1
/// holds the upper row of each pair (module header of `presentation.rs`).
#[test]
fn the_field_that_clio_counts_as_odd_is_the_upper_one() {
    let mut session = boot(0, None, None, 1);
    for index in 0..4 {
        let _ = run(&mut session, ExecutionPhase::Retained);
        let field = *session.retained_picture().unwrap().field.unwrap();
        let upper = index % 2 == 1;
        let expected = if upper { Parity::Even } else { Parity::Odd };
        assert_eq!((field.index, field.parity), (index, expected));
    }
}

/// `HDELAY` 0 starts the picture at dot 120, left of the window.
#[test]
fn a_picture_that_starts_early_loses_only_the_dots_left_of_the_window() {
    let mut session = TdoSession::boot(
        TdoConfig::stock(TdoProfile::Fz1Usa),
        reference_line_firmware(false, 0, 13, 240),
        None,
        NonZeroU64::MIN,
        None,
    )
    .unwrap();
    show_picture(&mut session);
    let picture = session.retained_picture().unwrap();
    for row in picture.pixels.chunks_exact(640 * 4) {
        for (x, dot) in row.chunks_exact(4).enumerate() {
            assert_eq!(dot[0] != 0, x < 620, "column {x}");
        }
    }
}

/// A movie recorded with run-ahead on stays standard.
#[test]
fn run_ahead_does_not_alter_the_machine() {
    let mut session = boot(0, None, None, 1);
    session.set_run_ahead(NonZeroU8::new(1)).unwrap();
    let entries = top_host_api::entry_list(&[], &session.integrity());
    assert!(
        entries
            .iter()
            .all(|entry| entry.class != top_host_api::EnhancementClass::MachineAltering)
    );
    assert!(
        entries
            .iter()
            .any(|entry| entry.class == top_host_api::EnhancementClass::InformedPresentation)
    );
}

#[test]
fn execution_mismatch_refuses_file_positional_and_slot_without_mutation() {
    use TdoExecutionProfile::{Exact, Play};

    let launch = |profile| {
        TdoSession::boot(
            TdoConfig::stock(TdoProfile::Fz1Usa).with_execution(profile),
            fixture_firmware(0),
            None,
            NonZeroU64::MIN,
            None,
        )
        .unwrap()
    };
    for (from, to) in [(Exact, Play), (Play, Exact)] {
        let mut source = launch(from);
        let mut target = launch(to);
        if from == Exact {
            let offer = source.lighter_execution().unwrap();
            assert_eq!(offer.report.selected, top_host_api::ExecutionProfile::Fast);
            assert_eq!(offer.differences, ["execution-fast-note-tdo"]);
            assert_eq!(target.execution(), Some(offer.report));
            assert!(target.lighter_execution().is_none());
            let before = (target.cut(), target.state_hash().unwrap());
            assert!(target.probe().is_none());
            assert!(!target.caps().probe);
            assert_eq!(target.begin_movie(), Err(StateError::Refused));
            let matched = Arc::new(target.movie_checkpoint().unwrap());
            assert_eq!(target.play_movie(matched), Err(StateError::Refused));
            source.begin_movie().unwrap();
            let movie = Arc::new(source.finish_movie().unwrap());
            assert_eq!(target.play_movie(movie), Err(StateError::Refused));
            assert_eq!((target.cut(), target.state_hash().unwrap()), before);
        }
        let tag = if from == Exact { "exact" } else { "tdo-play" };
        assert_eq!(source.execution().unwrap().identity.tag(), tag);
        assert_ne!(target.execution().unwrap().identity.tag(), tag);
        run(&mut source, ExecutionPhase::Retained);
        let expected = source.state_hash().unwrap();
        let before = (target.cut(), target.state_hash().unwrap());
        let mut slot = source.checkpoint().unwrap();
        assert_eq!(
            target.restore_checkpoint(&mut slot),
            Err(StateError::IncompatibleOption(
                source.execution().unwrap().identity.tag()
            ))
        );
        assert_eq!((target.cut(), target.state_hash().unwrap()), before);
        for form in [StateContext::File, StateContext::SameBinary] {
            let bytes = source.save_bytes(form).unwrap();
            assert!(target.load_bytes(form, &bytes).is_err());
            assert_eq!((target.cut(), target.state_hash().unwrap()), before);
            let mut matched = launch(from);
            matched.load_bytes(form, &bytes).unwrap();
            assert_eq!(matched.state_hash().unwrap(), expected);
        }
        run(&mut source, ExecutionPhase::Retained);
        source.restore_checkpoint(&mut slot).unwrap();
        assert_eq!(source.state_hash().unwrap(), expected);
    }
}
