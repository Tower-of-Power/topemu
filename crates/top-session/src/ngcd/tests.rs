// SPDX-License-Identifier: MPL-2.0
use super::*;
use alloc::sync::Arc;
use top_core::{
    CdMedia, CdTrack, Frame, FrameSource, MediaFault, SectorKind,
    ngcd::{Disc, Firmware, SYSTEM_ROM_LEN, ZOOM_ROM_LEN},
};

pub(super) const PROFILE: Profile = Profile {
    board: Board::EarlyTop,
    region: Region::Japan,
};

struct GeneratedDisc(u8);

impl FrameSource for GeneratedDisc {
    fn identity(&self) -> [u8; 32] {
        [self.0; 32]
    }
    fn media_digest(&self) -> [u8; 32] {
        self.identity()
    }

    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        *out = Frame::default();
        if frame < 154 {
            out.kind = SectorKind::Mode1;
            out.raw[16] = self.0;
        } else {
            for pair in out.raw.chunks_exact_mut(4) {
                pair.copy_from_slice(&[self.0, 0, self.0, 0]);
            }
        }
        Ok(())
    }
}

fn disc(marker: u8) -> Disc {
    let tracks = Box::new([
        CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        },
        CdTrack {
            start: 154,
            index_one: 154,
            data: false,
        },
    ]);
    let media = CdMedia::new(tracks, 158)
        .unwrap()
        .with_frame_source(Arc::new(GeneratedDisc(marker)))
        .unwrap();
    Disc::new(media).unwrap()
}

fn boot(profile: Profile, media: bool) -> NgcdSession {
    let mut system = vec![0; SYSTEM_ROM_LEN];
    system[..8].copy_from_slice(&[0x00, 0x10, 0xd0, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    // Red backdrop. Copy pressed P1 buttons to the card only while held,
    // and record the joint Start/Select latch on an independent card byte.
    let code: [u16; 24] = [
        0x13fc, 1, 0x00ff, 0x0119, // move.b #1,$ff0119
        0x33fc, 0x4f00, 0x0040, 0x1ffe, // move.w #$4f00,$401ffe
        0x1039, 0x0030, 0x0000, // move.b $300000,d0
        0x0c00, 0x00ff, // cmpi.b #$ff,d0
        0x6706, // beq.s after_store
        0x13c0, 0x0080, 0x0001, // move.b d0,$800001
        0x1039, 0x0038, 0x0000, // move.b $380000,d0
        0x13c0, 0x0080, 0x0003, // move.b d0,$800003
        0x60e0, // bra.s read_pad
    ];
    for (bytes, word) in system[0x100..].chunks_exact_mut(2).zip(code) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    let firmware = Firmware::from_normalized(system.into(), vec![0; ZOOM_ROM_LEN].into()).unwrap();
    let (manifest, inserted): (Box<[Disc]>, _) = if media {
        (Box::new([disc(1), disc(2)]), Some(0))
    } else {
        (Box::default(), None)
    };
    NgcdSession::from_ngcd_system(
        System::ngcd_boot_with_media(profile, firmware, None, NonZeroU64::MIN, manifest, inserted)
            .unwrap(),
    )
}

#[derive(Default, Debug, Eq, PartialEq)]
pub(super) struct Audio(Vec<[i16; 2]>, Option<u64>);

impl Audio {
    pub(super) fn frames(&self) -> &[[i16; 2]] {
        &self.0
    }
}

impl AudioSink for Audio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        let first = *self.1.get_or_insert(batch.first);
        assert_eq!(batch.first, first + self.0.len() as u64);
        assert_eq!(batch.rate, PCM_RATE);
        self.0.extend_from_slice(batch.frames);
    }
}

impl av::AudioSink for Audio {
    fn push(&mut self, batch: av::PcmBatch<'_>) {
        AudioSink::push(
            self,
            PcmBatch {
                first: batch.first,
                rate: PCM_RATE,
                frames: batch.frames,
            },
        );
    }
}

impl top_host_api::EffectSink for Audio {
    fn stage(&mut self, effect: Effect) {
        panic!("unexpected effect {effect:?}");
    }
}

fn field(session: &mut NgcdSession, phase: ExecutionPhase) -> (Audio, u64) {
    let mut pcm = Audio::default();
    let mut effects = Audio::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut pcm,
        effects: &mut effects,
    };
    assert_eq!(
        session.run_frame(
            RunControl {
                video: true,
                audio: true,
                audio_never_needed: false,
                phase
            },
            &mut out
        ),
        RunOutcome::FrameDone,
    );
    let VideoOut::Software(frame) = out.video else {
        panic!("NGCD field missing")
    };
    assert_eq!(frame.format, PixelFormat::Xrgb8888);
    assert_eq!((frame.width, frame.height, frame.pitch), (320, 224, 1280));
    assert_eq!(frame.pixels[..4], 0x00ff_0000u32.to_ne_bytes());
    (pcm, frame.field.unwrap().index)
}

#[test]
fn sampled_field_preserves_pcm_video_and_the_machine_image() {
    let mut plain = boot(PROFILE, true);
    let mut sampled = boot(PROFILE, true);
    sampled.set_profiling(Some(Callbacks {
        enter: |_| {},
        exit: |_| {},
        work: |_, _| {},
        sampling: Some(top_core::profile::SampleCallbacks {
            boundary: |_, _| {},
            totals: |_, _, _| {},
        }),
        inclusive_regions: false,
    }));
    assert_eq!(
        field(&mut plain, ExecutionPhase::Retained),
        field(&mut sampled, ExecutionPhase::Retained)
    );
    assert_eq!(plain.digests(), sampled.digests());
    assert_eq!(
        save(&mut plain, StateContext::SameBinary),
        save(&mut sampled, StateContext::SameBinary)
    );
}

fn pad(session: &mut NgcdSession, at: Time, port: u32, buttons: u16) {
    session
        .push_event(HostEvent {
            at: Some(at),
            kind: HostEventKind::Pad { port, buttons },
        })
        .unwrap();
}

#[derive(Default)]
struct Bytes(Vec<u8>);

impl StateSink for Bytes {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

pub(super) fn save(session: &mut NgcdSession, context: StateContext) -> Vec<u8> {
    let mut bytes = Bytes::default();
    session.save_state(context, &mut bytes).unwrap();
    bytes.0
}

#[test]
fn predicted_card_write_is_removed_and_retry_offers_latest_confirmed_bytes() {
    let mut session = boot(PROFILE, true);
    assert_eq!(session.av_info().fps, ratio(125_875, 2_112));
    assert_eq!(session.ticks_per_second().get(), 7_105_392_000);
    assert!(session.enable_rewind(3 * session.positional_len()));
    let (audio, _) = field(&mut session, ExecutionPhase::Retained);
    assert_eq!(audio.1, Some(0));
    assert_eq!(
        audio.0,
        vec![[0, 0]; usize::try_from(Grid::FIELD.div_ceil(Grid::OUTPUT_PAIR)).unwrap()]
    );
    let after_first = session.state_hash().unwrap();
    let first = session.capture_rewind().unwrap().unwrap();
    // The first cut is the mirror, and there is no way back from it yet. Memory
    // that nothing has written is not counted.
    assert_eq!((first.bytes().len(), first.counters().full), (0, 1));
    let (cuts, bytes, limited) = session.rewind_storage();
    assert_eq!((cuts, limited), (1, false));
    assert_eq!(first.counters().full_bytes, bytes as u64);
    let full = session.positional_len();
    assert!((1..=full).contains(&bytes), "{bytes} for {full}");
    let first = session.save_write().unwrap().id();
    assert!(session.acknowledge_save(first, WriteAck::Complete));
    let mut slot = session.new_slot();
    session.save_slot(&mut slot).unwrap();

    pad(&mut session, Time::ngcd(Grid::FIELD * 2), 0, 1 << 8);
    session.set_run_ahead(NonZeroU8::new(1));
    let (_, shown) = field(&mut session, ExecutionPhase::Retained);
    assert_eq!(shown, 2);
    assert_eq!(session.cut(), Time::ngcd(Grid::FIELD * 2));
    assert_eq!(session.card()[0], 0);
    assert!(session.save_write().is_none());
    session.capture_rewind().unwrap().unwrap();
    session.set_run_ahead(None);

    field(&mut session, ExecutionPhase::Speculative);
    assert_eq!(session.card()[0], 0xef);
    assert!(!session.confirm_card());
    assert!(session.save_write().is_none());
    session.rewind(2).unwrap();
    assert_eq!(session.cut(), Time::ngcd(Grid::FIELD));
    assert_eq!(session.state_hash().unwrap(), after_first);
    assert_eq!(session.card()[0], 0);
    assert!(!session.card_detached());
    session.load_slot(&mut slot).unwrap();

    let at = session.cut();
    pad(&mut session, at, 0, (1 << 0) | (1 << 3));
    field(&mut session, ExecutionPhase::Replay);
    assert!(session.save_write().is_none());
    assert!(session.confirm_card());
    let failed = session.save_write().unwrap().clone();
    assert_eq!(failed.pages()[0].bytes[..2], [0xdf, 0xfe]);
    let at = session.cut();
    pad(&mut session, at, 0, (1 << 9) | (1 << 3));
    pad(&mut session, at, 1, 1 << 2);
    field(&mut session, ExecutionPhase::Retained);
    assert_eq!(session.save_write().unwrap().id(), failed.id());
    assert!(session.acknowledge_save(failed.id(), WriteAck::Incomplete));
    let retry = session.save_write().unwrap().clone();
    assert_ne!(retry.id(), failed.id());
    assert_eq!(retry.pages()[0].bytes[..2], [0x7f, 0xf6]);
    assert!(session.acknowledge_save(retry.id(), WriteAck::Complete));
    assert!(session.save_write().is_none());
}

#[test]
fn restored_partial_field_matches_straight_execution_and_rejects_bad_states() {
    let mut straight = boot(PROFILE, true);
    let mut uninterrupted = boot(PROFILE, true);
    let at = Time::ngcd(400 * Grid::OUTPUT_PAIR);
    assert_eq!(
        straight.submit_input(at, Input::Insert(1)),
        Err(EventError::Unsupported)
    );
    assert_eq!(
        straight.submit_input(Time::md(0), Input::Reset),
        Err(EventError::Unsupported)
    );
    for session in [&mut straight, &mut uninterrupted] {
        for event in [
            Input::TrayOpen(true),
            Input::Eject,
            Input::Insert(1),
            Input::TrayOpen(false),
            Input::Reset,
        ] {
            session.submit_input(at, event).unwrap();
        }
        pad(session, at, 0, 1 << 1);
    }
    let (reference, _) = field(&mut uninterrupted, ExecutionPhase::Retained);
    let mut pcm = Audio::default();
    let mut recovery = straight.new_slot();
    play(
        &mut straight.system,
        &mut recovery,
        Time::ngcd(at.edge - 1),
        &mut pcm,
        None,
    )
    .unwrap();
    play(&mut straight.system, &mut recovery, at, &mut pcm, None).unwrap();
    assert_eq!(pcm.0.len(), 400);
    assert_eq!(straight.tray(), (false, Some(0)));
    let positional = save(&mut straight, StateContext::SameBinary);
    let mut restored = boot(PROFILE, true);
    restored
        .load_bytes(StateContext::SameBinary, &positional)
        .unwrap();
    for session in [&mut straight, &mut restored] {
        let mut single = Audio::default();
        let mut recovery = session.new_slot();
        play(
            &mut session.system,
            &mut recovery,
            Time::ngcd(at.edge + 1),
            &mut single,
            None,
        )
        .unwrap();
        assert_eq!(single, Audio(vec![[0; 2]], Some(400)));
        assert_eq!(session.tray(), (false, Some(1)));
    }
    let (a, _) = field(&mut straight, ExecutionPhase::Retained);
    let (b, _) = field(&mut restored, ExecutionPhase::Replay);
    assert_eq!(a, b);
    assert_eq!(a.1, Some(401));
    assert_eq!(a.0, reference.0[401..]);
    assert!(straight.digests().is_none());
    assert_eq!(
        straight.presentation().digital.digest(),
        uninterrupted.digests().unwrap().vid2
    );
    assert_eq!(straight.card()[0], 0xbf);
    assert_eq!(
        straight.state_hash().unwrap(),
        restored.state_hash().unwrap()
    );
    assert_eq!(
        straight.state_hash().unwrap(),
        uninterrupted.state_hash().unwrap()
    );
    assert_atomic_rejections(&mut straight, &mut restored, &positional);
}

fn assert_atomic_rejections(
    source: &mut NgcdSession,
    restored: &mut NgcdSession,
    positional: &[u8],
) {
    let file = source.save_named_slot("generated mixed mode").unwrap();
    let before = restored.state_hash().unwrap();
    let before_picture = top_state::xxh64(0, restored.retained_picture().unwrap().pixels);
    let mut bad = positional.to_vec();
    bad[4] ^= 0x80; // Positional envelope version.
    assert!(restored.load_bytes(StateContext::SameBinary, &bad).is_err());
    let mut bad = file.clone();
    bad[4] ^= 0x80; // File envelope version.
    assert!(restored.load_bytes(StateContext::File, &bad).is_err());
    assert!(
        restored
            .load_bytes(StateContext::File, &file[..file.len() - 1])
            .is_err()
    );
    let mut other = boot(
        Profile {
            region: Region::Europe,
            ..PROFILE
        },
        true,
    );
    let mut wrong = other.new_slot();
    other.save_slot(&mut wrong).unwrap();
    assert!(restored.load_slot(&mut wrong).is_err());
    assert_eq!(restored.state_hash().unwrap(), before);
    assert_eq!(
        top_state::xxh64(0, restored.retained_picture().unwrap().pixels),
        before_picture
    );
    assert_eq!(restored.primary_card(), &[0; CARD_LEN]);
    assert!(!restored.card_detached());
    assert!(restored.take_card_notice().is_none());

    let mut no_media = boot(PROFILE, false);
    let empty = no_media.state_hash().unwrap();
    assert!(
        no_media
            .load_bytes(StateContext::SameBinary, positional)
            .is_err()
    );
    assert!(no_media.load_named_slot(&file).is_err());
    let mut media_slot = source.new_slot();
    source.save_slot(&mut media_slot).unwrap();
    assert!(no_media.load_slot(&mut media_slot).is_err());
    assert_eq!(no_media.state_hash().unwrap(), empty);
    restored.load_named_slot(&file).unwrap();
    assert_eq!(restored.card()[0], 0xbf);
    assert!(restored.card_detached());
    assert!(restored.take_card_notice().is_some());
}

#[test]
#[allow(clippy::too_many_lines)]
fn integrity_claim_gates_refuse_speed_protection_universe_diagnostic_and_missing_evidence() {
    struct Sink<'a>(&'a mut Vec<u8>);
    impl StateSink for Sink<'_> {
        fn write(&mut self, data: &[u8]) -> Result<(), StateError> {
            self.0.extend_from_slice(data);
            Ok(())
        }
    }

    use top_core::ngcd::{
        CdSpeed, HARDCORE_PROTECTION_NOTICE, NgcdOptions, ProtectionMode, ProtectionRules,
    };

    let build_fw = |extra_code: &[u16]| {
        let mut system = vec![0; SYSTEM_ROM_LEN];
        system[..8].copy_from_slice(&[0x00, 0x10, 0xd0, 0x00, 0x00, 0xc0, 0x01, 0x00]);
        for (bytes, word) in system[0x100..].chunks_exact_mut(2).zip(extra_code) {
            bytes.copy_from_slice(&word.to_be_bytes());
        }
        Firmware::from_normalized(system.into(), vec![0; ZOOM_ROM_LEN].into()).unwrap()
    };
    let idle: [u16; 2] = [0x4e72, 0x2700];

    let mk = |options: NgcdOptions, class: NgcdFirmwareClass, probe: bool| {
        let fw = build_fw(&idle);
        let manifest: Box<[Disc]> = Box::new([disc(1)]);
        let sys = if probe {
            System::ngcd_boot_unqualified_speed_probe(
                PROFILE,
                fw,
                None,
                NonZeroU64::MIN,
                manifest,
                Some(0),
                options,
            )
            .unwrap()
        } else {
            System::ngcd_boot_with_options(
                PROFILE,
                fw,
                None,
                NonZeroU64::MIN,
                manifest,
                Some(0),
                options,
            )
            .unwrap()
        };
        NgcdSession::from_ngcd_system_with_firmware_class(sys, class)
    };

    let claims = [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ];

    // 1) Product preset (Protection Off, Native, Stock) refuses all 3 claims with the exact notice.
    let mut off = mk(NgcdOptions::default(), NgcdFirmwareClass::Stock, false);
    assert_eq!(off.resolved_settings().protection, ProtectionMode::Off);
    assert_eq!(off.replay_identity().protection, ProtectionMode::Off);
    // The report shows the bypass before any substitution fires.
    let report = off.integrity();
    assert!(report.hacks.iter().any(|id| id == "HACK-0026"));
    assert_eq!(report.enhancements, [EnhancementClass::MachineAltering]);
    for claim in claims {
        let err = off.enter_integrity_claim(claim).unwrap_err();
        assert_eq!(
            err,
            top_host_api::DebugError::IntegrityOption(HARDCORE_PROTECTION_NOTICE)
        );
    }

    // 2) Above-native speed refuses all 3 claims even with Protection On and Stock BIOS.
    for speed in CdSpeed::ALL.into_iter().filter(|s| s.is_enhanced()) {
        let mut fast = mk(
            NgcdOptions {
                speed,
                protection: ProtectionMode::On,
                rules: ProtectionRules::empty(),
            },
            NgcdFirmwareClass::Stock,
            !speed.flow_controlled(),
        );
        assert_eq!(fast.replay_identity().speed, speed);
        assert_eq!(
            fast.resolved_settings()
                .speed_label()
                .contains(SPEED_QUALIFICATION_LABEL),
            !speed.flow_controlled()
        );
        for claim in claims {
            assert!(fast.enter_integrity_claim(claim).is_err());
        }
    }

    // 3) Universe BIOS refuses all 3 claims even with Native + Protection On.
    let mut uni = mk(
        NgcdOptions {
            speed: CdSpeed::Native,
            protection: ProtectionMode::On,
            rules: ProtectionRules::empty(),
        },
        NgcdFirmwareClass::Universe,
        false,
    );
    for claim in claims {
        assert!(uni.enter_integrity_claim(claim).is_err());
    }

    // 4) Diagnostic/override refuses all 3 claims even with Native + Protection On.
    let mut diag = mk(
        NgcdOptions {
            speed: CdSpeed::Native,
            protection: ProtectionMode::On,
            rules: ProtectionRules::empty(),
        },
        NgcdFirmwareClass::DiagnosticOverride,
        false,
    );
    for claim in claims {
        assert!(diag.enter_integrity_claim(claim).is_err());
    }

    // 5) Eligible Stock + Native + Protection On admits all 3 claims, refuses
    // forbidden operations without dropping the claim, and taints on leave.
    for claim in claims {
        let mut eligible = mk(
            NgcdOptions {
                speed: CdSpeed::Native,
                protection: ProtectionMode::On,
                rules: ProtectionRules::empty(),
            },
            NgcdFirmwareClass::Stock,
            false,
        );
        let report = eligible.integrity();
        assert!(!report.hacks.iter().any(|id| id == "HACK-0026"));
        assert!(report.enhancements.is_empty());
        eligible.enter_integrity_claim(claim).unwrap();
        assert_eq!(eligible.active_integrity_claim(), Some(claim));
        assert!(eligible.integrity_mode());
        assert!(!eligible.configure_rewind(4 * eligible.positional_len(), 8));
        assert_eq!(eligible.rewind(1), Err(StateError::Refused));
        let mut slot = eligible.new_slot();
        eligible.save_slot(&mut slot).unwrap();
        assert_eq!(eligible.load_slot(&mut slot), Err(StateError::Refused));
        assert_eq!(
            eligible.push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: NGCD_RUN_AHEAD_KEY.into(),
                    value: "1".into(),
                },
            }),
            Err(EventError::Refused)
        );
        let mut bytes = Vec::new();
        eligible
            .save_state(StateContext::File, &mut Sink(&mut bytes))
            .unwrap();
        assert_eq!(
            eligible.load_state(StateContext::File, StateSource::Bytes(&bytes)),
            Err(StateError::Refused)
        );
        assert_eq!(eligible.active_integrity_claim(), Some(claim));
        eligible.leave_integrity_claim();
        assert!(!eligible.integrity_mode());
        assert_eq!(eligible.active_integrity_claim(), None);
        assert_eq!(
            eligible.enter_integrity_claim(claim),
            Err(top_host_api::DebugError::IntegrityRequiresColdBoot)
        );
        eligible
            .load_state(StateContext::File, StateSource::Bytes(&bytes))
            .unwrap();
        assert_eq!(eligible.active_integrity_claim(), None);
    }
    let mut eligible = mk(
        NgcdOptions {
            speed: CdSpeed::Native,
            protection: ProtectionMode::On,
            rules: ProtectionRules::empty(),
        },
        NgcdFirmwareClass::Stock,
        false,
    );
    eligible.set_integrity_mode(true).unwrap();
    assert_eq!(
        eligible.active_integrity_claim(),
        Some(IntegrityClaim::Hardcore)
    );
    eligible.set_integrity_mode(false).unwrap();
    assert_eq!(eligible.active_integrity_claim(), None);
    let replay = eligible.replay_identity();
    assert_eq!(replay.speed, CdSpeed::Native);
    assert_eq!(replay.protection, ProtectionMode::On);
    assert_eq!(replay.firmware_class, NgcdFirmwareClass::Stock);

    // 6) `from_ngcd_system` derives firmware class from the firmware hash rather than
    // assuming Stock, so an uncatalogued/synthetic ROM fails closed for claims.
    let mut derived = NgcdSession::from_ngcd_system(
        System::ngcd_boot_with_options(
            PROFILE,
            build_fw(&idle),
            None,
            NonZeroU64::MIN,
            Box::new([disc(1)]),
            Some(0),
            NgcdOptions {
                speed: CdSpeed::Native,
                protection: ProtectionMode::On,
                rules: ProtectionRules::empty(),
            },
        )
        .unwrap(),
    );
    assert_eq!(
        derived.resolved_settings().firmware_class,
        NgcdFirmwareClass::DiagnosticOverride
    );
    for claim in claims {
        assert!(derived.enter_integrity_claim(claim).is_err());
    }
}

/// Synthetic firmware for the debugger smoke: release the Z80, which runs a
/// NOP sled through zeroed RAM, then count in D0 forever.
fn debug_firmware() -> Firmware {
    let mut system = vec![0; SYSTEM_ROM_LEN];
    system[..8].copy_from_slice(&[0x00, 0x10, 0xd0, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    let code: [u16; 7] = [
        0x13fc, 1, 0x00ff, 0x0183, // c00100: move.b #1,$ff0183
        0x7002, // c00108: moveq #2,d0
        0x5280, // c0010a: addq.l #1,d0
        0x60fc, // c0010c: bra.s c0010a
    ];
    for (bytes, word) in system[0x100..].chunks_exact_mut(2).zip(code) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    Firmware::from_normalized(system.into(), vec![0; ZOOM_ROM_LEN].into()).unwrap()
}

fn debug_boot() -> NgcdSession {
    NgcdSession::from_ngcd_system(
        System::ngcd_boot_with_media(
            PROFILE,
            debug_firmware(),
            None,
            NonZeroU64::MIN,
            Box::default(),
            None,
        )
        .unwrap(),
    )
}

/// Run one `run_frame` and return its outcome, appending its PCM.
pub(super) fn debug_field(session: &mut NgcdSession, pcm: &mut Audio) -> RunOutcome {
    let mut effects = Audio::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: pcm,
        effects: &mut effects,
    };
    session.run_frame(
        RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        },
        &mut out,
    )
}

pub(super) fn stop_of(outcome: RunOutcome) -> top_host_api::DebugStop {
    let RunOutcome::Stopped(reason) = outcome else {
        panic!("expected a debugger stop, got {outcome:?}")
    };
    assert_eq!(reason.stops.len(), 1, "{reason:?}");
    reason.stops.into_iter().next().unwrap()
}

pub(super) fn register(session: &mut NgcdSession, source: SourceId, name: &str) -> u64 {
    session
        .probe()
        .unwrap()
        .registers(source)
        .unwrap()
        .into_iter()
        .find(|r| r.name == name)
        .unwrap()
        .value
}

/// The desktop's path: `CoreSession::probe` for rules and steps, `run_frame`
/// to continue. Stops on both CPUs leave PCM and the machine identical to an
/// undisturbed run over the same fields.
#[test]
#[allow(clippy::too_many_lines)]
fn debugger_breakpoints_and_steps_on_both_cpus_preserve_pcm_and_state() {
    use crate::debug::neo::{NEO_M68K, NEO_M68K_SPACE, NEO_Z80, NEO_Z80_SPACE};
    use top_host_api::{DebugError, Rule, RuleSelector, StepUnit, StopDetail};

    let mut plain = debug_boot();
    let mut plain_pcm = Audio::default();
    for _ in 0..2 {
        assert_eq!(
            debug_field(&mut plain, &mut plain_pcm),
            RunOutcome::FrameDone
        );
    }

    let mut session = debug_boot();
    let mut pcm = Audio::default();
    let probe = session.probe().unwrap();
    let names: Vec<_> = probe
        .cpus()
        .iter()
        .map(|cpu| (cpu.source, cpu.name))
        .collect();
    assert_eq!(names, [(NEO_M68K, "68000"), (NEO_Z80, "Z80")]);
    assert_eq!(probe.address_spaces().len(), 12);
    assert!(!probe.armed());
    assert_eq!(
        probe.set_rule(Rule {
            source: NEO_M68K,
            selector: RuleSelector::Field { index: 0 },
        }),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(probe.step(StepUnit::Line), Err(DebugError::Unsupported));
    let main_bp = probe
        .set_rule(Rule {
            source: NEO_M68K,
            selector: RuleSelector::Instruction { pc: 0xc0_010a },
        })
        .unwrap();

    // 68000 breakpoint: stops before ADDQ, with MOVEQ retired.
    let stop = stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!(stop.source, NEO_M68K);
    assert_eq!(stop.rule_id, main_bp);
    assert_eq!(stop.detail, StopDetail::Instruction { pc: 0xc0_010a });
    assert_eq!(stop.location.as_ref().unwrap().pc, 0xc0_010a);
    assert_eq!(stop.location.unwrap().bytes, [0x52, 0x80]);
    assert_eq!(register(&mut session, NEO_M68K, "D0"), 2);
    let probe = session.probe().unwrap();
    assert_eq!(probe.location(NEO_M68K).unwrap().pc, 0xc0_010a);
    let listing = probe.listing(NEO_M68K, 0xc0_0108, 3).unwrap();
    assert_eq!(
        listing.iter().map(|row| row.pc).collect::<Vec<_>>(),
        [0xc0_0108, 0xc0_010a, 0xc0_010c]
    );

    // The read views: CPU maps decode storage, ports refuse, storage is physical.
    let mut code = [0; 4];
    probe.peek(NEO_M68K_SPACE, 0xc0_0108, &mut code).unwrap();
    assert_eq!(code, [0x70, 0x02, 0x52, 0x80]);
    let mut rom = [0; 4];
    probe.peek(AddressSpace(3), 0x108, &mut rom).unwrap();
    assert_eq!(rom, code);
    assert_eq!(
        probe.peek(NEO_M68K_SPACE, 0x30_0000, &mut [0]),
        Err(DebugError::Unavailable)
    );
    assert_eq!(
        probe.peek(NEO_Z80_SPACE, 0xffff, &mut [0, 0]),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(probe.memory_len(AddressSpace(2)), Some(0x20_0000));

    // 68000 instruction step: one ADDQ, then the stop moves to BRA.
    let step_id = probe
        .step(StepUnit::Instruction { master: NEO_M68K })
        .unwrap();
    probe.clear_rule(main_bp).unwrap();
    let stop = stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!(stop.rule_id, step_id);
    assert_eq!(
        stop.detail,
        StopDetail::Step(StepUnit::Instruction { master: NEO_M68K })
    );
    assert_eq!(register(&mut session, NEO_M68K, "D0"), 3);
    assert_eq!(
        session.probe().unwrap().location(NEO_M68K).unwrap().pc,
        0xc0_010c
    );

    // Z80 breakpoint inside the NOP sled, then one Z80 step.
    let probe = session.probe().unwrap();
    let sound_bp = probe
        .set_rule(Rule {
            source: NEO_Z80,
            selector: RuleSelector::Instruction { pc: 0x0010 },
        })
        .unwrap();
    let stop = stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!((stop.source, stop.rule_id), (NEO_Z80, sound_bp));
    assert_eq!(stop.detail, StopDetail::Instruction { pc: 0x10 });
    assert_eq!(stop.location.unwrap().bytes, [0x00]);
    let probe = session.probe().unwrap();
    probe.clear_rule(sound_bp).unwrap();
    let step_id = probe
        .step(StepUnit::Instruction { master: NEO_Z80 })
        .unwrap();
    let stop = stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!((stop.source, stop.rule_id), (NEO_Z80, step_id));
    assert_eq!(session.probe().unwrap().location(NEO_Z80).unwrap().pc, 0x11);
    assert!(!session.probe().unwrap().armed());

    // A field step finishes the interrupted field and stops at its end.
    let step_id = session.probe().unwrap().step(StepUnit::Field).unwrap();
    assert!(!session.probe().unwrap().armed());
    let RunOutcome::Stopped(reason) = debug_field(&mut session, &mut pcm) else {
        panic!("expected a field step stop")
    };
    assert!(reason.field_finalized && !reason.step_pending);
    assert_eq!(reason.cut, Time::ngcd(Grid::FIELD));
    assert_eq!(reason.stops[0].rule_id, step_id);
    assert_eq!(reason.stops[0].detail, StopDetail::FieldEnd);
    assert!(session.retained_picture().is_some());

    // Disarmed, the session finishes the second field as the plain run did.
    assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
    assert_eq!(session.cut(), plain.cut());
    assert_eq!(pcm, plain_pcm);
    assert_eq!(session.digests(), plain.digests());
    assert_eq!(
        save(&mut session, StateContext::SameBinary),
        save(&mut plain, StateContext::SameBinary)
    );
}

/// Plan D10: an integrity claim withholds the probe and drops every rule.
#[test]
fn integrity_claim_closes_the_debugger_gate() {
    use crate::debug::neo::NEO_M68K;
    use top_core::ngcd::{CdSpeed, NgcdOptions, ProtectionMode, ProtectionRules};
    use top_host_api::{Rule, RuleSelector};

    let system = System::ngcd_boot_with_options(
        PROFILE,
        debug_firmware(),
        None,
        NonZeroU64::MIN,
        Box::new([disc(1)]),
        Some(0),
        NgcdOptions {
            speed: CdSpeed::Native,
            protection: ProtectionMode::On,
            rules: ProtectionRules::empty(),
        },
    )
    .unwrap();
    let mut session =
        NgcdSession::from_ngcd_system_with_firmware_class(system, NgcdFirmwareClass::Stock);
    let rule = Rule {
        source: NEO_M68K,
        selector: RuleSelector::Instruction { pc: 0xc0_010a },
    };
    session.probe().unwrap().set_rule(rule.clone()).unwrap();
    session
        .enter_integrity_claim(IntegrityClaim::Verify)
        .unwrap();
    assert!(session.probe().is_none());
    assert_eq!(
        Probe::set_rule(&mut session, rule),
        Err(top_host_api::DebugError::Refused)
    );
    assert_eq!(
        top_host_api::Ym2610ProbeExt::ym2610_adpcm(
            &session,
            &top_host_api::Ym2610ProvenanceQuery::default()
        ),
        Err(top_host_api::DebugError::Refused)
    );
    assert_eq!(Probe::memory_len(&session, AddressSpace(2)), None);
    assert_eq!(
        Probe::edit_memory(&mut session, AddressSpace(2), 0, &[1]),
        Err(top_host_api::DebugError::Refused)
    );
    let mut pcm = Audio::default();
    assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
    session.leave_integrity_claim();
    assert!(session.probe().unwrap().rules().is_empty());
}

/// Compared here, so that a failure does not print two whole states.
fn holds(session: &mut NgcdSession, state: &[u8]) -> bool {
    save(session, StateContext::SameInstance) == state
}

/// ADR-0071 step 4: going back reaches the state that was saved at that cut.
#[test]
fn history_reaches_the_saved_states() {
    let mut session = boot(PROFILE, true);
    let len = session.positional_len();
    assert!(session.configure_rewind(64 * len, 40));
    let mut saved: Vec<(Time, Vec<u8>)> = Vec::new();
    let mut random = 0x9E37_79B9_u32;
    for round in 0..12_usize {
        for step in 0..9_usize {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let at = session.cut();
            pad(&mut session, at, 0, (random >> 16) as u16 & 0xfff);
            field(&mut session, ExecutionPhase::Retained);
            let capture = session.capture_rewind().unwrap().unwrap();
            // Some results are late, and some never come.
            if step % 3 != 0
                && let Some(result) = capture.compress()
            {
                assert!(session.accept_rewind(result));
            }
            assert!(session.capture_rewind().unwrap().is_none());
            let state = save(&mut session, StateContext::SameInstance);
            saved.push((session.cut(), state));
        }
        saved.drain(..saved.len().saturating_sub(41));
        // Half of the times from inside the field after the newest cut.
        if round % 2 == 1 {
            let stop = Time::ngcd(session.cut().edge + Grid::FIELD / 2);
            let mut recovery = session.new_slot();
            let system = &mut session.system;
            drop(system.run_until(&mut Play, stop, &mut recovery));
            assert_eq!(session.cut(), stop);
        }
        let live = session.cut();
        let available = session.rewind_available();
        saved.retain(|(cut, _)| cut.edge < live.edge);
        assert_eq!(available, saved.len());
        assert_eq!(session.rewind(available + 1), Err(StateError::Invalid));
        assert_eq!(session.rewind(0), Err(StateError::Invalid));
        let fields = 1 + round * 5 % available;
        session.rewind(fields).unwrap();
        saved.truncate(available - fields + 1);
        let (cut, state) = saved.last().unwrap();
        assert_eq!(session.cut(), *cut);
        assert!(holds(&mut session, state));
    }
}

/// Strict hardware rules, and a program that counts in work RAM until a button
/// is down. It then starts a DMA that those rules stop.
fn strict_boot() -> NgcdSession {
    let mut system = vec![0; SYSTEM_ROM_LEN];
    system[..8].copy_from_slice(&[0x00, 0x10, 0xd0, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    let code: [u16; 33] = [
        0x23fc, 0x0000, 0x0800, 0x00ff, 0x0064, // move.l #$800,$ff0064
        0x23fc, 0x0000, 0x0000, 0x00ff, 0x0068, // move.l #0,$ff0068
        0x23fc, 0x0000, 0x0001, 0x00ff, 0x0070, // move.l #1,$ff0070
        0x33fc, 0xffcd, 0x00ff, 0x007e, // move.w #$ffcd,$ff007e
        0x52b9, 0x0010, 0x0000, // count: addq.l #1,$100000
        0x1039, 0x0030, 0x0000, // move.b $300000,d0
        0x0c00, 0x00ff, // cmpi.b #$ff,d0
        0x67ee, // beq.s count
        0x13fc, 0x0040, 0x00ff, 0x0061, // move.b #$40,$ff0061
        0x60fe, // bra.s *
    ];
    for (bytes, word) in system[0x100..].chunks_exact_mut(2).zip(code) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    let firmware = Firmware::from_normalized(system.into(), vec![0; ZOOM_ROM_LEN].into()).unwrap();
    let strict = top_core::VideoHacks::STRICT;
    NgcdSession::from_ngcd_system(
        System::ngcd_boot_with_hypotheses(PROFILE, firmware, None, NonZeroU64::MIN, strict)
            .unwrap(),
    )
}

/// ADR-0071 step 7: the mirror is also where a stopped run starts again, and
/// the confirmed cut of the hidden field. None of that shows in a state.
#[test]
fn a_fault_in_a_hidden_field_leaves_the_mirror_and_the_history() {
    let outcome = |ahead, rewind| {
        let mut session = strict_boot();
        session.set_run_ahead(NonZeroU8::new(ahead));
        if rewind {
            assert!(session.enable_rewind(64 * session.positional_len()));
        }
        let mut pcm = Audio::default();
        let mut saved = Vec::new();
        for next in 1..=4 {
            // The button goes down in the field after the fourth.
            if next == 4 {
                pad(&mut session, Time::ngcd(4 * Grid::FIELD), 0, 1);
            }
            let result = debug_field(&mut session, &mut pcm);
            assert_eq!(result, RunOutcome::FrameDone, "field {next}, ahead {ahead}");
            let states = &session.states;
            assert_eq!(session.recovery.is_some(), !rewind || ahead > 1);
            assert_eq!(states.rewind.is_some(), rewind);
            saved.push(save(&mut session, StateContext::SameInstance));
            assert_eq!(session.capture_rewind().unwrap().is_some(), rewind);
        }
        let RunOutcome::Stopped(reason) = debug_field(&mut session, &mut pcm) else {
            panic!("the DMA did not stop the fifth field")
        };
        assert!(!reason.device_errors.is_empty());
        assert!(reason.cut.edge > 4 * Grid::FIELD && reason.cut.edge < 5 * Grid::FIELD);
        let stopped = save(&mut session, StateContext::SameInstance);
        if rewind {
            assert_eq!(session.rewind_available(), 4);
            session.rewind(1).unwrap();
            assert!(holds(&mut session, &saved[3]));
            // The way back is the same after a second stop at the same place.
            let again = debug_field(&mut session, &mut pcm);
            assert!(matches!(again, RunOutcome::Stopped(again) if again.cut == reason.cut));
            assert!(holds(&mut session, &stopped));
            session.rewind(3).unwrap();
            assert!(holds(&mut session, &saved[1]));
        }
        (reason.cut, saved, stopped)
    };
    let plain = outcome(0, false);
    for (ahead, rewind) in [(1, false), (2, false), (0, true), (1, true), (2, true)] {
        // Compared here, so that a failure does not print whole states.
        assert!(outcome(ahead, rewind) == plain, "ahead {ahead}, {rewind}");
    }
}

#[test]
fn a_long_way_back_takes_few_records() {
    let mut session = boot(PROFILE, true);
    let len = session.positional_len();
    let mut random = 0x9E37_79B9_u32;
    // Each row: how far to go back, and how many records that takes.
    for jumps in [&[(130, 4)][..], &[(6, 3), (122, 20), (2, 2)]] {
        assert!(session.enable_rewind(64 * len));
        let mut ends = Vec::new();
        let mut cut = 131;
        for (back, _) in jumps {
            cut -= back;
            ends.push(cut);
        }
        let mut states = Vec::new();
        for cut in 1..=131 {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let at = session.cut();
            pad(&mut session, at, 0, (random >> 16) as u16 & 0xfff);
            field(&mut session, ExecutionPhase::Retained);
            let capture = session.capture_rewind().unwrap().unwrap();
            // One of the joined records never comes.
            if cut != 97
                && let Some(result) = capture.compress()
            {
                assert!(session.accept_rewind(result));
            }
            if ends.contains(&cut) {
                states.push(save(&mut session, StateContext::SameInstance));
            }
        }
        for &(back, records) in jumps {
            let history = session.states.rewind.as_ref().unwrap();
            assert_eq!(history.records(back), records);
            session.rewind(back).unwrap();
            assert!(holds(&mut session, &states.pop().unwrap()));
        }
    }
}

/// ADR-0071 §5.2: without memory, cuts older than two seconds go first, three
/// of each four, and the history stays as long as it was.
#[test]
fn an_old_history_gets_coarser_before_it_gets_shorter() {
    const CUTS: usize = 200;
    let mut session = boot(PROFILE, true);
    let len = session.positional_len();
    let mut random = 0x9E37_79B9_u32;
    // The session may give up cuts, or somebody counts them.
    for every_cut in [false, true] {
        assert!(session.enable_rewind(64 * len));
        let mut hashes = Vec::new();
        for _ in 0..CUTS {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let at = session.cut();
            pad(&mut session, at, 0, (random >> 16) as u16 & 0xfff);
            field(&mut session, ExecutionPhase::Retained);
            let mut capture = session.capture_rewind().unwrap().unwrap();
            if every_cut {
                capture = capture.keep_every_cut();
            }
            if let Some(result) = capture.compress() {
                assert!(session.accept_rewind(result));
            }
            let state = save(&mut session, StateContext::SameInstance);
            hashes.push((session.cut(), top_state::xxh64(0, &state)));
        }
        let kept = |session: &mut NgcdSession| {
            let history = session.states.rewind.as_ref().unwrap();
            history.cuts().map(|cut| cut.edge).collect::<Vec<_>>()
        };
        assert_eq!(kept(&mut session).len(), CUTS);
        // One byte too few, again and again.
        let shrink = |session: &mut NgcdSession| {
            let (captures, bytes, _) = session.rewind_storage();
            let history = session.states.rewind.as_mut().unwrap();
            history.set_limits(bytes - 1, 600);
            let (after, less, limited) = session.rewind_storage();
            assert!(less < bytes);
            (captures - after, limited)
        };
        if every_cut {
            assert_eq!(shrink(&mut session), (1, true));
            continue;
        }
        for groups in 1..=19 {
            assert_eq!(shrink(&mut session), (0, false), "group {groups}");
            assert_eq!(kept(&mut session).len(), CUTS - 3 * groups);
            assert_eq!(session.rewind_available(), CUTS - 1);
        }
        // Of 199 records the newest 120 stay single, and 79 hold 19 groups.
        let last = shrink(&mut session);
        assert_eq!(last, (4, true), "nothing is left to join");
        let cuts = kept(&mut session);
        let hash_at = |edge: u64| {
            let found = hashes.iter().find(|(cut, _)| cut.edge == edge);
            found.unwrap().1
        };
        // Field by field in the newest two seconds, and then by fours. The way
        // back also takes longer records that end at a kept cut.
        for back in [1, 6, 113, 1, 3, 20, 41] {
            let live = session.cut().edge;
            session.rewind(back).unwrap();
            let edge = session.cut().edge;
            assert!(cuts.contains(&edge));
            let aimed = live - back as u64 * Grid::FIELD;
            let next = cuts.iter().filter(|&&cut| cut <= aimed).max();
            assert_eq!(Some(&edge), next, "{back} back");
            let state = save(&mut session, StateContext::SameInstance);
            assert!(top_state::xxh64(0, &state) == hash_at(edge), "{back} back");
        }
        // A new field continues from there.
        let left = session.rewind_available();
        field(&mut session, ExecutionPhase::Retained);
        let capture = session.capture_rewind().unwrap().unwrap();
        let _ = capture
            .compress()
            .map(|result| session.accept_rewind(result));
        assert_eq!(session.rewind_available(), left + 1);
    }
}

#[test]
fn a_smaller_limit_shortens_the_history_at_once() {
    let mut session = boot(PROFILE, true);
    let len = session.positional_len();
    assert!(session.configure_rewind(64 * len, 600));
    for _ in 0..12 {
        field(&mut session, ExecutionPhase::Retained);
        session.capture_rewind().unwrap().unwrap();
    }
    let (_, all, _) = session.rewind_storage();
    // Fewer cuts are not a lack of memory, and more keep what is there.
    assert!(session.configure_rewind(64 * len, 8));
    let (cuts, some, limited) = session.rewind_storage();
    assert_eq!((cuts, session.rewind_available(), limited), (9, 8, false));
    assert!(session.configure_rewind(64 * len, 600));
    assert_eq!(session.rewind_storage(), (9, some, false));
    assert!(some < all);

    // Less memory drops the oldest cuts first. The newest always stays.
    let states = &mut *session.states;
    let history = states.rewind.as_mut().unwrap();
    history.set_limits(some - 1, 600);
    let (cuts, less, limited) = session.rewind_storage();
    assert_eq!((cuts, limited), (8, true));
    assert!(less < some);
    session.rewind(7).unwrap();
    assert_eq!(session.cut(), Time::ngcd(Grid::FIELD * 5));

    // A machine that does not fit at all ends the history.
    session.states.rewind.as_mut().unwrap().set_limits(1, 600);
    field(&mut session, ExecutionPhase::Retained);
    assert!(session.capture_rewind().unwrap().is_none());
    assert_eq!(session.rewind_storage(), (0, 0, true));

    // A forgotten history starts again from the present cut.
    assert!(session.enable_rewind(64 * len));
    field(&mut session, ExecutionPhase::Retained);
    session.capture_rewind().unwrap().unwrap();
    assert_eq!(session.rewind_available(), 0);
}

#[test]
fn a_late_or_damaged_result_never_reaches_the_machine() {
    let mut session = boot(PROFILE, true);
    let len = session.positional_len();
    assert!(session.configure_rewind(64 * len, 4));
    let mut captures = Vec::new();
    for _ in 0..7 {
        field(&mut session, ExecutionPhase::Retained);
        captures.push(session.capture_rewind().unwrap().unwrap());
    }
    // The cuts of fields 3 to 7 are left, and going back drops 6 and 7.
    session.rewind(2).unwrap();
    let before = session.rewind_storage();
    let mut late = captures.into_iter();
    for _ in 0..2 {
        assert!(!session.accept_rewind(late.next().unwrap().damaged()));
    }
    // The way back from the oldest cut is gone, though the cut is not.
    assert!(!session.accept_rewind(late.next().unwrap().damaged()));
    let good = late.next().unwrap();
    let bad = late.next().unwrap();
    for dropped in late {
        assert!(!session.accept_rewind(dropped.damaged()));
    }
    assert_eq!(session.rewind_storage(), before);

    assert!(session.accept_rewind(good.compress().unwrap()));
    assert!(session.accept_rewind(bad.damaged()));
    field(&mut session, ExecutionPhase::Retained);
    let live = save(&mut session, StateContext::SameInstance);
    assert_eq!(session.rewind(2), Err(StateError::Invalid));
    assert!(holds(&mut session, &live));
    assert_eq!(session.rewind_available(), 0);
    // The history starts again.
    session.capture_rewind().unwrap().unwrap();
    field(&mut session, ExecutionPhase::Retained);
    session.rewind(1).unwrap();
    assert!(holds(&mut session, &live));
}
