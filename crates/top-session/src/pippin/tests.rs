// SPDX-License-Identifier: MPL-2.0
//! Synthetic 603 programs, silent discs and two independent save images.

use super::*;
use crate::save_set::DetachReason;
use top_core::{
    CdMedia, CdSector, CdTrack,
    pippin::{BuildError, DiscSet, EXPANSION_MIB, Kept, ROM_BYTES},
};
use top_host_api::{ControlError, DeviceInput, DevicePath};

#[path = "debug_tests.rs"]
mod debugger;

const RETAIN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

/// Load the address in r30, the word in r31, and store it.
fn store(words: &mut Vec<u32>, address: u32, value: u32) {
    words.extend([
        0x3fc0_0000 | address >> 16,
        0x63de_0000 | (address & 0xffff),
        0x3fe0_0000 | value >> 16,
        0x63ff_0000 | (value & 0xffff),
        0x93fe_0000,
    ]);
}

fn program(mut words: Vec<u32>) -> Box<[u8]> {
    words.push(0x4800_0000); // b .
    let mut rom = vec![0; ROM_BYTES];
    for (out, word) in rom[0x30_0100..].chunks_exact_mut(4).zip(words) {
        out.copy_from_slice(&word.to_be_bytes());
    }
    rom.into()
}

/// A small programmable raster, a red first dot and a blue last one.
fn raster(mut words: Vec<u32>) -> Box<[u8]> {
    let video = 0xf080_0000;
    for (at, count) in [
        (0x34, 10),
        (0x3c, 18),
        (0x40, 200),
        (0x54, 2),
        (0x58, 5),
        (0x64, 10),
    ] {
        store(&mut words, video + at, count << 20);
    }
    store(&mut words, video + 4, 16 << 20);
    store(&mut words, 0xf100_0004, 0xff00_0000);
    store(&mut words, 0xf100_0008, 0x0000_ff00);
    store(&mut words, 0xf000_0000, 0x0101_0101);
    store(&mut words, 0xf000_0004, 0x0101_0102);
    store(&mut words, video + 0x20, 1 << 24);
    program(words)
}

fn disc(end: u32) -> CdMedia {
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: false,
    };
    let sector = CdSector {
        raw: [0; 2352],
        subcode: [0; 96],
    };
    let disc = CdMedia::new([track].into(), end)
        .unwrap()
        .with_sectors(vec![sector; end as usize].into())
        .unwrap();
    let digest = disc.media_digest();
    disc.with_fingerprint(digest)
}

fn launch() -> Launch<'static> {
    let mut launch = Launch::new(Model::Atmark, raster(vec![]), CivilTime::Y2000);
    launch.discs = DiscSet::new([disc(160), disc(161)].into()).unwrap();
    launch
}

fn start(launch: Launch<'_>) -> PippinSession {
    PippinSession::boot(launch, NonZeroU64::MIN, SaveSet::new()).unwrap()
}

#[derive(Default)]
struct Sound {
    first: u64,
    count: usize,
}

impl top_host_api::AudioSink for Sound {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, PCM_RATE);
        self.first = batch.first;
        self.count += batch.frames.len();
    }
}

struct Effects;

impl top_host_api::EffectSink for Effects {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

fn run(session: &mut PippinSession, ctl: RunControl) -> Sound {
    let mut sound = Sound::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut sound,
        effects: &mut Effects,
    };
    assert_eq!(session.run_frame(ctl, &mut out), RunOutcome::FrameDone);
    if !ctl.video || ctl.phase == ExecutionPhase::Speculative {
        assert!(matches!(out.video, VideoOut::None));
    }
    sound
}

#[test]
fn pippin_expansion_probes_reach_the_fitted_banks_only() {
    // Probe the last word of each possible bank size, away from the
    // alias pages. Read both 1 MiB banks after writing both (U-5022).
    let mut words = Vec::new();
    store(&mut words, 0x020f_fffc, 1);
    store(&mut words, 0x030f_fffc, 2);
    words.extend([
        0x809e_0000, // lwz r4,0(r30)
        0x3fc0_0210, // lis r30,0x0210
        0x807e_fffc, // lwz r3,-4(r30)
    ]);
    store(&mut words, 0x023f_fffc, 4);
    words.push(0x80be_0000); // lwz r5,0(r30)
    store(&mut words, 0x027f_fffc, 8);
    words.push(0x80de_0000); // lwz r6,0(r30)
    store(&mut words, 0x02ff_fffc, 16);
    words.push(0x80fe_0000); // lwz r7,0(r30)
    let rom = raster(words);

    // Unanswered data reads follow the board policy (U-5025).
    let hole = u32::MAX;
    let cases = [
        (0, [hole; 5]),
        (2, [1, 2, hole, hole, hole]),
        (4, [1, hole, 4, hole, hole]),
        (8, [1, hole, 4, 8, hole]),
        (16, [1, hole, 4, 8, 16]),
    ];
    assert!(MODULES[1..].iter().map(|row| row.1).eq(EXPANSION_MIB));
    for (module_mib, expected) in cases {
        let mut launch = Launch::new(Model::Atmark, rom.clone(), CivilTime::Y2000);
        launch.module_mib = module_mib;
        let mut session = start(launch);
        run(&mut session, RETAIN);
        let machine = session.system().machine();
        assert_eq!(machine.cpu().reg.gpr[3..8], expected, "{module_mib} MiB");
        assert_eq!(machine.board().memory().ram().len(), (5 + module_mib) << 20);
        assert_eq!(machine.board().memory().frame_buffer().len(), 1 << 20);
    }
}

#[test]
fn pippin_expansion_survives_resets_and_rejects_mismatched_states() {
    let expanded = |module_mib| {
        let mut words = Vec::new();
        store(&mut words, 0x0300_0000, 0x1234_abcd);
        let mut launch = Launch::new(Model::Atmark, raster(words), CivilTime::Y2000);
        launch.module_mib = module_mib;
        start(launch)
    };
    let second_bank = |session: &PippinSession| {
        let bytes = session.system().machine().board().memory().ram().bytes();
        let offset = 6 << 20;
        u32::from_be_bytes(bytes[offset..offset + 4].try_into().unwrap())
    };
    let mut session = expanded(2);
    let initial = second_bank(&session);
    run(&mut session, RETAIN);
    let saved = session.save_bytes(StateContext::File).unwrap();
    let expected = session.state_hash().unwrap();
    assert_eq!(second_bank(&session), 0x1234_abcd);
    assert_eq!(
        session.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: EXPANSION_KEY.into(),
                value: "8mib".into(),
            },
        }),
        Err(EventError::Unsupported)
    );
    assert_eq!(session.state_hash().unwrap(), expected);
    session.reset(ResetKind::Soft).unwrap();
    assert_eq!(second_bank(&session), 0x1234_abcd);
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(second_bank(&session), initial);
    assert_eq!(session.options().value(EXPANSION_KEY), Some("2mib"));
    session.load_bytes(StateContext::File, &saved).unwrap();
    assert_eq!(session.state_hash().unwrap(), expected);
    assert_eq!(second_bank(&session), 0x1234_abcd);

    for module in [0, 4] {
        let mut other = expanded(module);
        let before = other.state_hash().unwrap();
        assert_eq!(
            other.load_bytes(StateContext::File, &saved),
            Err(StateError::Incompatible)
        );
        assert_eq!(other.state_hash().unwrap(), before);
    }
}

#[test]
fn pippin_boot_follows_the_first_raster_and_keeps_audio_contiguous() {
    let mut session = start(launch());
    assert_eq!(session.cut(), Time::pippin(0));
    assert_eq!(session.av_info().width, 640);
    assert_eq!(
        session.execution(),
        Some(top_host_api::ExecutionReport::EXACT)
    );
    let first = run(&mut session, RETAIN);
    assert_eq!(first.first, 0);
    assert!(first.count > 0);
    let frame = session.retained_picture().unwrap();
    assert_eq!((frame.width, frame.height, frame.pitch), (8, 3, 32));
    assert_eq!(frame.field.unwrap().index, 0);
    assert_eq!(&frame.pixels[..4], &0xff_0000_u32.to_ne_bytes());
    assert_eq!(&frame.pixels[28..32], &0xff_u32.to_ne_bytes());
    assert!(session.digests().is_some());
    let target = session.system().pippin_field_candidate().unwrap();
    let second = run(&mut session, RETAIN);
    assert_eq!(session.cut(), target);
    assert_eq!(second.first, first.count as u64);
    assert_eq!(session.system().pippin_fields_completed(), 2);

    // The two automatic frame stops must agree with one uninterrupted
    // kernel pass to the same cut, including the CPU's in-flight work.
    let mut straight = start(launch());
    assert_eq!(
        straight
            .system
            .run_until(&mut top_core::Play, target, &mut straight.recovery),
        top_core::RunOutcome::Reached(target)
    );
    assert_eq!(
        straight.state_hash().unwrap(),
        session.state_hash().unwrap()
    );
}

#[test]
fn pippin_skipping_video_retains_the_picture_without_delivering_it_again() {
    let mut session = start(launch());
    run(&mut session, RETAIN);
    let pixels = session.retained_picture().unwrap().pixels.to_vec();
    for ctl in [
        RunControl {
            video: false,
            ..RETAIN
        },
        RunControl {
            phase: ExecutionPhase::Speculative,
            ..RETAIN
        },
    ] {
        run(&mut session, ctl);
        let frame = session.retained_picture().unwrap();
        assert_eq!(frame.field.unwrap().index, 0);
        assert_eq!(frame.pixels, pixels);
        assert!(session.digests().is_some());
    }
    let mut sound = Sound::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut sound,
        effects: &mut Effects,
    };
    assert_eq!(session.run_frame(RETAIN, &mut out), RunOutcome::FrameDone);
    let VideoOut::Software(frame) = out.video else {
        panic!("a new picture was due")
    };
    assert_eq!(frame.field.unwrap().index, 3);
    session.reset(ResetKind::Soft).unwrap();
    assert!(session.retained_picture().is_none());
}

#[test]
fn pippin_unmodelled_access_stops_at_the_fault_and_publishes_no_frame() {
    // lis r1, 0xf200; addi r2, 0, 7; lwz r3, 4(r1) (expansion bus).
    let rom = program(vec![0x3c20_f200, 0x3840_0007, 0x8061_0004]);
    let mut session = start(Launch::new(Model::Atmark, rom, CivilTime::MIN));
    for _ in 0..2 {
        let mut sound = Sound::default();
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut sound,
            effects: &mut Effects,
        };
        let RunOutcome::Stopped(reason) = session.run_frame(RETAIN, &mut out) else {
            panic!("the expansion bus is unmodelled")
        };
        assert!(matches!(out.video, VideoOut::None));
        assert_eq!(sound.count, 0);
        assert_eq!(reason.cut, Time::pippin(3 * PippinTimebase::CORE_CLOCK));
        assert_eq!(reason.cut, session.cut());
        assert!(matches!(
            reason.device_errors[0].diagnostics.as_slice(),
            [top_host_api::Diagnostic::Evidence(_)]
        ));
        assert!(session.digests().is_none());
    }
    session.reset(ResetKind::Soft).unwrap();
    assert!(session.system().pippin_refused().is_none());
}

#[test]
fn pippin_boot_rejects_bad_rom_and_bounds_a_run_without_video() {
    let mut bad = launch();
    bad.rom = vec![0; 42].into();
    assert!(matches!(
        PippinSession::boot(bad, NonZeroU64::MIN, SaveSet::new()),
        Err(PowerOnError::Build(BuildError::RomSize))
    ));
    let mut session = start(Launch::new(Model::Atmark, program(vec![]), CivilTime::MIN));
    assert!(session.media().is_none());
    assert_eq!(session.set_ejected(true), Err(ControlError::Unsupported));
    assert_eq!(run(&mut session, RETAIN).count, 800);
    assert_eq!(session.cut(), Time::pippin(INTERVAL));
    assert!(session.retained_picture().is_none());
    assert!(session.digests().is_none());
}

#[test]
fn pippin_tray_mount_eject_swap_empty_and_reset_share_machine_state() {
    let mut session = start(launch());
    let tray = session.media().unwrap();
    assert_eq!(
        (tray.image_count(), tray.image_index(), tray.ejected()),
        (2, 0, false)
    );
    assert_eq!(tray.set_image_index(1), Err(ControlError::Refused));
    assert_eq!(tray.set_image_index(u32::MAX), Err(ControlError::Invalid));
    tray.set_ejected(true).unwrap();
    tray.set_image_index(2).unwrap();
    assert_eq!(session.system().pippin_tray().disc(), None);
    session.set_ejected(false).unwrap();
    assert_eq!(session.image_index(), 2);
    let event = |kind| HostEvent { at: None, kind };
    session
        .push_event(event(HostEventKind::DiscEjected(true)))
        .unwrap();
    session
        .push_event(event(HostEventKind::DiscIndex(1)))
        .unwrap();
    assert_eq!(session.system().pippin_tray().disc(), Some(1));
    session.set_ejected(false).unwrap();
    run(&mut session, RETAIN);
    let cut = session.cut();
    assert_eq!(
        session.push_event(HostEvent {
            at: Some(Time::pippin(0)),
            kind: HostEventKind::DiscEjected(true),
        }),
        Err(EventError::Past)
    );
    session.reset(ResetKind::Soft).unwrap();
    assert_eq!(session.cut(), cut);
    assert!(!session.ejected());
    assert_eq!(session.image_index(), 1);
    // Powering up with disc two already seated must leave the drive's
    // reset sense intact, without a synthetic media-change notification.
    let clock = session.clock.reading();
    assert_eq!(clock.0, cut);
    let mut seated = launch();
    seated.tray = Some(session.system().pippin_tray());
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.clock.reading(), clock);
    assert_eq!(
        session.state_hash().unwrap(),
        start(seated).state_hash().unwrap()
    );
    let mut invalid = launch();
    invalid.tray = Some(session.system().pippin_tray());
    invalid.discs = DiscSet::default();
    assert!(matches!(
        PippinSession::boot(invalid, NonZeroU64::MIN, SaveSet::new()),
        Err(PowerOnError::Build(BuildError::InvalidTray))
    ));
    session.set_ejected(true).unwrap();
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.cut(), Time::pippin(0));
    assert_eq!(session.clock.reading(), clock);
    assert!(session.ejected());
    assert_eq!(session.image_index(), 1);
    assert!(session.retained_picture().is_none());
}

#[test]
fn pippin_state_round_trip_restores_inputs_and_disc_and_repeats_output() {
    let mut session = start(launch());
    CONTROLS.validate().unwrap();
    session.set_device(1, APPLEJACK).unwrap();
    let path = DevicePath::port(1);
    let sample = DeviceInput {
        actions: 0x1_0fff,
        axes: [8, -11, 0, 0, 0, 0, 0, 0],
    };
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Device {
                path,
                input: sample,
            },
        })
        .unwrap();
    session.set_ejected(true).unwrap();
    session.set_image_index(1).unwrap();
    run(&mut session, RETAIN);
    assert_eq!(session.set_device(1, EMPTY), Err(ControlError::Refused));
    let bytes = session.save_bytes(StateContext::File).unwrap();
    run(&mut session, RETAIN);
    let expected = (session.state_hash().unwrap(), session.digests().unwrap());
    session.set_image_index(0).unwrap();
    session.set_ejected(false).unwrap();
    session.reset(ResetKind::PowerOn).unwrap();
    session.load_bytes(StateContext::File, &bytes).unwrap();
    assert!(session.ejected());
    assert_eq!(session.image_index(), 1);
    assert_eq!(session.device_state(path).unwrap().actions, sample.actions);
    assert!(session.retained_picture().is_none());
    run(&mut session, RETAIN);
    assert_eq!(
        (session.state_hash().unwrap(), session.digests().unwrap()),
        expected
    );
    let mut other = launch();
    other.discs = DiscSet::new([disc(161), disc(160)].into()).unwrap();
    let mut foreign = start(other);
    let hash = foreign.state_hash().unwrap();
    assert!(foreign.load_bytes(StateContext::File, &bytes).is_err());
    assert_eq!(foreign.state_hash().unwrap(), hash);
    assert!(
        session
            .load_bytes(StateContext::File, &bytes[..bytes.len() / 2])
            .is_err()
    );
    assert_eq!(session.state_hash().unwrap(), expected.0);
}

#[test]
fn pippin_foreign_clock_compares_battery_seconds_across_wrap_and_power_cycle() {
    // li r1, 1; divwu r2, r1, r1; b -4. Let the Cuda tick for one
    // second without writing the clock or enabling the raster.
    let rom = program(vec![0x3820_0001, 0x7c41_0b96, 0x4bff_fffc]);
    let kept = Kept {
        parameters: [0; 256],
        seconds: u32::MAX,
    };
    let mut launch = Launch::new(Model::Atmark, rom, CivilTime::MIN);
    launch.kept = Some(&kept);
    launch.away = Some(0);
    let mut session = start(launch);
    session.follow_clock(10);
    let initial = session.save_bytes(StateContext::File).unwrap();
    for _ in 0..60 {
        run(&mut session, RETAIN);
    }
    assert_eq!(session.cut(), Time::pippin(HZ.get()));
    assert_eq!(session.clock_for_save(20), Some((0, 11)));
    assert!(session.saves().offer(PARAMETER_RAM).is_none());
    let ticked = session.save_bytes(StateContext::File).unwrap();

    // Equal batteries at different cuts stay attached.
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.cut(), Time::pippin(0));
    assert_eq!(session.clock_for_save(25), Some((0, 11)));
    session.load_bytes(StateContext::File, &ticked).unwrap();
    assert_eq!(session.saves().detached(PARAMETER_RAM), None);
    assert_eq!(session.clock_for_save(30), Some((0, 30)));

    // Both files have the same date at tick zero, but loading the earlier
    // file now would replace the confirmed clock with a different value.
    session.load_bytes(StateContext::File, &initial).unwrap();
    assert_eq!(session.system().pippin_kept(), kept);
    assert_eq!(
        session.saves().detached(PARAMETER_RAM),
        Some(DetachReason::Loaded)
    );
    assert_eq!(session.clock_for_save(35), Some((0, 30)));
    assert!(session.saves().keep(PARAMETER_RAM, &kept.parameters));
    assert_eq!(session.clock_for_save(40), Some((u32::MAX, 35)));
}

#[test]
fn pippin_flash_writes_wait_for_retention_and_parameter_ram_detaches_alone() {
    let mut words = vec![];
    for (address, byte) in [(0x5555, 0xaa_u8), (0x2aaa, 0x55), (0x5555, 0xa0), (3, 0x0f)] {
        store(
            &mut words,
            0x4000_0000 + 4 * address,
            u32::from(byte.reverse_bits()) << 24,
        );
    }
    let rom = raster(words);
    let mut session = start(Launch {
        rom: rom.clone(),
        ..launch()
    });
    let initial = session.save_bytes(StateContext::SameInstance).unwrap();
    let predict = RunControl {
        phase: ExecutionPhase::Speculative,
        ..RETAIN
    };
    assert_eq!(run(&mut session, predict).count, 0);
    let predicted = session.state_hash().unwrap();
    assert_eq!(session.system().pippin_flash().bytes()[3], 0x0f);
    assert!(session.saves().offer(FLASH).is_none());
    session
        .load_bytes(StateContext::SameInstance, &initial)
        .unwrap();
    run(&mut session, RETAIN);
    assert_eq!(session.state_hash().unwrap(), predicted);
    assert_eq!(session.saves().offer(FLASH).unwrap().image[3], 0x0f);
    assert!(session.saves().offer(PARAMETER_RAM).is_none());
    let kept = Kept {
        parameters: [0x43; 256],
        seconds: 123,
    };
    let other = start(Launch {
        rom,
        kept: Some(&kept),
        flash: Some(session.system().pippin_flash().bytes()),
        ..launch()
    });
    let bytes = other.save_bytes(StateContext::File).unwrap();
    let mut fresh = start(launch());
    assert!(fresh.load_bytes(StateContext::File, &bytes).is_err());
    session.load_bytes(StateContext::File, &bytes).unwrap();
    assert_eq!(session.saves().detached(FLASH), None);
    assert_eq!(
        session.saves().detached(PARAMETER_RAM),
        Some(DetachReason::Loaded)
    );
}

#[test]
fn pippin_keyboard_and_mouse_restore_held_and_pending_input() {
    use top_host_api::KeySet;

    KEYBOARD.validate().unwrap();
    MOUSE.validate().unwrap();
    let mut session = start(launch());
    let keyboard = DevicePath::port(0);
    let mouse = DevicePath::port(1);
    session.set_device(0, ADB_KEYBOARD).unwrap();
    session.set_device(1, ADB_MOUSE).unwrap();
    let keys = |path, down| HostEvent {
        at: None,
        kind: HostEventKind::Keys { path, down },
    };
    let chord = KeySet::EMPTY.with(0x37).with(0x00).with(0x7A);
    assert_eq!(
        session.push_event(keys(mouse, chord)),
        Err(EventError::Unsupported)
    );
    assert_eq!(
        session.push_event(keys(keyboard, chord.with(128))),
        Err(EventError::Refused)
    );
    assert_eq!(session.key_state(keyboard), Some(KeySet::EMPTY));
    session.push_event(keys(keyboard, chord)).unwrap();
    let input = DeviceInput {
        actions: 1,
        axes: [128, -97, 0, 0, 0, 0, 0, 0],
    };
    let click = |path| HostEvent {
        at: None,
        kind: HostEventKind::Device { path, input },
    };
    assert_eq!(
        session.push_event(click(keyboard)),
        Err(EventError::Unsupported)
    );
    session.push_event(click(mouse)).unwrap();
    let expected = session.state_hash().unwrap();
    session.push_event(keys(keyboard, chord)).unwrap();
    assert_eq!(session.state_hash().unwrap(), expected);
    let bytes = session.save_bytes(StateContext::File).unwrap();
    session.set_device(0, EMPTY).unwrap();
    session.set_device(1, APPLEJACK).unwrap();
    session.load_bytes(StateContext::File, &bytes).unwrap();
    assert_eq!(session.device(0), Some(ADB_KEYBOARD));
    assert_eq!(session.device(1), Some(ADB_MOUSE));
    assert_eq!(session.key_state(keyboard), Some(chord));
    let state = session.device_state(mouse).unwrap();
    assert_eq!(state.actions, 1);
    assert_eq!(state.axes, [0; 8]);
    assert_eq!(session.state_hash().unwrap(), expected);
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.key_state(keyboard), Some(KeySet::EMPTY));
    assert_eq!(session.device_state(mouse), Some(DeviceInput::default()));
}

#[test]
fn pippin_keyboard_full_keeps_the_previous_sample() {
    use top_host_api::KeySet;

    let mut session = start(launch());
    session.set_device(1, ADB_KEYBOARD).unwrap();
    let path = DevicePath::port(1);
    let keys = |down| HostEvent {
        at: None,
        kind: HostEventKind::Keys { path, down },
    };
    let all = KEYBOARD
        .keys
        .iter()
        .fold(KeySet::EMPTY, |held, key| held.with(key.code));
    session.push_event(keys(all)).unwrap();
    let hash = session.state_hash().unwrap();
    assert_eq!(
        session.push_event(keys(KeySet::EMPTY)),
        Err(EventError::Full)
    );
    assert_eq!(session.state_hash().unwrap(), hash);
    assert_eq!(session.key_state(path), Some(all));
}

#[test]
fn pippin_models_report_their_options_and_survive_resets() {
    let mut words = Vec::new();
    store(&mut words, 0x020f_fffc, 1);
    store(&mut words, 0x030f_fffc, 2);
    words.extend([
        0x809e_0000, // lwz r4,0(r30)
        0x3fc0_0210, // lis r30,0x0210
        0x807e_fffc, // lwz r3,-4(r30)
    ]);
    let rom = raster(words);
    let hole = u32::MAX;

    for (model, expected_ram_mib, expected_exp, expected_probes) in [
        (Model::Atmark, 5, "none", [hole, hole]),
        (Model::AtWorld, 5, "none", [hole, hole]),
        (Model::Kmp2000, 7, "2mib", [1, 2]),
    ] {
        let mut session = start(Launch::new(model, rom.clone(), CivilTime::Y2000));
        assert_eq!(session.model(), model);
        assert_eq!(session.options().value(MODEL_KEY), Some(model.id()));
        assert_eq!(session.options().value(EXPANSION_KEY), Some(expected_exp));
        run(&mut session, RETAIN);
        let machine = session.system().machine();
        assert_eq!(machine.model(), model);
        assert_eq!(machine.board().memory().ram().len(), expected_ram_mib << 20);
        assert_eq!(machine.cpu().reg.gpr[3..5], expected_probes);

        let before = session.state_hash().unwrap();
        assert_eq!(
            session.push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: MODEL_KEY.into(),
                    value: Model::AtWorld.id().into(),
                },
            }),
            Err(EventError::Unsupported)
        );
        assert_eq!(session.state_hash().unwrap(), before);

        let saved = session.save_bytes(StateContext::File).unwrap();
        session.reset(ResetKind::Soft).unwrap();
        assert_eq!(session.model(), model);
        assert_eq!(session.options().value(MODEL_KEY), Some(model.id()));
        session.reset(ResetKind::PowerOn).unwrap();
        assert_eq!(session.model(), model);
        assert_eq!(session.options().value(EXPANSION_KEY), Some(expected_exp));
        assert_eq!(
            session.system().machine().board().memory().ram().len(),
            expected_ram_mib << 20
        );
        session.load_bytes(StateContext::File, &saved).unwrap();
        assert_eq!(session.state_hash().unwrap(), before);
    }
}

#[test]
fn pippin_models_reject_cross_model_states_even_with_equal_ram() {
    let rom = raster(vec![]);
    let mut sessions = Model::ALL.map(|model| {
        let mut launch = Launch::new(model, rom.clone(), CivilTime::Y2000);
        launch.module_mib = 0;
        let mut session = start(launch);
        run(&mut session, RETAIN);
        let hash = session.state_hash().unwrap();
        let bytes = session.save_bytes(StateContext::File).unwrap();
        (session, hash, bytes)
    });
    for i in 0..sessions.len() {
        for j in 0..sessions.len() {
            if i == j {
                continue;
            }
            assert_ne!(sessions[i].1, sessions[j].1);
            let foreign_bytes = sessions[j].2.clone();
            let before = sessions[i].1;
            assert_eq!(
                sessions[i].0.load_bytes(StateContext::File, &foreign_bytes),
                Err(StateError::Incompatible)
            );
            assert_eq!(sessions[i].0.state_hash().unwrap(), before);
        }
    }
    let mut kmp_stock = start(Launch::new(Model::Kmp2000, rom, CivilTime::Y2000));
    run(&mut kmp_stock, RETAIN);
    let kmp_bytes = kmp_stock.save_bytes(StateContext::File).unwrap();
    let atmark_before = sessions[0].1;
    assert_eq!(
        sessions[0].0.load_bytes(StateContext::File, &kmp_bytes),
        Err(StateError::Incompatible)
    );
    assert_eq!(sessions[0].0.state_hash().unwrap(), atmark_before);
}
