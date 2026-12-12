// SPDX-License-Identifier: MPL-2.0
use super::*;
use alloc::sync::Arc;
use top_core::{
    CdMedia, CdTrack, Frame, FrameSource, MediaFault, SectorKind,
    ngcd::{Disc, Firmware, SYSTEM_ROM_LEN, ZOOM_ROM_LEN},
};

const PROFILE: Profile = Profile {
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
struct Audio(Vec<[i16; 2]>, Option<u64>);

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

fn save(session: &mut NgcdSession, context: StateContext) -> Vec<u8> {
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
    session.capture_rewind().unwrap().unwrap();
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
    play(
        &mut straight.system,
        &mut straight.recovery,
        Time::ngcd(at.edge - 1),
        &mut pcm,
        None,
    )
    .unwrap();
    play(
        &mut straight.system,
        &mut straight.recovery,
        at,
        &mut pcm,
        None,
    )
    .unwrap();
    assert_eq!(pcm.0.len(), 400);
    assert_eq!(straight.tray(), (false, Some(0)));
    let positional = save(&mut straight, StateContext::SameBinary);
    let mut restored = boot(PROFILE, true);
    restored
        .load_bytes(StateContext::SameBinary, &positional)
        .unwrap();
    for session in [&mut straight, &mut restored] {
        let mut single = Audio::default();
        play(
            &mut session.system,
            &mut session.recovery,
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

    // 5) Eligible Stock + Native + Protection On admits all 3 claims and records resolved options.
    let mut eligible = mk(
        NgcdOptions {
            speed: CdSpeed::Native,
            protection: ProtectionMode::On,
            rules: ProtectionRules::empty(),
        },
        NgcdFirmwareClass::Stock,
        false,
    );
    for claim in claims {
        eligible.enter_integrity_claim(claim).unwrap();
        assert!(eligible.integrity_mode());
        eligible.leave_integrity_claim();
        assert!(!eligible.integrity_mode());
    }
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
