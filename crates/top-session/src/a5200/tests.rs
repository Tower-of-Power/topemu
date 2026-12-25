// SPDX-License-Identifier: MPL-2.0

use super::*;
use top_core::a5200::{Device, FIRST_FIELD_CUT, Model};
use top_core::cartridge::a5200::{Scheme, resolve};
use top_host_api::{FieldInfo, TrackballInput, a5200::ControllerInput};

const CONTROL: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

#[derive(Default)]
struct Output(Vec<[i16; 2]>);
impl top_host_api::AudioSink for Output {
    fn push(&mut self, pcm: PcmBatch<'_>) {
        self.0.extend_from_slice(pcm.frames);
    }
}
impl top_host_api::EffectSink for Output {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

fn fixture_with(config: Config, seed: A5200Seed) -> A5200Session {
    fixture_with_program(
        config,
        seed,
        &[
            0x78, 0xa9, 0x28, 0x8d, 0x1a, 0xc0, 0xe6, 0x80, 0x4c, 0x06, 0xb0,
        ],
    )
}

fn fixture_with_program(config: Config, seed: A5200Seed, program: &[u8]) -> A5200Session {
    let mut image = [0; 4096];
    image[..program.len()].copy_from_slice(program);
    let mut bios = [0; 2048];
    bios[0x7fa..].copy_from_slice(&[0, 0xb0, 0, 0xb0, 0, 0xb0]);
    A5200Session::boot(
        &resolve(&image, None).unwrap(),
        config,
        FirmwareRole::Testboot,
        Some(&bios),
        seed,
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn fixture() -> A5200Session {
    fixture_with(Config::default(), A5200Seed::Default)
}

fn field(session: &mut A5200Session) -> (u64, FrameDigests, Output, FieldInfo) {
    let mut pcm = Output::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut pcm,
        effects: &mut Output::default(),
    };
    assert_eq!(session.run_frame(CONTROL, &mut out), RunOutcome::FrameDone);
    assert!(matches!(out.video, VideoOut::Software(_)));
    let info = session.native_field().unwrap().info;
    (
        session.state_hash().unwrap(),
        session.digests().unwrap(),
        pcm,
        info,
    )
}

#[test]
fn rewind_and_runahead_keep_the_retained_timeline() {
    let mut straight = fixture();
    let mut rewind = fixture();
    let mut ahead = fixture();
    rewind.configure_rewind(3).unwrap();
    ahead.set_run_ahead(NonZeroU8::new(2)).unwrap();

    let mut last = None;
    for n in 0..4 {
        let (hash, digests, pcm, info) = field(&mut straight);
        for session in [&mut rewind, &mut ahead] {
            let (other, other_digests, other_pcm, other_info) = field(session);
            session.capture_rewind().unwrap();
            assert_eq!(
                (other, other_digests, other_pcm.0, other_info),
                (hash, digests, pcm.0.clone(), info)
            );
        }
        if n == 0 {
            assert_eq!(straight.cut(), Time::md(FIRST_FIELD_CUT));
            assert!(!info.aligned);
        } else {
            assert!(info.aligned);
        }
        last = Some((hash, digests, pcm.0, info));
    }
    rewind.rewind(1).unwrap();
    let (hash, digests, pcm, info) = field(&mut rewind);
    assert_eq!(Some((hash, digests, pcm.0, info)), last);
}

#[test]
fn split_restored_and_stopped_fields_preserve_output_and_journal() {
    let mut straight = fixture();
    let mut split = fixture();
    let mut stopped = fixture();
    straight.inspect(true, None).unwrap();
    split.inspect(true, None).unwrap();
    stopped.inspect(true, Some(0x0080)).unwrap();

    let (hash, digest, expected_pcm, info) = field(&mut straight);
    let expected_journal = straight.observer_journal();
    split.advance_to(Time::md(12_017)).unwrap();
    let mut checkpoint = split.checkpoint().unwrap();
    for _ in 0..2 {
        let actual = field(&mut split);
        assert_eq!(
            (actual.0, actual.1, actual.2.0.as_slice(), actual.3),
            (hash, digest, expected_pcm.0.as_slice(), info)
        );
        assert_eq!(split.observer_journal(), expected_journal);
        split.restore_checkpoint(&mut checkpoint).unwrap();
    }
    let mut pcm = Output::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut pcm,
        effects: &mut Output::default(),
    };
    let RunOutcome::Stopped(reason) = stopped.run_frame(CONTROL, &mut out) else {
        panic!("expected an exclusive bus stop");
    };
    assert_eq!(reason.field_target, Time::md(FIRST_FIELD_CUT));
    assert_eq!(reason.stops.len(), 1);
    assert!(pcm.0.is_empty());
    stopped.inspect(true, None).unwrap();
    let actual = field(&mut stopped);
    assert_eq!(
        (actual.0, actual.1, actual.2.0, actual.3),
        (hash, digest, expected_pcm.0, info)
    );
    assert_eq!(stopped.observer_journal(), expected_journal);
}

#[test]
fn foreign_file_leaves_the_existing_timeline_intact() {
    let mut original = fixture();
    field(&mut original);
    let file = original.save_bytes(StateContext::File).unwrap().to_vec();
    let pos = original
        .save_bytes(StateContext::SameBinary)
        .unwrap()
        .to_vec();
    let mut wrong = fixture_with(
        Config {
            model: Model::UniversalTwoPort,
            ..Config::default()
        },
        A5200Seed::Default,
    );
    wrong.inspect(true, None).unwrap();
    let (before, digests, _, info) = field(&mut wrong);
    let journal = wrong.observer_journal().to_vec();
    for (ctx, bytes) in [(StateContext::File, file), (StateContext::SameBinary, pos)] {
        assert_eq!(wrong.load_bytes(ctx, &bytes), Err(StateError::Incompatible));
        assert_eq!(wrong.state_hash().unwrap(), before);
        assert_eq!(wrong.digests(), Some(digests));
        assert_eq!(wrong.native_field().unwrap().info, info);
        assert_eq!(wrong.observer_journal(), journal);
    }
}

#[test]
fn stock_launch_refuses_a_missing_or_unrecognized_monitor() {
    let image = [0; 4096];
    let resolved = resolve(&image, None).unwrap();
    for (firmware, expected) in [
        (None, Error::MissingFirmware),
        (Some([0; 2048].as_slice()), Error::UnknownStockFirmware),
        (Some([0; 10].as_slice()), Error::FirmwareLength),
    ] {
        assert!(matches!(
            A5200Session::boot(&resolved, Config::default(), FirmwareRole::Stock, firmware,
                A5200Seed::Default, NonZeroU64::MIN),
            Err(error) if error == expected
        ));
    }
}

#[test]
fn claim_dispatch_requires_eligible_cold_identity() {
    let mut session = fixture();
    assert_eq!(
        session.enter_integrity_claim(IntegrityClaim::Hardcore, None),
        Err(DebugError::Refused)
    );

    // Synthetic identity facts exercise the policy without shipping a BIOS
    // or catalogued game. A real boot can only obtain Stock through validation.
    for provenance in [
        Provenance::Override,
        Provenance::Header,
        Provenance::Heuristic,
        Provenance::Hash,
    ] {
        let mut session = fixture();
        session.staging.firmware = FirmwareRole::Stock;
        session.staging.provenance = provenance;
        session.staging.catalogued = provenance == Provenance::Hash;
        let peer = session.boot_identity().unwrap();
        let entry = session.enter_integrity_claim(IntegrityClaim::Ranked, Some(peer));
        if provenance != Provenance::Hash {
            assert_eq!(entry, Err(DebugError::Refused));
            continue;
        }
        assert_eq!(entry, Ok(()));
        assert_eq!(session.rewind(1), Err(StateError::Refused));
        assert_eq!(
            session.load_bytes(StateContext::File, &[]),
            Err(StateError::Refused)
        );
        assert_eq!(
            session.set_patches(top_cheats::Patches::new()),
            Err(DebugError::Refused)
        );
        assert_eq!(
            session.set_run_ahead(NonZeroU8::new(1)),
            Err(DebugError::Refused)
        );
        assert_eq!(
            session.inspect(false, Some(0xb000)),
            Err(DebugError::Refused)
        );
        session.set_presentation(A5200Presentation {
            artifact: A5200Artifact::Normal,
            ..A5200Presentation::default()
        });
        assert_eq!(
            session.active_integrity_claim(),
            Some(IntegrityClaim::Ranked)
        );
        assert!(CoreSession::probe(&mut session).is_none());
        assert!(session.open_debugger().is_ok());
        assert_eq!(session.active_integrity_claim(), None);
        assert!(CoreSession::probe(&mut session).is_some());
        assert_eq!(session.reset(ResetKind::Soft), Ok(()));
        assert!(
            session
                .enter_integrity_claim(IntegrityClaim::Ranked, Some(peer))
                .is_err()
        );
    }

    let mut session = fixture_with(Config::default(), A5200Seed::User(12));
    session.staging.firmware = FirmwareRole::Stock;
    session.staging.provenance = Provenance::Hash;
    session.staging.catalogued = true;
    assert_eq!(
        session.enter_integrity_claim(IntegrityClaim::Hardcore, None),
        Err(DebugError::Refused)
    );
}

#[test]
fn verify_takes_its_input_from_the_movie_only() {
    let qualified = || {
        let mut session = fixture();
        session.staging.firmware = FirmwareRole::Stock;
        session.staging.catalogued = true;
        session
    };
    let mut session = qualified();
    let peer = Some(session.boot_identity().unwrap());
    assert_eq!(
        session.enter_integrity_claim(IntegrityClaim::Verify, peer),
        Err(DebugError::Refused)
    );
    let mut cheated = qualified();
    let _ = cheated.set_cheats(top_cheats::Patches::from_patches([
        top_cheats::Patch::RamByte {
            address: 0x80,
            value: 1,
        },
    ]));
    assert!(cheated.enter_verify().is_err());
    assert_eq!(cheated.active_integrity_claim(), None);

    let hold = session.enter_verify().unwrap();
    // An observer that stops nothing stays allowed.
    assert_eq!(session.inspect(true, None), Ok(()));
    assert_eq!(
        session.inspect(true, Some(0xb000)),
        Err(DebugError::Refused)
    );
    session.detach_inspect();
    let input = HostEventKind::Atari5200(ControllerInput {
        port: 0,
        axes: [10, 20],
        keys: 0,
        lower_fire: true,
        upper_fire: false,
    });
    crate::verify::proof::only_the_movie_reaches(&mut session, hold, &input, false);
}

#[test]
fn hardcore_and_ranked_refuse_active_cheats_on_entry_and_while_held() {
    let qualified = || {
        let mut session = fixture();
        session.staging.firmware = FirmwareRole::Stock;
        session.staging.provenance = Provenance::Hash;
        session.staging.catalogued = true;
        session
    };
    let decode =
        |kind, code| top_cheats::decode(top_cheats::System::Atari5200, kind, code).unwrap();
    let ram = decode(top_cheats::Kind::Ram, "0123:77");
    let rom = decode(top_cheats::Kind::Rom, "0:B001:EA");

    for claim in [IntegrityClaim::Hardcore, IntegrityClaim::Ranked] {
        // Active cheat (RAM or ROM) refuses entry with the named IntegrityOption.
        for patch in [ram, rom] {
            let mut cheated = qualified();
            let peer = (claim == IntegrityClaim::Ranked).then(|| cheated.boot_identity().unwrap());
            cheated
                .set_patches(top_cheats::Patches::from_patches([patch]))
                .unwrap();
            assert_eq!(
                cheated.enter_integrity_claim(claim, peer),
                Err(DebugError::IntegrityOption(CLAIM_CHEATS))
            );
            assert_eq!(cheated.active_integrity_claim(), None);
        }

        // Clearing a cheat leaves the timeline tainted and refuses entry.
        let mut cleared = qualified();
        let peer = (claim == IntegrityClaim::Ranked).then(|| cleared.boot_identity().unwrap());
        cleared
            .set_patches(top_cheats::Patches::from_patches([ram]))
            .unwrap();
        cleared.set_patches(top_cheats::Patches::new()).unwrap();
        assert_eq!(
            cleared.enter_integrity_claim(claim, peer),
            Err(DebugError::IntegrityRequiresColdBoot)
        );
        assert_eq!(cleared.active_integrity_claim(), None);

        // With no cheat both claims enter as before and refuse enabling cheats.
        let mut clean = qualified();
        let peer = (claim == IntegrityClaim::Ranked).then(|| clean.boot_identity().unwrap());
        assert_eq!(clean.enter_integrity_claim(claim, peer), Ok(()));
        assert_eq!(clean.active_integrity_claim(), Some(claim));
        for patch in [ram, rom] {
            assert_eq!(
                clean.set_patches(top_cheats::Patches::from_patches([patch])),
                Err(DebugError::Refused)
            );
            assert_eq!(
                clean.set_cheats(top_cheats::Patches::from_patches([patch])),
                top_cheats::Support::NONE
            );
        }
        assert!(clean.cheats().is_empty());
        assert_eq!(clean.active_integrity_claim(), Some(claim));
    }
}

#[test]
fn presentation_is_downstream_of_native_evidence() {
    let mut reference = fixture();
    let mut full = fixture();
    full.set_presentation(A5200Presentation {
        palette: A5200Palette::Custom(Box::new([0xab_cdef; 256])),
        crop: A5200Crop::FullRaster,
        aspect: A5200Aspect::SquarePixels,
        artifact: A5200Artifact::Reversed,
    });
    let (hash, digests, pcm, _) = field(&mut reference);
    let (other, other_digests, other_pcm, _) = field(&mut full);
    assert_eq!((other, other_digests, other_pcm.0), (hash, digests, pcm.0));
    assert_eq!(
        reference.native_field().unwrap().codes,
        full.native_field().unwrap().codes
    );
    assert_ne!(
        reference.retained_picture().unwrap().width,
        full.retained_picture().unwrap().width
    );
}

#[test]
fn hiding_borders_crops_overscan_players_from_a_display_list() {
    let mut program = vec![0x78]; // SEI
    for (address, value) in [
        (0x1000_u16, 0x70), // Eight blank lines
        (0x1001, 0x4e),     // Mode E, LMS $1040
        (0x1002, 0x40),
        (0x1003, 0x10),
        (0x1004, 0x41), // JVB $1000
        (0x1005, 0x00),
        (0x1006, 0x10),
        (0x1040, 0x55), // First four clocks use PF0
        (0xc000, 36),   // HPOSP0
        (0xc001, 218),  // HPOSP1
        (0xc00d, 0x80), // GRAFP0
        (0xc00e, 0x80), // GRAFP1
        (0xc012, 0x08), // COLPM0
        (0xc013, 0x08), // COLPM1
        (0xc016, 0x0e), // COLPF0
        (0xc01a, 0x00), // COLBK
        (0xd402, 0x00), // DLISTL
        (0xd403, 0x10), // DLISTH
        (0xd400, 0x22), // Display-list DMA and normal playfield
    ] {
        let [lo, hi] = address.to_le_bytes();
        program.extend_from_slice(&[0xa9, value, 0x8d, lo, hi]); // LDA #value / STA address
    }
    let idle = 0xb000 + u16::try_from(program.len()).unwrap();
    let [lo, hi] = idle.to_le_bytes();
    program.extend_from_slice(&[0x4c, lo, hi]);
    let mut session = fixture_with_program(Config::default(), A5200Seed::Default, &program);
    let default = session.av_info();
    assert_eq!((default.width, default.height), (336, 240));

    field(&mut session);
    field(&mut session);
    let hidden = session.retained_picture().unwrap().pixels.to_vec();

    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: A5200_CROP_KEY.into(),
                value: "full".into(),
            },
        })
        .unwrap();
    field(&mut session);
    let shown = session.retained_picture().unwrap();
    assert_eq!((shown.width, shown.height), (376, 240));
    assert_eq!(
        default.aspect.numerator * 47,
        default.aspect.denominator.get() * 56
    );
    assert_eq!(
        shown.aspect.numerator * 3,
        shown.aspect.denominator.get() * 4
    );

    let pixel = |x: usize, raster: usize| {
        let at = (raster - 8) * shown.pitch as usize + (x - 34) * 8;
        u32::from_ne_bytes(shown.pixels[at..at + 4].try_into().unwrap())
    };
    let palette = A5200Palette::default();
    let player = present::colour(&palette, 0x08);
    assert_eq!(pixel(36, 16), player);
    assert_eq!(pixel(218, 16), player);
    assert_eq!(pixel(48, 16), present::colour(&palette, 0x0e));
    assert_ne!(player, 0);
    for (hidden, shown) in hidden
        .chunks_exact(336 * 4)
        .zip(shown.pixels.chunks_exact(376 * 4))
    {
        assert_eq!(hidden, &shown[20 * 4..356 * 4]);
    }
}

#[test]
fn rom_and_ram_patches_are_checked_before_installing() {
    let mut session = fixture();
    let decode =
        |kind, code| top_cheats::decode(top_cheats::System::Atari5200, kind, code).unwrap();
    let rom = decode(top_cheats::Kind::Rom, "0:B001:EA");
    let invalid_bank = decode(top_cheats::Kind::Rom, "1:B001:00");
    let ram = decode(top_cheats::Kind::Ram, "0123:77");
    session
        .set_patches(top_cheats::Patches::from_patches([rom, ram]))
        .unwrap();
    assert_eq!(session.machine().a5200_peek(0xb001), 0xea);
    assert_eq!(
        session.set_patches(top_cheats::Patches::from_patches([invalid_bank])),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(session.machine().a5200_peek(0xb001), 0xea);
    // Restore the program before running, keeping the RAM patch.
    session
        .set_patches(top_cheats::Patches::from_patches([ram]))
        .unwrap();
    field(&mut session);
    assert_eq!(session.machine().a5200_peek(0x0123), 0x77);
    assert_eq!(session.machine().a5200_peek(0xb001), 0xa9);
}

#[test]
fn media_override_and_resolver_geometry_are_part_of_movie_admission() {
    let bios = [0; 2048];
    let cart = [0; 16384];
    assert!(resolve(&cart, None).is_err());
    let resolved = resolve(&cart, Some(Scheme::Linear16OneChip)).unwrap();
    let mut session = A5200Session::boot(
        &resolved,
        Config::default(),
        FirmwareRole::Testboot,
        Some(&bios),
        A5200Seed::Default,
        NonZeroU64::MIN,
    )
    .unwrap();
    let expected = session.boot_identity().unwrap();
    assert_eq!(expected.provenance, Provenance::Override);
    let resolved = resolve(&cart, Some(Scheme::Linear16TwoChip)).unwrap();
    let mut different = A5200Session::boot(
        &resolved,
        Config::default(),
        FirmwareRole::Testboot,
        Some(&bios),
        A5200Seed::Default,
        NonZeroU64::MIN,
    )
    .unwrap();
    assert_ne!(
        different.boot_identity().unwrap().fingerprint,
        expected.fingerprint
    );
}

#[test]
fn full_input_queue_refuses_trackball_motion_and_fire_as_one_report() {
    let mut config = Config::default();
    config.jacks[0] = Device::Trackball;
    let mut session = fixture_with(config, A5200Seed::Default);
    for edge in 0..63 {
        session
            .push_event(HostEvent {
                at: Some(Time::md(edge)),
                kind: HostEventKind::Atari5200(ControllerInput {
                    port: 0,
                    axes: [128; 2],
                    keys: 0,
                    lower_fire: false,
                    upper_fire: false,
                }),
            })
            .unwrap();
    }
    let before = session.state_hash().unwrap();
    assert_eq!(
        session.push_event(HostEvent {
            at: Some(Time::md(63)),
            kind: HostEventKind::Trackball {
                port: 0,
                input: TrackballInput {
                    delta: [-4, 2],
                    buttons: 3
                },
            },
        }),
        Err(EventError::Full),
    );
    assert_eq!(session.state_hash().unwrap(), before);
}

#[test]
fn open_monitor_pins_boot_identity_and_refuses_every_claim() {
    let image = [0; 4096];
    let resolved = resolve(&image, None).unwrap();
    let boot = |role, firmware| {
        A5200Session::boot(
            &resolved,
            Config::default(),
            role,
            firmware,
            A5200Seed::Default,
            NonZeroU64::MIN,
        )
        .unwrap()
    };
    let mut open = boot(FirmwareRole::Open, None);
    let mut testboot = boot(FirmwareRole::Testboot, Some(&top_core::a5200::OPEN_BIOS));
    let identity = open.boot_identity().unwrap();
    assert_eq!(
        identity.firmware,
        Some((FirmwareRole::Open, open.machine().a5200_bios_sha256()))
    );
    assert_ne!(
        identity.fingerprint,
        testboot.boot_identity().unwrap().fingerprint
    );
    // Isolate the firmware gate from cartridge provenance.
    open.staging.catalogued = true;
    for claim in [IntegrityClaim::Hardcore, IntegrityClaim::Ranked] {
        assert_eq!(
            open.enter_integrity_claim(claim, Some(identity)),
            Err(DebugError::Refused)
        );
        assert_eq!(open.active_integrity_claim(), None);
    }
}

mod chips;
mod debugger;

mod memory_tools;

#[test]
fn video_debug_capture_is_read_only_and_detaches_when_disabled() {
    let mut plain = fixture();
    let mut observed = fixture();
    assert_eq!(observed.a5200_video_tracking(), Some(false));
    observed.set_a5200_video_tracking(true).unwrap();

    // A cold field starts at raster zero. Use the next field to exercise all
    // physical lines, including vertical blanking before the visible screen.
    for index in 0..2 {
        let expected = field(&mut plain);
        let actual = field(&mut observed);
        assert_eq!(
            (actual.0, actual.1, actual.2.0, actual.3),
            (expected.0, expected.1, expected.2.0, expected.3)
        );
        if index == 0 {
            assert!(
                observed
                    .a5200_dma()
                    .unwrap()
                    .events
                    .iter()
                    .any(|event| matches!(
                        event.detail,
                        top_host_api::A5200EventDetail::Write {
                            address: 0xc01a,
                            ..
                        }
                    ) && event.pc == Some(0xb003))
            );
        }
    }
    let cut = observed.cut();
    let hash = observed.state_hash().unwrap();
    let dma = observed.a5200_dma().unwrap();
    assert!(dma.slots.iter().all(|slot| slot.owner.is_some()));
    assert_eq!(dma.screen.observed + dma.vbi.observed, 262 * 114);
    let list = observed.a5200_display_list().unwrap();
    assert_eq!(list.frame, dma.frame);
    assert!(list.picture.is_some());
    assert_eq!(list.charset[0].bytes.len(), 1024);
    assert_eq!(observed.cut(), cut);
    assert_eq!(observed.state_hash().unwrap(), hash);

    observed.set_a5200_video_tracking(false).unwrap();
    assert!(observed.staging.inspect.is_none());
    assert!(observed.a5200_dma().unwrap().frame.is_none());
}

#[test]
fn guest_fault_capture_is_opt_in_passive_and_clears() {
    use top_host_api::{DebugError, Probe, guest::GuestDiagnosticKind};

    let mut baseline = fixture();
    let mut observed = fixture();
    assert_eq!(observed.a5200_faults_tracking(), Some(false));
    assert_eq!(observed.a5200_faults_view(), Err(DebugError::Unavailable));
    observed.set_a5200_faults(true).unwrap();
    assert!(observed.a5200_faults_view().unwrap().ram_armed);
    let baseline_field = field(&mut baseline);
    let observed_field = field(&mut observed);
    assert_eq!(baseline_field.0, observed_field.0);
    assert_eq!(baseline_field.1, observed_field.1);
    assert_eq!(baseline_field.2.0, observed_field.2.0);
    let view = observed.a5200_faults_view().unwrap();
    assert!(
        view.found
            .iter()
            .any(|d| d.kind == GuestDiagnosticKind::A5200UninitialisedRam && d.address == 0x80)
    );

    observed.clear_a5200_faults().unwrap();
    assert!(observed.a5200_faults_view().unwrap().found.is_empty());
    observed.set_a5200_faults(false).unwrap();
    assert!(observed.staging.inspect.is_none());
    observed.set_a5200_faults(true).unwrap();
    assert!(!observed.a5200_faults_view().unwrap().ram_armed);
}
