// SPDX-License-Identifier: MPL-2.0
use alloc::{sync::Arc, vec, vec::Vec};
use core::{
    num::{NonZeroU8, NonZeroU64},
    sync::atomic::{AtomicU64, Ordering},
};
use top_core::{
    CdMedia, CdSector, CdTrack,
    tdo::{PREGAP_FRAMES, ROM_LEN, TdoProfile},
};
use top_host_api::{AudioSink, Effect, EffectSink, PcmBatch};

use super::*;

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
fn stock_claims_refuse_synthetic_firmware_and_foreign_input_times() {
    let mut session = boot(0, None, None, 1);
    assert!(matches!(
        session.enter_integrity_claim(IntegrityClaim::Verify),
        Err(DebugError::IntegrityOption(_))
    ));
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
