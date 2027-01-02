// SPDX-License-Identifier: MPL-2.0
use super::*;
use top_core::arcade::{
    CabinetSwitches, REGISTRY, assemble_regions, drivers::psikyo_sh2::DIAGNOSTIC as PSIKYO,
    test_board::GAME,
};
use top_host_api::{AddressSpace, AudioSink, Effect, EffectSink, SourceId};
pub(super) fn boot(dips: &[u8]) -> Result<ArcadeSession, top_state::StateError> {
    let regions = assemble_regions(&REGISTRY.resolve(GAME.set).unwrap(), &[][..]).unwrap();
    ArcadeSession::boot(&GAME, &regions, dips, None, NonZeroU64::MIN)
}
#[derive(Default)]
pub(super) struct Pcm {
    pub(super) first: Vec<u64>,
    pub(super) frames: Vec<[i16; 2]>,
}

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, PCM_RATE);
        self.first.push(batch.first);
        self.frames.extend_from_slice(batch.frames);
    }
}

pub(super) struct NoEffects;

impl EffectSink for NoEffects {
    fn stage(&mut self, _: Effect) {}
}

pub(super) const RETAINED: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

fn frame(session: &mut ArcadeSession, pcm: &mut Pcm) -> RunOutcome {
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: pcm,
        effects: &mut NoEffects,
    };
    let outcome = session.run_frame(RETAINED, &mut out);
    let shown = matches!(out.video, VideoOut::Software(_));
    assert_eq!(shown, outcome == RunOutcome::FrameDone);
    outcome
}

fn run(session: &mut ArcadeSession, frames: usize) -> Pcm {
    let mut pcm = Pcm::default();
    for _ in 0..frames {
        assert_eq!(frame(session, &mut pcm), RunOutcome::FrameDone);
    }
    pcm
}

fn push(session: &mut ArcadeSession, kind: HostEventKind) -> Result<(), EventError> {
    session.push_event(HostEvent { at: None, kind })
}

fn device(path: DevicePath, actions: u32) -> HostEventKind {
    HostEventKind::Device {
        path,
        input: DeviceInput {
            actions,
            ..DeviceInput::default()
        },
    }
}
#[test]
fn arcade_multi_bank_validation_and_dip_options() {
    for invalid in [&[][..], &[0, 0], &[4]] {
        assert!(boot(invalid).is_err());
    }
    let session = boot(&[3]).unwrap();
    assert_eq!(session.value(TEST_MODE), Some("on"));
    assert_eq!(session.value(COINAGE), Some("two"));
}
#[test]
fn arcade_jamma_and_probe_follow_nvram_across_reset() {
    let mut session = boot(&[0]).unwrap();
    push(&mut session, device(DevicePath::CONSOLE, 1 | 512)).unwrap();
    push(&mut session, device(DevicePath::port(1), 8)).unwrap();
    assert_eq!(
        session.system.machine().inputs().players[1].bits,
        PlayerInput::RIGHT | PlayerInput::START
    );
    assert_eq!(run(&mut session, 2).frames.len(), 1600);
    session.reset(ResetKind::Soft).unwrap();
    let probe = session.probe().unwrap();
    let mut count = [0];
    probe.peek(AddressSpace(0), 0, &mut count).unwrap();
    assert_eq!(count, [1]);
    assert!(probe.peek(AddressSpace(0), 256, &mut count).is_err());
    assert_eq!(probe.registers(SourceId(0)).unwrap()[0].value, 1600);
}
#[test]
fn arcade_state_and_rewind_restore_picture_time_and_battery() {
    let mut session = boot(&[0]).unwrap();
    assert!(session.configure_rewind(1 << 22, 10));
    run(&mut session, 1);
    session.capture_rewind().unwrap();
    let picture = session.retained_picture().pixels.to_vec();
    let bytes = session.save_named_slot("one").unwrap();
    push(&mut session, device(DevicePath::CONSOLE, 1)).unwrap();
    let sound = run(&mut session, 1);
    session.capture_rewind().unwrap();
    assert_ne!(session.retained_picture().pixels, picture);
    session.rewind(1).unwrap();
    assert_eq!(session.retained_picture().pixels, picture);
    assert_eq!(session.system.machine().nvram()[0], 0);
    run(&mut session, 2);
    session
        .load_state(StateContext::File, StateSource::Bytes(&bytes))
        .unwrap();
    let replay = run(&mut session, 1);
    assert_eq!(replay.first, vec![800]);
    assert_eq!(sound.frames, replay.frames);
}

#[test]
fn frogger_portrait_raw_dips_and_pcm_follow_rewind() {
    let game = REGISTRY.game("frogger_diag").unwrap();
    let [main, sound] = frogger::diagnostic_programs();
    let regions = assemble_regions(
        &REGISTRY.resolve(game.set).unwrap(),
        &[("m", main.as_slice()), ("s", sound.as_slice())][..],
    )
    .unwrap();
    let mut session = ArcadeSession::boot(game, &regions, &[0x85], None, NonZeroU64::MIN).unwrap();
    assert_eq!(session.ticks_per_second().get(), 6_144_000);
    let av = session.av_info();
    assert_eq!((av.max_width, av.max_height), (224, 256));
    assert_eq!(
        (av.width, av.height, av.aspect, av.fps),
        (224, 256, ratio(7, 8), ratio(2000, 33))
    );
    assert_eq!(session.value(TEST_MODE), None);
    assert_eq!(session.value("arcade_frogger_dip_1"), Some("0"));
    assert_eq!(session.value("arcade_frogger_dip_7"), Some("1"));
    assert_eq!(session.integrity().options.len(), 8);
    assert!(session.configure_rewind(1 << 22, 10));
    push(&mut session, device(DevicePath::CONSOLE, 1 | 256)).unwrap();
    push(
        &mut session,
        device(DevicePath::port(0), PlayerInput::UP.into()),
    )
    .unwrap();
    let first = run(&mut session, 1);
    assert_eq!(first.first, [0]);
    assert_eq!(first.frames.len(), 792);
    assert!(first.frames.iter().any(|s| s[0] != 0));
    assert!(first.frames.iter().all(|s| s[0] == s[1]));
    assert_eq!(session.cut().edge, 101_376);
    let picture = session.retained_picture();
    assert_eq!(picture.pitch, 896);
    for (i, pixel) in picture.pixels.chunks_exact(4).enumerate() {
        let expected: u32 = if i < 224 * 128 {
            0xff00_0047
        } else {
            0xff00_0000
        };
        assert_eq!(pixel, expected.to_ne_bytes());
    }
    let portrait = picture.pixels.to_vec();
    session.capture_rewind().unwrap();
    let slot = session.save_named_slot("one").unwrap();
    let expected = run(&mut session, 1);
    assert_eq!(expected.first, [792]);
    session.capture_rewind().unwrap();
    session.video.pixels.fill(0);
    session.rewind(1).unwrap();
    assert_eq!(session.retained_picture().pixels, portrait);
    assert_eq!(run(&mut session, 1).frames, expected.frames);
    session.video.pixels.fill(0);
    session
        .load_state(StateContext::File, StateSource::Bytes(&slot))
        .unwrap();
    assert_eq!(session.retained_picture().pixels, portrait);
    let replay = run(&mut session, 1);
    assert_eq!(replay.first, expected.first);
    assert_eq!(replay.frames, expected.frames);
}

#[test]
fn irem_m52_switches_and_pcm_indices_follow_a_restore() {
    let [main, sound, vector, colour] = irem_m52::diagnostic_programs();
    let regions = assemble_regions(
        &REGISTRY.resolve(irem_m52::DIAGNOSTIC.set).unwrap(),
        &[
            ("main", main.as_slice()),
            ("sound", sound.as_slice()),
            ("vector", vector.as_slice()),
            ("colour", colour.as_slice()),
        ][..],
    )
    .unwrap();
    let mut session = ArcadeSession::boot(
        &irem_m52::DIAGNOSTIC,
        &regions,
        &[0xee, 0xfd],
        None,
        NonZeroU64::MIN,
    )
    .unwrap();
    assert_eq!(session.ticks_per_second().get(), 6_144_000);
    let av = session.av_info();
    assert_eq!(
        (av.width, av.height, av.aspect, av.fps),
        (240, 252, ratio(4, 3), ratio(8000, 141))
    );
    assert_eq!(session.value(TEST_MODE), None);
    assert_eq!(session.integrity().options.len(), 11);
    for (key, value) in [
        ("arcade_mpatrol_lives", "3"),
        ("arcade_irem_coinage", "2c1"),
        ("arcade_irem_flip", "off"),
        ("arcade_irem_cabinet", "upright"),
    ] {
        assert_eq!(session.value(key), Some(value));
    }
    // A sample waits for the end of a cycle of the sound CPU, so the one that
    // is due at the cut comes in the next batch.
    let first = run(&mut session, 1);
    assert_eq!(session.cut().edge, irem_m52::FRAME_TICKS);
    assert_eq!((first.first, first.frames.len()), (vec![0], 845));
    let slot = session.save_named_slot("one").unwrap();
    let expected = run(&mut session, 1);
    assert_eq!(
        (&expected.first[..], expected.frames.len()),
        (&[845][..], 846)
    );
    assert!(expected.frames.iter().any(|s| s[0] != 0));
    session
        .load_state(StateContext::File, StateSource::Bytes(&slot))
        .unwrap();
    let replay = run(&mut session, 1);
    assert_eq!(replay.first, expected.first);
    assert_eq!(replay.frames, expected.frames);
}

/// The Atari System 2 diagnostic in a Paperboy cabinet.
pub(super) fn paperboy() -> ArcadeSession {
    let programs = atarisy2::diagnostic_programs();
    let [a, b, c, d] = programs.each_ref().map(Vec::as_slice);
    let regions = assemble_regions(
        &REGISTRY.resolve(atarisy2::DIAGNOSTIC.set).unwrap(),
        &[("boot", a), ("main", b), ("sound", c), ("vectors", d)][..],
    )
    .unwrap();
    ArcadeSession::boot(
        &atarisy2::DIAGNOSTIC,
        &regions,
        &[0x61, 0xc0],
        None,
        NonZeroU64::MIN,
    )
    .unwrap()
}

#[test]
fn paperboy_handlebar_switches_and_pcm_indices_follow_a_restore() {
    devices::YOKE.validate().unwrap();
    let mut session = paperboy();
    let av = session.av_info();
    assert_eq!((av.width, av.height, av.aspect), (512, 384, ratio(4, 3)));
    assert_eq!(session.integrity().options.len(), 9);
    for (key, value) in [
        ("arcade_atarisy2_coinage", "2c1"),
        ("arcade_atarisy2_bonus_coins", "2_4"),
        ("arcade_paperboy_lives", "4"),
    ] {
        assert_eq!(session.value(key), Some(value));
    }
    let path = DevicePath::port(0);
    assert_eq!(session.device(0), Some(YOKE));
    assert_eq!(session.device(1), None);
    assert_eq!(session.device_state(path).unwrap().axes[..2], [0x80, 0x80]);
    let mut input = DeviceInput {
        actions: 1 << 5,
        ..DeviceInput::default()
    };
    input.axes[..2].copy_from_slice(&[0x10, 0xf0]);
    push(&mut session, HostEventKind::Device { path, input }).unwrap();
    let mut bad = input;
    bad.axes[1] = 0xf1;
    assert!(push(&mut session, HostEventKind::Device { path, input: bad }).is_err());
    push(&mut session, device(DevicePath::CONSOLE, 2)).unwrap();
    assert_eq!(session.device_state(path).unwrap(), input);
    // 798.7 samples in a field.
    let first = run(&mut session, 1);
    assert_eq!((first.first, first.frames.len()), (vec![0], 798));
    let slot = session.save_named_slot("one").unwrap();
    let expected = run(&mut session, 1);
    assert_eq!(expected.first, [798]);
    assert_eq!(expected.frames.len(), 799);
    assert!(expected.frames.iter().any(|s| s[0] != 0));
    let picture = session.retained_picture().pixels.to_vec();
    push(&mut session, device(path, 0)).unwrap_err();
    push(
        &mut session,
        HostEventKind::Pad {
            port: 0,
            buttons: 0,
        },
    )
    .unwrap();
    assert_eq!(session.device_state(path).unwrap().axes, input.axes);
    session
        .load_state(StateContext::File, StateSource::Bytes(&slot))
        .unwrap();
    assert_eq!(session.device_state(path).unwrap(), input);
    let replay = run(&mut session, 1);
    assert_eq!(replay.first, expected.first);
    assert_eq!(replay.frames, expected.frames);
    assert_eq!(session.retained_picture().pixels, picture);
}

#[test]
fn sprint_drivers_have_a_wheel_and_a_pedal_each() {
    let programs = atarisy2::diagnostic_programs();
    let [a, b, c, d] = programs.each_ref().map(Vec::as_slice);
    let regions = assemble_regions(
        &REGISTRY.resolve(atarisy2::DIAGNOSTIC.set).unwrap(),
        &[("boot", a), ("main", b), ("sound", c), ("vectors", d)][..],
    )
    .unwrap();
    for (game, drivers, options) in [(&atarisy2::SSPRINT, 3, 6), (&atarisy2::CSPRINT, 2, 7)] {
        let mut session =
            ArcadeSession::boot(game, &regions, &[0x04, 0x10], None, NonZeroU64::MIN).unwrap();
        assert_eq!(session.integrity().options.len(), options);
        assert_eq!(session.value("arcade_atarisy2_coin_multiplier"), Some("x2"));
        assert_eq!(session.value("arcade_sprint_wrenches"), Some("2"));
        assert_eq!(session.device(drivers), None);
        for port in 0..drivers {
            let path = DevicePath::port(port);
            assert_eq!(session.device(port), Some(FREE_WHEEL));
            assert!(session.devices(port).iter().any(|d| d.id == FREE_WHEEL));
            session.controls(path).unwrap().validate().unwrap();
            assert_eq!(session.device_state(path).unwrap().axes[..2], [0x80, 0]);
            let mut input = DeviceInput::default();
            input.axes[..2].copy_from_slice(&[0xff, 0x3f]);
            push(&mut session, HostEventKind::Device { path, input }).unwrap();
            assert_eq!(session.device_state(path).unwrap(), input);
            input.axes[1] = 0x40;
            assert!(push(&mut session, HostEventKind::Device { path, input }).is_err());
        }
        run(&mut session, 1);
        let ArcadeMachine::AtariSystem2(cabinet) = session.system.machine() else {
            panic!("wrong board");
        };
        for count in &cabinet.counts()[..drivers as usize] {
            assert_eq!(*count, 4);
        }
    }
}

#[test]
fn skate_stick_and_police_car_are_devices_of_the_first_port() {
    let programs = atarisy2::diagnostic_programs();
    let [a, b, c, d] = programs.each_ref().map(Vec::as_slice);
    let regions = assemble_regions(
        &REGISTRY.resolve(atarisy2::DIAGNOSTIC.set).unwrap(),
        &[("boot", a), ("main", b), ("sound", c), ("vectors", d)][..],
    )
    .unwrap();
    for (game, id, axes, rest, counts, size, aspect) in [
        (
            &atarisy2::SEVEN20,
            STICK,
            [0xff, 0x80],
            [0x80, 0x80],
            [2, 12],
            (512, 384),
            ratio(4, 3),
        ),
        (
            &atarisy2::APB,
            POLICE_CAR,
            [0xff, 0x3f],
            [0x80, 0],
            [4, 0xff],
            (384, 512),
            ratio(3, 4),
        ),
    ] {
        let mut session =
            ArcadeSession::boot(game, &regions, &[0, 0], None, NonZeroU64::MIN).unwrap();
        let av = session.av_info();
        assert_eq!(((av.width, av.height), av.aspect), (size, aspect));
        assert_eq!(session.integrity().options.len(), 8);
        assert_eq!((session.device(0), session.device(1)), (Some(id), None));
        assert!(session.devices(0).iter().any(|device| device.id == id));
        let path = DevicePath::port(0);
        session.controls(path).unwrap().validate().unwrap();
        assert_eq!(session.device_state(path).unwrap().axes[..2], rest);
        let mut input = DeviceInput {
            actions: 1 << 5,
            ..DeviceInput::default()
        };
        input.axes[..2].copy_from_slice(&axes);
        push(&mut session, HostEventKind::Device { path, input }).unwrap();
        assert_eq!(session.device_state(path).unwrap(), input);
        run(&mut session, 1);
        let ArcadeMachine::AtariSystem2(cabinet) = session.system.machine() else {
            panic!("wrong board");
        };
        assert_eq!(cabinet.counts()[..2], counts);
    }
}

#[test]
fn a_monitor_on_its_side_is_taller_than_wide() {
    use top_core::arcade::ScreenOrientation::{Rot0, Rot90, Rot270};

    for (name, turn, shape) in [
        ("19xx", Rot90, ratio(3, 4)),
        ("dimahoo", Rot90, ratio(3, 4)),
        ("anmlbskt", Rot90, ratio(3, 4)),
        ("blokpong", Rot90, ratio(3, 4)),
        ("waidrive", Rot90, ratio(3, 4)),
        ("ikaruga", Rot90, ratio(3, 4)),
        ("apb", Rot90, ratio(3, 4)),
        ("frogger", Rot270, ratio(7, 8)),
    ] {
        let driver = REGISTRY.game(name).unwrap().driver;
        let visible = driver.screen.visible;
        assert_eq!(driver.screen.orientation, turn, "{name}");
        let seen = picture_aspect(driver.board_id, turn, visible.height, visible.width);
        assert_eq!(seen, shape, "{name}");
    }
    assert_eq!(picture_aspect(BoardId::Cps2, Rot0, 384, 224), ratio(4, 3));
}

#[test]
fn cps2_pcm_indices_and_picture_survive_restore() {
    let game = REGISTRY.game("cps2_test").unwrap();
    let regions = top_core::arcade::romset::cps2::diagnostic_regions(&REGISTRY).unwrap();
    let mut session = ArcadeSession::boot(game, &regions, &[], None, NonZeroU64::MIN).unwrap();
    assert!(session.schema().is_empty());
    assert_eq!(session.ticks_per_second().get(), 240_000_000);
    let first = run(&mut session, 1);
    assert_eq!(first.first, [0]);
    assert_eq!(first.frames.len(), 805);
    assert_eq!(first.frames[0], [0, 0]);
    assert_eq!(first.frames[1], [0x1234, -292]);
    let picture = session.retained_picture();
    assert_eq!((picture.width, picture.height), (384, 224));
    assert_eq!(picture.aspect, ratio(4, 3));
    let pixels = picture.pixels.to_vec();
    let state = session.save_named_slot("cps2").unwrap();
    let next = run(&mut session, 1);
    assert_eq!(next.first, [805]);
    assert_eq!(next.frames.len(), 805);
    session
        .load_state(StateContext::File, StateSource::Bytes(&state))
        .unwrap();
    assert_eq!(session.retained_picture().pixels, pixels);
    let replay = run(&mut session, 1);
    assert_eq!(next.first, replay.first);
    assert_eq!(next.frames, replay.frames);
}

/// The cabinet of G-Taste with a panel, on a program that does nothing with it.
#[test]
fn a_mahjong_panel_takes_keys_and_the_cabinet_its_start() {
    use top_core::arcade::{
        RomSetDef,
        drivers::psikyo_sh2::{MAHJONG_KEYS, MJGTASTE_DRIVER},
        romset::psikyo_sh2::diagnostic_program,
    };

    static G_TASTE: GameDef = GameDef {
        title: "panel or joystick",
        driver: &MJGTASTE_DRIVER,
        set: &RomSetDef {
            set_name: "mjgtaste",
            ..*PSIKYO.set
        },
    };
    let regions = assemble_regions(
        &REGISTRY.resolve(G_TASTE.set).unwrap(),
        &[("program", diagnostic_program().as_slice())][..],
    )
    .unwrap();
    let boot =
        |dip| ArcadeSession::boot(&G_TASTE, &regions, &[dip], None, NonZeroU64::MIN).unwrap();
    let (path, keys) = (DevicePath::port(0), &devices::MAHJONG_PANEL);
    assert_eq!(keys.validate(), Ok(()));
    let codes = keys.keys.iter().map(|key| key.code);
    let all = codes.fold(KeySet::EMPTY, KeySet::with);
    assert_eq!(all.0, [MAHJONG_KEYS.into(), 0, 0, 0]);

    let mut session = boot(0);
    assert_eq!(session.value("arcade_mjgtaste_controls"), Some("panel"));
    assert_eq!(
        (session.device(0), session.device(1)),
        (Some(MAHJONG), None)
    );
    assert!(session.devices(0).iter().any(|device| device.id == MAHJONG));
    assert!(session.controls(path).is_none());
    assert!(core::ptr::eq(session.keys(path).unwrap(), keys));
    assert!(session.keys(DevicePath::CONSOLE).is_none());
    let hold = |down| HostEventKind::Keys { path, down };
    push(&mut session, hold(all)).unwrap();
    push(&mut session, device(DevicePath::CONSOLE, 1 | 256)).unwrap();
    assert_eq!(session.key_state(path), Some(all));
    let cabinet = session.device_state(DevicePath::CONSOLE).unwrap();
    assert_eq!(cabinet.actions, 1 | 256);
    push(&mut session, hold(KeySet::EMPTY)).unwrap();
    assert_eq!(session.key_state(path), Some(KeySet::EMPTY));
    let cabinet = session.device_state(DevicePath::CONSOLE).unwrap();
    assert_eq!(cabinet.actions, 1 | 256);
    assert!(push(&mut session, hold(KeySet::EMPTY.with(19))).is_err());

    let mut session = boot(1);
    assert_eq!(
        (session.device(0), session.device(1)),
        (Some(JOYSTICK), None)
    );
    assert!(session.keys(path).is_none() && session.key_state(path).is_none());
    assert!(push(&mut session, hold(KeySet::EMPTY)).is_err());
}

/// Each view with what it shows of the cabinet of [`two_screens`]: the
/// colour of every half of a line.
const VIEWS: [(&str, &[u32]); 3] = [
    ("both", &[0xffff_0000, 0xff00_00ff]),
    ("left", &[0xffff_0000]),
    ("right", &[0xff00_00ff]),
];

/// The cabinet of Hot Debut with a red screen on the left and a blue one on
/// the right.
fn two_screens() -> ArcadeSession {
    use alloc::boxed::Box;
    use top_core::arcade::{
        RomEntry, RomSetDef, Signature, drivers::psikyo_sh2::HOTDEBUT_DRIVER,
        romset::psikyo_sh2::diagnostic_program,
    };

    // The program stores a list of addresses and values. Three of them clear
    // memory that is already clear. Here they end the list of objects before
    // the first one and set the colours behind the objects.
    let mut program = diagnostic_program();
    let stores: [u32; 6] = [
        0x0300_2c04,
        0xc000_0000,
        0x0300_3ff4,
        0xff00_0000,
        0x0300_3ffc,
        0x0000_ff00,
    ];
    for (long, value) in program[0x220..0x238].chunks_exact_mut(4).zip(stores) {
        long.copy_from_slice(&value.to_be_bytes());
    }
    let sig = Signature::of(&program);
    let set = Box::leak(Box::new(RomSetDef {
        set_name: "hotdebut",
        entries: Box::leak(Box::new([RomEntry {
            crc32: sig.crc32,
            sha1: sig.sha1,
            ..PSIKYO.set.entries[0]
        }])),
        ..*PSIKYO.set
    }));
    let game = Box::leak(Box::new(GameDef {
        title: "two screens",
        driver: &HOTDEBUT_DRIVER,
        set,
    }));
    let regions = assemble_regions(
        &REGISTRY.resolve(game.set).unwrap(),
        &[("program", program.as_slice())][..],
    )
    .unwrap();
    ArcadeSession::boot(game, &regions, &[], None, NonZeroU64::MIN).unwrap()
}

fn choose(session: &mut ArcadeSession, view: &str) -> Result<(), EventError> {
    let (key, value) = (SCREENS_VIEW.into(), view.into());
    push(session, HostEventKind::Option { key, value })
}

/// The held picture is what the chosen view shows, in its shape.
fn shows(session: &ArcadeSession, (view, colours): (&str, &[u32])) {
    assert_eq!(session.value(SCREENS_VIEW), Some(view));
    let screens = u32::try_from(colours.len()).unwrap();
    let (shown, av) = (session.retained_picture(), session.av_info());
    assert_eq!((shown.width, shown.height), (320 * screens, 240), "{view}");
    assert_eq!((av.width, av.height), (shown.width, shown.height));
    assert_eq!(av.max_width, 640);
    assert_eq!((shown.pitch, shown.aspect), (2560, av.aspect));
    for line in shown.pixels.chunks(2560) {
        for (dots, colour) in line.chunks_exact(320 * 4).zip(colours) {
            let whole = dots.chunks_exact(4).all(|dot| dot == colour.to_ne_bytes());
            assert!(whole, "{view} {colour:x}");
        }
    }
}

/// The view is a choice of the host alone: one run has the same sound and the
/// same states in all of them, and each state loads in the others.
#[test]
fn a_view_of_one_screen_is_in_no_state_and_crops_a_held_picture() {
    let mut first = None;
    for (view, colours) in VIEWS {
        let mut session = two_screens();
        assert_eq!(session.value(SCREENS_VIEW), Some("both"));
        assert!(choose(&mut session, "top").is_err());
        choose(&mut session, view).unwrap();
        assert!(session.configure_rewind(1 << 24, 10));
        let seat = device(DevicePath::port(3), 0xf0);
        push(&mut session, device(DevicePath::CONSOLE, 4 | 1 << 11)).unwrap();
        push(&mut session, seat).unwrap();
        let seat = session.device_state(DevicePath::port(3)).unwrap();
        assert_eq!(seat.actions, 0xf0);

        let sound = run(&mut session, 2).frames;
        session.capture_rewind().unwrap();
        let slot = session.save_named_slot("two").unwrap();
        shows(&session, (view, colours));
        let later = run(&mut session, 1).frames;
        session.capture_rewind().unwrap();
        let end = session.save_named_slot("end").unwrap();
        let hash = session.state_hash().unwrap();
        let run_of_view = (sound, slot, later, end, hash);
        let expected = first.get_or_insert_with(|| run_of_view.clone());
        assert!(run_of_view == *expected, "{view}");

        // Without a new frame: another view, a rewind and a load.
        for other in VIEWS {
            choose(&mut session, other.0).unwrap();
            shows(&session, other);
        }
        choose(&mut session, view).unwrap();
        session.video.pixels.fill(0);
        session.rewind(1).unwrap();
        shows(&session, (view, colours));
        for other in VIEWS {
            let mut session = two_screens();
            choose(&mut session, other.0).unwrap();
            session
                .load_state(StateContext::File, StateSource::Bytes(&run_of_view.1))
                .unwrap();
            shows(&session, other);
            assert_eq!(session.save_named_slot("two").unwrap(), run_of_view.1);
            assert_eq!(run(&mut session, 1).frames, run_of_view.2);
            shows(&session, other);
        }
    }

    // A movie does not bind a row of this class.
    let row = cabinet_options(two_screens().system.machine().game()).remove(0);
    assert_eq!(row.key, SCREENS_VIEW);
    assert_eq!(row.enhancement, Some(EnhancementClass::FinalPresentation));
    assert!(!row.takes_effect_on_load);

    // A cabinet with one screen has no view to choose.
    let mut single = psikyo_session();
    assert_eq!(single.value(SCREENS_VIEW), None);
    assert!(choose(&mut single, "left").is_err());
}

/// Every monitor of these cabinets is 4 by 3, with 224 lines as with 240.
#[test]
fn a_view_keeps_the_shape_of_a_screen_at_both_heights() {
    use top_core::arcade::{
        DriverInfo, ScreenSpec, VisibleRect, drivers::psikyo_sh2::HOTDEBUT_DRIVER,
    };

    const TALL: ScreenSpec = HOTDEBUT_DRIVER.screen;
    static LOW: DriverInfo = DriverInfo {
        screen: ScreenSpec {
            visible: VisibleRect {
                height: 224,
                ..TALL.visible
            },
            ..TALL
        },
        ..HOTDEBUT_DRIVER
    };
    static GAME: GameDef = GameDef {
        title: "224 lines",
        driver: &LOW,
        set: PSIKYO.set,
    };
    let mut session = two_screens();
    for height in [240_u16, 224] {
        session.video.height = height;
        session.video.aspect = cabinet_aspect(&GAME, 640, height);
        for (view, width, shape) in [
            ("both", 640, ratio(8, 3)),
            ("left", 320, ratio(4, 3)),
            ("right", 320, ratio(4, 3)),
        ] {
            choose(&mut session, view).unwrap();
            let av = session.av_info();
            assert_eq!((av.width, av.height), (width, height.into()), "{view}");
            assert_eq!(av.aspect, shape, "{view} {height}");
        }
    }
}

fn psikyo_session() -> ArcadeSession {
    let program = top_core::arcade::romset::psikyo_sh2::diagnostic_program();
    let regions = assemble_regions(
        &REGISTRY.resolve(PSIKYO.set).unwrap(),
        &[("program", program.as_slice())][..],
    )
    .unwrap();
    ArcadeSession::boot(&PSIKYO, &regions, &[1], None, NonZeroU64::MIN).unwrap()
}

#[test]
fn psikyo_portrait_controls_and_eeprom_survive_restore() {
    let mut session = psikyo_session();
    assert_eq!(session.value("arcade_region"), Some("world"));
    assert_eq!(session.schema().len(), 1);
    let av = session.av_info();
    assert_eq!((av.width, av.height), (224, 320));
    assert_eq!(av.aspect, ratio(3, 4));
    assert!(session.configure_rewind(1 << 24, 10));
    push(&mut session, device(DevicePath::CONSOLE, 1 | 256)).unwrap();
    push(
        &mut session,
        device(DevicePath::port(0), PlayerInput::UP.into()),
    )
    .unwrap();
    let sound = run(&mut session, 2);
    assert_eq!(sound.first[0], 0);
    assert_eq!(sound.frames, vec![[0; 2]; 1599]);

    // The scan starts at the bottom left of the turned monitor. Red shows
    // up and start of player 1.
    let picture = session.retained_picture();
    assert_eq!(picture.pitch, 224 * 4);
    for (i, pixel) in picture.pixels.chunks_exact(4).enumerate() {
        let marker = i % 224 < 16 && i / 224 >= 304;
        let expected: u32 = if marker { 0xff7e_ffff } else { 0xff00_0000 };
        assert_eq!(pixel, expected.to_ne_bytes(), "dot {i}");
    }
    let portrait = picture.pixels.to_vec();
    let eeprom = cabinet_save(&PSIKYO).unwrap();
    let image = session.saves().image(eeprom).unwrap();
    assert_eq!((image.len(), image[4], image[5]), (256, 0xa5, 0x5a));

    session.capture_rewind().unwrap();
    let slot = session.save_named_slot("one").unwrap();
    let next = run(&mut session, 1);
    assert_eq!(next.first, [1599]);
    session.capture_rewind().unwrap();
    session.video.pixels.fill(0);
    session.rewind(1).unwrap();
    assert_eq!(session.retained_picture().pixels, portrait);
    session.video.pixels.fill(0);
    session
        .load_state(StateContext::File, StateSource::Bytes(&slot))
        .unwrap();
    assert_eq!(session.retained_picture().pixels, portrait);
    let replay = run(&mut session, 1);
    assert_eq!((replay.first, replay.frames), (next.first, next.frames));
    assert_eq!(session.retained_picture().pixels, portrait);
}

fn synthetic(name: &str) -> ArcadeSession {
    use alloc::boxed::Box;
    use top_core::arcade::{LoadOp, RegionId, RomEntry, RomFlags, RomSetDef, Signature};

    let game = REGISTRY.game(name).unwrap();
    // Jump from reset to a narrow raster with a blue last line, then halt.
    let mut code = [0; 256];
    code[0xf0..0xf6].copy_from_slice(&[0xd6, 0xf3, 0, 0xff, 0x0f, 0]);
    let writes = [
        (0x31_ff01_u32, 0),
        (0x31_ff02, 63),
        (0x31_ff5f, 0x80),
        (0x60_01bf, 0x7c),
        (0xc0_001c, 2),
    ];
    for (op, (addr, value)) in code.chunks_exact_mut(9).zip(writes) {
        op[..5].copy_from_slice(&[0x09, 0x80, 0xf4, value, 0xf3]);
        op[5..].copy_from_slice(&addr.to_le_bytes());
    }
    let sig = Signature::of(&code);
    let set = Box::leak(Box::new(RomSetDef {
        regions: game.set.regions,
        entries: Box::leak(Box::new([RomEntry {
            name: "test",
            region: RegionId::MainCpu,
            offset: 0xf_ff00,
            length: code.len(),
            op: LoadOp::Raw,
            crc32: sig.crc32,
            sha1: sig.sha1,
            flags: RomFlags::NONE,
        }])),
        ..RomSetDef::empty("synthetic")
    }));
    let regions =
        assemble_regions(&REGISTRY.resolve(set).unwrap(), &[("test", &code[..])][..]).unwrap();
    ArcadeSession::boot(game, &regions, &[15], None, NonZeroU64::MIN).unwrap()
}

#[test]
fn holo_reflects_at_presentation_only_and_keeps_the_narrow_crop() {
    let mut session = synthetic("holo");
    run(&mut session, 1);
    let rgb = session.system.machine().frame_rgb().unwrap();
    assert_eq!(&rgb[223 * 416 * 3..][..3], &[0, 0, 248]);
    let frame = session.retained_picture();
    assert_eq!(
        (frame.width, frame.height, frame.pitch),
        (320, 224, 416 * 4)
    );
    let pixels = frame.pixels.to_vec();
    let pixel = |i: usize| &pixels[4 * i..4 * i + 4];
    assert_eq!(pixel(0), 0xff00_00f8_u32.to_ne_bytes());
    assert_eq!(pixel(319), 0xff00_00f8_u32.to_ne_bytes());
    assert_eq!(pixel(320), 0xff00_0000_u32.to_ne_bytes());
    assert_eq!(pixel(223 * 416), 0xff00_0000_u32.to_ne_bytes());
    let bytes = session.save_named_slot("mirror").unwrap();
    session.video.pixels.fill(0);
    session
        .load_state(StateContext::File, StateSource::Bytes(&bytes))
        .unwrap();
    assert_eq!(session.retained_picture().pixels, pixels);
}

#[test]
fn radm_device_samples_crop_and_audio_continue_after_restore() {
    devices::DRIVING.validate().unwrap();
    devices::ARCADE_CABINET.validate().unwrap();
    let mut session = synthetic("radm");
    let path = DevicePath::port(0);
    assert_eq!(session.frame_number(), 0);
    assert_eq!(session.device(0), Some(WHEEL));
    assert!(session.set_device(0, JOYSTICK).is_err());
    assert!(session.set_device(1, JOYSTICK).is_err());
    assert_eq!(session.set_device(0, WHEEL), Ok(()));
    assert!(session.controls(DevicePath::port(1)).is_none());
    assert_eq!(session.device_state(path).unwrap().axes[0], 128);
    let mut input = DeviceInput {
        actions: 48,
        ..DeviceInput::default()
    };
    input.axes[..3].copy_from_slice(&[121, 255, 17]);
    push(&mut session, HostEventKind::Device { path, input }).unwrap();
    let switches = (1 << devices::BOARD_TEST) | 256 | 1;
    push(&mut session, device(DevicePath::CONSOLE, switches)).unwrap();
    assert_eq!(session.device_state(path).unwrap(), input);
    let mut bad = input;
    bad.axes[1] = 256;
    assert!(push(&mut session, HostEventKind::Device { path, input: bad }).is_err());
    assert_eq!(session.device_state(path).unwrap(), input);
    let sound = run(&mut session, 3);
    assert_eq!(session.cut().edge, 1_610_795);
    assert_eq!(session.frame_number(), 2);
    assert_eq!(sound.first, [0, 800, 1600]);
    assert_eq!(sound.frames.len(), 2400);
    let image = session.retained_picture();
    assert_eq!(
        (image.width, image.height, image.pitch),
        (320, 224, 416 * 4)
    );
    assert_eq!(session.av_info().max_width, 416);
    let bytes = session.save_named_slot("panel").unwrap();
    push(&mut session, device(path, 0)).unwrap();
    session.reset(ResetKind::Soft).unwrap();
    session
        .load_state(StateContext::File, StateSource::Bytes(&bytes))
        .unwrap();
    assert_eq!(session.retained_picture().width, 320);
    assert_eq!(session.device_state(path).unwrap(), input);
    assert_eq!(
        session.device_state(DevicePath::CONSOLE).unwrap().actions,
        switches
    );
    assert_eq!(run(&mut session, 1).first, [2400]);
}

#[test]
fn system32_expansion_ports_and_four_independent_starts() {
    let mut session = synthetic("spidmanu");
    for port in 0..4 {
        let path = DevicePath::port(port);
        session.controls(path).unwrap().validate().unwrap();
        push(&mut session, device(path, 1 << port)).unwrap();
    }
    let buttons = 0xf0f;
    push(&mut session, device(DevicePath::CONSOLE, buttons)).unwrap();
    for port in 0..4 {
        let state = session.device_state(DevicePath::port(port)).unwrap();
        assert_eq!(state.actions, 1 << port);
    }
    assert_eq!(
        session.device_state(DevicePath::CONSOLE).unwrap().actions,
        buttons
    );
    assert!(session.controls(DevicePath::port(4)).is_none());
}

fn cps3_session() -> ArcadeSession {
    let game = REGISTRY.game("cps3_test").unwrap();
    let regions = assemble_regions(&REGISTRY.resolve(game.set).unwrap(), &[][..]).unwrap();
    ArcadeSession::boot(game, &regions, &[], None, NonZeroU64::MIN).unwrap()
}

#[test]
fn cps3_fractional_fields_and_wide_reset_restore_without_audio_gaps() {
    let mut session = cps3_session();
    assert!(!session.rewind_by_default());
    assert!(session.options().schema().is_empty());
    assert_eq!(session.av_info().max_width, 496);
    let mut total = 0;
    for n in 1..=4_u64 {
        let sound = run(&mut session, 1);
        assert_eq!(sound.first, vec![total]);
        total += sound.frames.len() as u64;
        let ticks = n * 2730 * 264 * 175_000_000 / 42_954_545 + 1;
        assert_eq!(session.cut().edge, ticks);
        assert_eq!(session.frame_number(), n - 1);
        assert_eq!(total, (ticks * 48_000 - 1) / 175_000_000);
    }
    assert_eq!(session.av_info().width, 384);
    let normal = session.save_named_slot("standard").unwrap();
    push(&mut session, device(DevicePath::CONSOLE, 64 | 512)).unwrap();
    push(&mut session, device(DevicePath::port(1), 0x210)).unwrap();
    session.reset(ResetKind::Soft).unwrap();
    let audio = run(&mut session, 1);
    assert_eq!(audio.first, vec![total]);
    assert_eq!(session.av_info().width, 496);
    assert_eq!(session.av_info().aspect, ratio(16, 9));
    let wide = session.save_named_slot("wide").unwrap();
    let pixels = session.retained_picture().pixels.to_vec();
    session
        .load_state(StateContext::File, StateSource::Bytes(&normal))
        .unwrap();
    assert_eq!(session.av_info().width, 384);
    assert_eq!(session.av_info().aspect, ratio(4, 3));
    let notice = session.saves().take_notice().unwrap();
    assert_eq!(notice.id, CPS3_EEPROM);
    assert_eq!(notice.detached, crate::save_set::DetachReason::Loaded);
    session
        .load_state(StateContext::File, StateSource::Bytes(&wide))
        .unwrap();
    assert_eq!(session.av_info().width, 496);
    assert_eq!(session.retained_picture().pixels, pixels);
    assert_eq!(session.system.machine().inputs().players[1].bits, 0x610);
}

#[test]
fn a_zn1_state_brings_its_width_while_the_session_is_paused() {
    use top_core::arcade::{drivers::zn1_capcom::DIAGNOSTIC, romset::capcom_zn};

    let members = capcom_zn::diagnostic_members();
    let files: Vec<_> = members
        .iter()
        .map(|(name, bytes)| (*name, bytes.as_slice()))
        .collect();
    let layout = REGISTRY.resolve(DIAGNOSTIC.set).unwrap();
    let regions = assemble_regions(&layout, &files[..]).unwrap();
    let start =
        || ArcadeSession::boot(&DIAGNOSTIC, &regions, &[0x0f], None, NonZeroU64::MIN).unwrap();
    let mut session = start();
    assert_eq!(session.schema().len(), 1);
    assert_eq!(session.value("arcade_zn1_sw2"), Some("off"));
    run(&mut session, 3);
    assert_eq!(session.av_info().width, 320);
    let state = session.save_named_slot("narrow").unwrap();

    let mut paused = start();
    assert_eq!(paused.av_info().width, 640);
    paused
        .load_state(StateContext::File, StateSource::Bytes(&state))
        .unwrap();
    assert_eq!(paused.av_info().width, 320);
    let picture = paused.retained_picture();
    assert_eq!(
        (picture.width, picture.height, picture.pitch),
        (320, 480, 640 * 4)
    );
    let black = 0xff00_0000_u32.to_ne_bytes();
    let pixel = |i: usize| &picture.pixels[4 * i..4 * i + 4];
    assert_ne!(pixel(319), black);
    assert_eq!(pixel(320), black);
}

#[test]
fn cps3_speculation_does_not_confirm_a_cabinet_cartridge_or_flash_write() {
    let mut session = cps3_session();
    let mut pcm = Pcm::default();
    let speculative = RunControl {
        phase: ExecutionPhase::Speculative,
        ..RETAINED
    };
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut pcm,
        effects: &mut NoEffects,
    };
    assert_eq!(
        session.run_frame(speculative, &mut out),
        RunOutcome::FrameDone
    );
    assert_eq!(session.saves().image(CPS3_EEPROM).unwrap(), &[0; 128]);
    assert_eq!(session.saves().image(CPS3_FRAM).unwrap(), &[0; 512]);
    assert_eq!(session.saves().image(CPS3_SIMMS).unwrap().len(), 8);
    run(&mut session, 1);
    assert_eq!(&session.saves().image(CPS3_EEPROM).unwrap()[..4], &[255; 4]);
    assert_eq!(&session.saves().image(CPS3_FRAM).unwrap()[..2], &[255; 2]);
    assert_eq!(
        session.saves().image(CPS3_SIMMS).unwrap().last(),
        Some(&0xa5)
    );
}

/// The write is only in the machine while it waits for its copy, and a rewind
/// or a load of an older cut replaces that machine.
#[test]
fn cps3_waiting_flash_writes_survive_the_way_back() {
    for rewinds in [true, false] {
        let mut session = cps3_session();
        assert!(session.configure_rewind(512 << 20, 10));
        // The program has started and has not reached its flash write.
        session.advance(Time::arcade(64)).unwrap();
        let older = session.save_bytes(StateContext::SameInstance).unwrap();
        session.capture_rewind().unwrap();
        session.simms.rest = 4;
        run(&mut session, 1);
        session.capture_rewind().unwrap();
        assert!(session.simms.waits);
        assert_eq!(session.saves().image(CPS3_SIMMS).unwrap().len(), 8);

        if rewinds {
            session.rewind(1).unwrap();
        } else {
            session
                .load_state(StateContext::SameInstance, StateSource::Bytes(&older))
                .unwrap();
        }
        assert_eq!(session.cut(), Time::arcade(64));
        let ArcadeMachine::Cps3(board) = session.system.machine() else {
            panic!("a CPS-3 cabinet");
        };
        assert_eq!(board.simms().len(), 8);
        assert!(!session.simms.waits);
        session.settle_saves();
        let image = session.saves().image(CPS3_SIMMS).unwrap();
        assert_eq!(image.last(), Some(&0xa5));
    }
}

/// An installation writes flash in almost every frame, and one copy reads all
/// of it. So the first write goes to the set at once and the next ones wait.
#[test]
fn cps3_flash_copies_keep_their_distance_and_lose_no_write() {
    let revision = |session: &ArcadeSession| {
        let ArcadeMachine::Cps3(board) = session.system.machine() else {
            panic!("a CPS-3 cabinet");
        };
        board.flash_revision()
    };
    // The program writes its cell again after each reset.
    let write_again = |session: &mut ArcadeSession| {
        session.reset(ResetKind::Soft).unwrap();
        run(session, 1);
    };
    let mut session = cps3_session();
    run(&mut session, 1);
    let first = revision(&session);
    assert_eq!(session.flash_revision, first);
    assert_eq!(
        (session.simms.rest, session.simms.waits),
        (SIMM_REST, false)
    );

    session.simms.rest = 4;
    write_again(&mut session);
    let second = revision(&session);
    assert_ne!(second, first);
    for _ in 0..2 {
        assert!(session.simms.waits);
        assert_eq!(session.flash_revision, first);
        run(&mut session, 1);
    }
    run(&mut session, 1);
    assert_eq!(session.flash_revision, second);
    assert_eq!(
        (session.simms.rest, session.simms.waits),
        (SIMM_REST, false)
    );

    // A commit takes what waits, but never from a speculative machine.
    write_again(&mut session);
    let here = session.save_bytes(StateContext::SameInstance).unwrap();
    let mut pcm = Pcm::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut pcm,
        effects: &mut NoEffects,
    };
    let speculative = RunControl {
        phase: ExecutionPhase::Speculative,
        ..RETAINED
    };
    assert_eq!(
        session.run_frame(speculative, &mut out),
        RunOutcome::FrameDone
    );
    session.settle_saves();
    assert_eq!(session.flash_revision, second);
    session
        .load_state(StateContext::SameInstance, StateSource::Bytes(&here))
        .unwrap();
    session.settle_saves();
    assert_eq!(session.flash_revision, revision(&session));
    assert!(!session.simms.waits);

    // Without a new write there is nothing to take.
    session.simms.rest = 9;
    session.settle_saves();
    assert_eq!(session.simms.rest, 9);
}

/// Balanced is a host choice: a state saved in one profile continues in the
/// other, and the profile that runs is the one chosen last.
fn balanced_keeps_picture_sound_state_and_identity(
    boot: impl Fn() -> ArcadeSession,
    console: u32,
    second_player: u32,
) {
    use ExecutionProfile::{Exact, Fast, Play};
    let press = |session: &mut ArcadeSession| {
        push(session, device(DevicePath::CONSOLE, console)).unwrap();
        push(session, device(DevicePath::port(1), second_player)).unwrap();
    };
    let mut model = boot();
    run(&mut model, 1);
    let start = model.save_named_slot("start").unwrap();
    let first = run(&mut model, 2).frames;
    press(&mut model);
    let second = run(&mut model, 2).frames;
    let picture = model.retained_picture().pixels.to_vec();
    let end = model.save_named_slot("end").unwrap();
    assert_eq!(model.execution(), Some(ExecutionReport::EXACT));

    for (before, after) in [(Play, Exact), (Exact, Play), (Play, Play)] {
        let mut session = boot();
        session
            .load_state(StateContext::File, StateSource::Bytes(&start))
            .unwrap();
        session.switch_proved(before).unwrap();
        assert_eq!(run(&mut session, 2).frames, first);
        let middle = session.save_named_slot("middle").unwrap();
        session.switch_proved(after).unwrap();
        session
            .load_state(StateContext::File, StateSource::Bytes(&middle))
            .unwrap();
        press(&mut session);
        assert_eq!(run(&mut session, 2).frames, second);
        assert_eq!(session.retained_picture().pixels, picture);
        assert_eq!(session.save_named_slot("end").unwrap(), end);
        let report = session.execution().unwrap();
        assert_eq!(report.selected, after);
        assert!(report.valid());
        assert_eq!(report.identity, ExecutionIdentity::Exact);
    }

    let offer = model.lighter_execution().unwrap();
    assert_eq!(offer.report.selected, Play);
    assert!(offer.report.valid() && offer.differences.is_empty());
    assert_eq!(model.switch_proved(Fast), Err(EventError::Unsupported));
    model.switch_proved(Play).unwrap();
    assert_eq!(model.lighter_execution(), None);
    model.reset(ResetKind::Soft).unwrap();
    run(&mut model, 1);
    assert_eq!(model.execution(), Some(BALANCED));
}

#[test]
fn cps3_balanced_is_the_same_machine() {
    balanced_keeps_picture_sound_state_and_identity(cps3_session, 64 | 512, 0x210);
}

/// The program halts, so Balanced passes the wait for each interrupt.
#[test]
fn system32_balanced_is_the_same_machine() {
    balanced_keeps_picture_sound_state_and_identity(|| synthetic("spidmanu"), 0xf0f, 2);
}

#[test]
fn psikyo_balanced_is_the_same_machine() {
    let up = PlayerInput::UP.into();
    balanced_keeps_picture_sound_state_and_identity(psikyo_session, 1 | 256, up);
}

/// The program writes the boot flash that it runs from, then counts in the
/// battery memory.
#[test]
fn atomiswave_balanced_is_the_same_machine() {
    let game = REGISTRY.game("aw_diag").unwrap();
    let regions = atomiswave_counter();
    let boot = || ArcadeSession::boot(game, &regions, &[1], None, NonZeroU64::MIN).unwrap();
    balanced_keeps_picture_sound_state_and_identity(boot, 0x353, 0x155);
}

#[test]
fn naomi_balanced_is_the_same_machine() {
    let held = u32::from(CabinetSwitches::COIN1) | 1 << 8;
    balanced_keeps_picture_sound_state_and_identity(naomi_session, held, 1 | 1 << 4);
}

#[test]
fn a_board_without_proved_paths_offers_no_other_profile() {
    let mut session = boot(&[0]).unwrap();
    assert_eq!(session.lighter_execution(), None);
    assert_eq!(
        session.switch_proved(ExecutionProfile::Play),
        Err(EventError::Unsupported)
    );
    assert_eq!(session.execution(), Some(ExecutionReport::EXACT));
}

#[test]
fn model1_session_keeps_independent_battery_eeprom_and_sample_phase() {
    use top_core::arcade::drivers::model1::RACING;
    let regions = assemble_regions(&REGISTRY.resolve(RACING.set).unwrap(), &[][..]).unwrap();
    let start = |eeprom: Option<&[u8]>| {
        ArcadeSession::boot_with_eeprom(
            &RACING,
            &regions,
            &[0xfe, 0xfd, 0xfb],
            None,
            eeprom,
            NonZeroU64::MIN,
        )
    };
    let mut cabinet = start(Some(&[0x52; 128])).unwrap();
    assert_eq!(cabinet.value("arcade_dip_a_sw1"), Some("on"));
    assert_eq!(cabinet.value("arcade_dip_b_sw2"), Some("on"));
    assert_eq!(cabinet.value("arcade_dip_c_sw3"), Some("on"));
    let av = cabinet.av_info();
    assert_eq!((av.width, av.height), (496, 384));
    assert_eq!(av.sample_rate, ratio(48_000, 1));
    cabinet.set_driving_inputs([0x7d, 0x39, 0x31]).unwrap();
    let pcm = run(&mut cabinet, 2);
    assert_eq!(pcm.first, [0, 834]);
    assert_eq!(pcm.frames.len(), 1668);
    assert_eq!(cabinet.cut(), Time::arcade(2 * 1_390_720));
    cabinet.reset(ResetKind::Soft).unwrap();
    let slot = cabinet.save_named_slot("panel").unwrap();
    let mut fresh = start(None).unwrap();
    assert_eq!(fresh.saves().image(EEPROM).unwrap(), &[0; 128]);
    fresh
        .load_state(StateContext::File, StateSource::Bytes(&slot))
        .unwrap();
    assert_eq!(fresh.saves().image(EEPROM).unwrap(), &[0x52; 128]);
    assert!(fresh.saves().detached(EEPROM).is_some());
    assert!(fresh.saves().detached(NVRAM).is_none());
    assert!(
        fresh
            .saves()
            .image(NVRAM)
            .unwrap()
            .iter()
            .all(|&b| b == 0xff)
    );
    let ArcadeMachine::Model1(c) = fresh.system.machine() else {
        panic!("wrong driver")
    };
    assert_eq!(c.driving_inputs(), Some([0x7d, 0x39, 0x31]));
}

fn build_naomi_mie_write_rom(addr: u8, val: u8) -> Vec<u8> {
    // Command D2 of `firmware/naomi-mie-diag` writes a byte to the MIE EEPROM.
    let mie_hdr = u32::from_le_bytes([0xD2, 0x20, 0x00, 1]);
    let mie_cmd = u32::from_le_bytes([addr, val, 0x00, 0x00]);
    let writes: [(u32, u32); 9] = [
        (0xAC01_0000, (1 << 31) | 1),
        (0xAC01_0004, 0x0C01_1000),
        (0xAC01_0008, mie_hdr),
        (0xAC01_000C, mie_cmd),
        (0xA05F_6C8C, 0x6155_405F), // SB_MDAPRO
        (0xA05F_6C80, 0xFFFF_0000), // SB_MSYS
        (0xA05F_6C04, 0x0C01_0000), // SB_MDSTAR
        (0xA05F_6C14, 1),           // SB_MDEN
        (0xA05F_6C18, 1),           // SB_MDST
    ];
    let mut code: Vec<u16> = Vec::new();
    let mut lits: Vec<(usize, u32)> = Vec::new();
    for (target, word) in writes {
        lits.push((code.len(), target));
        code.push(0xD000);
        lits.push((code.len(), word));
        code.push(0xD100);
        code.push(0x2012);
    }
    code.extend_from_slice(&[0x001B, 0xAFFD, 0x0009]);
    if code.len() % 2 != 0 {
        code.push(0x0009);
    }
    let pool_base = code.len() * 2;
    for (slot, (idx, word)) in lits.into_iter().enumerate() {
        let base_pc = ((idx * 2) & !3) + 4;
        let disp = (pool_base + slot * 4 - base_pc) / 4;
        code[idx] |= u16::try_from(disp).unwrap();
        let [b0, b1, b2, b3] = word.to_le_bytes();
        code.push(u16::from_le_bytes([b0, b1]));
        code.push(u16::from_le_bytes([b2, b3]));
    }
    let mut rom = Vec::with_capacity(code.len() * 2);
    for w in code {
        rom.extend_from_slice(&w.to_le_bytes());
    }
    rom
}

#[test]
fn naomi_session_persists_mie_eeprom_and_defaults_erased_without_file() {
    use top_core::arcade::{
        LoadOp, RomEntry, RomFlags, RomSetDef, Signature,
        drivers::naomi,
        romset::naomi::{
            self as naomi_sets, DIAGNOSTIC_BIOS_BYTES, DIAGNOSTIC_CART_BYTES, DIAGNOSTIC_MIE_BYTES,
        },
    };

    let diag = REGISTRY.game("naomi_diag").unwrap();
    let diag_regions = assemble_regions(
        &REGISTRY.resolve(diag.set).unwrap(),
        &[
            ("naomi_diag.ic27", DIAGNOSTIC_BIOS_BYTES),
            ("naomi_diag.mie", DIAGNOSTIC_MIE_BYTES),
            ("naomi_diag.cart", DIAGNOSTIC_CART_BYTES),
        ][..],
    )
    .unwrap();
    let mut fresh = ArcadeSession::boot(diag, &diag_regions, &[1], None, NonZeroU64::MIN).unwrap();
    assert_eq!(fresh.saves().image(NVRAM).unwrap().len(), 32_768);
    assert_eq!(fresh.saves().image(EEPROM).unwrap(), &[0xFF; 128]);
    assert_eq!(fresh.saves().image(MIE_EEPROM).unwrap(), &[0xFF; 128]);

    let rom = build_naomi_mie_write_rom(0x2A, 0x5A);
    let entry = |name, region, bytes: &[u8]| {
        let sig = Signature::of(bytes);
        RomEntry {
            name,
            region,
            offset: 0,
            length: bytes.len(),
            sha1: sig.sha1,
            crc32: sig.crc32,
            op: LoadOp::Raw,
            flags: RomFlags::NONE,
        }
    };
    let set = Box::leak(Box::new(RomSetDef {
        regions: Box::leak(Box::new([
            naomi_sets::boot_eprom_region(),
            naomi_sets::mie_program_region(naomi_sets::MIE_PROGRAM_BYTES),
        ])),
        entries: Box::leak(Box::new([
            entry("naomi_diag.ic27", naomi_sets::BOOT_EPROM, &rom),
            entry(
                "naomi_diag.mie",
                naomi_sets::MIE_PROGRAM,
                DIAGNOSTIC_MIE_BYTES,
            ),
        ])),
        ..RomSetDef::empty("naomi_diag_mie_save")
    }));
    let regions = assemble_regions(
        &REGISTRY.resolve(set).unwrap(),
        &[
            ("naomi_diag.ic27", rom.as_slice()),
            ("naomi_diag.mie", DIAGNOSTIC_MIE_BYTES),
        ][..],
    )
    .unwrap();
    let game = Box::leak(Box::new(GameDef {
        title: "NAOMI MIE Save Test",
        driver: &naomi::DRIVER,
        set,
    }));

    let mut writer = ArcadeSession::boot(game, &regions, &[1], None, NonZeroU64::MIN).unwrap();
    run(&mut writer, 2);
    let saved_mie = writer.saves().image(MIE_EEPROM).unwrap().to_vec();
    assert_eq!(saved_mie[0x2A], 0x5A);
    assert_eq!(writer.saves().image(EEPROM).unwrap()[0x2A], 0xFF);

    let mut rebooted = ArcadeSession::boot_with_saves(
        game,
        &regions,
        &[1],
        KeptMemory {
            eeprom_mie: Some(&saved_mie),
            ..KeptMemory::default()
        },
        NonZeroU64::MIN,
    )
    .unwrap();
    assert_eq!(rebooted.saves().image(MIE_EEPROM).unwrap()[0x2A], 0x5A);
    assert_eq!(rebooted.saves().image(EEPROM).unwrap()[0x2A], 0xFF);
}

/// The diagnostic NAOMI set with an M2 cartridge: an erased mask ROM and the
/// serial memory `image`, which is made up.
fn naomi_m2_set(image: &'static [u8]) -> (&'static GameDef, LoadedRegions) {
    use top_core::arcade::romset::naomi as sets;
    naomi_set(image, sets::cart_m2_region(0), &[])
}

/// A GD-ROM set with a made-up game in the DIMM memory.
fn naomi_gd_set(image: &'static [u8]) -> (&'static GameDef, LoadedRegions) {
    use top_core::arcade::{ChdEntry, ChdKind, RomFlags, romset::naomi as sets};
    static DISC: [ChdEntry; 1] = [ChdEntry {
        region: sets::GD_DISK,
        name: "disc",
        sha1: [7; 20],
        kind: ChdKind::GdRom,
        flags: RomFlags::NONE,
        writable: false,
    }];
    let pic = sets::security_pic_region(sets::discs::PIC_IMAGE_BYTES);
    let (game, regions) = naomi_set(image, pic, &DISC);
    let regions = regions.with_disk_contents(sets::GD_DISK, vec![9; 64]);
    (game, regions.unwrap())
}

/// The diagnostic NAOMI set with the board that `part` is on.
fn naomi_set(
    image: &'static [u8],
    part: top_core::arcade::RomRegion,
    disks: &'static [top_core::arcade::ChdEntry],
) -> (&'static GameDef, LoadedRegions) {
    use top_core::arcade::{
        LoadOp, RomEntry, RomFlags, RomSetDef, Signature,
        drivers::naomi,
        romset::naomi::{self as sets, DIAGNOSTIC_BIOS_BYTES, DIAGNOSTIC_MIE_BYTES},
    };

    let files = [
        ("boot", DIAGNOSTIC_BIOS_BYTES),
        ("mie", DIAGNOSTIC_MIE_BYTES),
        ("serial", image),
    ];
    let homes = [sets::BOOT_EPROM, sets::MIE_PROGRAM, sets::CART_SERIAL];
    let entries: Vec<_> = files
        .into_iter()
        .zip(homes)
        .map(|((name, bytes), region)| {
            let sig = Signature::of(bytes);
            RomEntry {
                name,
                region,
                offset: 0,
                length: bytes.len(),
                sha1: sig.sha1,
                crc32: sig.crc32,
                op: LoadOp::Raw,
                flags: RomFlags::NONE,
            }
        })
        .collect();
    let set = Box::leak(Box::new(RomSetDef {
        regions: Box::leak(Box::new([
            sets::boot_eprom_region(),
            sets::mie_program_region(sets::MIE_PROGRAM_BYTES),
            part,
            sets::cart_serial_region(),
        ])),
        entries: Box::leak(entries.into_boxed_slice()),
        disks,
        ..RomSetDef::empty("naomi_diag_board")
    }));
    let regions = assemble_regions(&REGISTRY.resolve(set).unwrap(), &files[..]).unwrap();
    let game = Box::leak(Box::new(GameDef {
        title: "NAOMI cartridge save test",
        driver: &naomi::DRIVER,
        set,
    }));
    (game, regions)
}

#[test]
fn a_gd_rom_set_reports_its_start_in_the_dimm_memory_and_makes_no_claim() {
    use crate::{
        IntegrityClaim,
        execution::{ClaimRefusal, check_session},
    };
    static IMAGE: [u8; 132] = [0x3C; 132];
    for (set, dimm) in [(naomi_m2_set(&IMAGE), false), (naomi_gd_set(&IMAGE), true)] {
        let mut session = ArcadeSession::boot(set.0, &set.1, &[1], None, NonZeroU64::MIN).unwrap();
        let report = session.integrity();
        let row = (DIMM_START.0.into(), DIMM_START.1.into());
        assert_eq!(report.options.contains(&row), dimm);
        let altered = EnhancementClass::MachineAltering;
        assert_eq!(report.enhancements.contains(&altered), dimm);
        for claim in [
            IntegrityClaim::Hardcore,
            IntegrityClaim::Ranked,
            IntegrityClaim::Verify,
        ] {
            let refused = check_session(&mut session, claim).err();
            assert_eq!(refused, dimm.then_some(ClaimRefusal::Settings));
        }
    }
}

#[test]
fn naomi_session_keeps_the_serial_memory_of_a_cartridge() {
    static IMAGE: [u8; 132] = [0x3C; 132];
    let (game, regions) = naomi_m2_set(&IMAGE);
    let boot = |cart_serial| {
        let kept = KeptMemory {
            cart_serial,
            ..KeptMemory::default()
        };
        ArcadeSession::boot_with_saves(game, &regions, &[1], kept, NonZeroU64::MIN)
    };
    let mut fresh = boot(None).unwrap();
    let first = fresh.saves().image(CART_SERIAL).unwrap().to_vec();
    assert_eq!(first[..132], IMAGE);
    assert_eq!(first[132..], [0]);

    let mut saved = first;
    saved[40] = 0x5A;
    let mut rebooted = boot(Some(&saved)).unwrap();
    assert_eq!(rebooted.saves().image(CART_SERIAL).unwrap(), &saved[..]);
    run(&mut rebooted, 1);
    assert_eq!(rebooted.saves().image(CART_SERIAL).unwrap(), &saved[..]);
    // Every other memory of the cabinet starts erased.
    assert_eq!(rebooted.saves().image(EEPROM).unwrap(), &[0xFF; 128]);
    assert!(boot(Some(&saved[1..])).is_err());
}

/// Where [`atomiswave_counter`] writes 0x5A in its boot flash.
const FLASH_CELL: usize = 0x1_C123;

/// An Atomiswave motherboard that programs one byte of its boot flash, then
/// counts in the first word of the battery SRAM.
fn atomiswave_counter() -> LoadedRegions {
    use top_core::arcade::{LoadOp, RomEntry, RomFlags, RomSetDef, Signature};

    // Copy the 13 longs from 1Ch to main memory and jump there, because a
    // busy flash answers with its status. Write AA to 555h, 55 to 2AAh, A0 to
    // 555h and 5A to 1C123h of the flash. Then: mov.l r0,@r1; add #1,r0;
    // bra; nop, with r1 on the SRAM.
    #[rustfmt::skip]
    let code: Vec<u8> = [
        0xC706_u16, 0xD105, 0xE20D, 0x6306, 0x2132, 0x7104, 0x4210, 0x8BFA, 0xD101, 0x412B, 0x0009,
        0x0009, 0x0000, 0xAC00, 0xD108, 0xD209, 0xD309, 0xE4AA, 0x2140, 0xE455, 0x2240, 0xE4A0,
        0x2140, 0xE45A, 0x2340, 0xD106, 0xE000, 0x2102, 0x7001, 0xAFFC, 0x0009, 0x0009, 0x0555,
        0xA000, 0x02AA, 0xA000, 0xC123, 0xA001, 0x0000, 0xA020,
    ]
    .iter()
    .flat_map(|word| word.to_le_bytes())
    .collect();
    let sig = Signature::of(&code);
    let set = Box::leak(Box::new(RomSetDef {
        regions: Box::leak(Box::new([atomiswave::ic23_region()])),
        entries: Box::leak(Box::new([RomEntry {
            name: "counter.ic23",
            region: atomiswave::BOOT_FLASH_IC23,
            offset: 0,
            length: code.len(),
            sha1: sig.sha1,
            crc32: sig.crc32,
            op: LoadOp::Raw,
            flags: RomFlags::NONE,
        }])),
        ..RomSetDef::empty("aw_diag_counter")
    }));
    assemble_regions(
        &REGISTRY.resolve(set).unwrap(),
        &[("counter.ic23", code.as_slice())][..],
    )
    .unwrap()
}

#[test]
fn atomiswave_controls_switches_memory_and_state_pass_through_the_session() {
    let game = REGISTRY.game("aw_diag").unwrap();
    let regions = atomiswave_counter();
    let boot = |kept: Option<&[u8]>| {
        ArcadeSession::boot(game, &regions, &[0b01], kept, NonZeroU64::MIN).unwrap()
    };
    let flash = |session: &mut ArcadeSession| session.saves().image(BOOT_FLASH).unwrap().to_vec();
    let mut session = boot(None);
    assert_eq!(flash(&mut session), vec![0; 16_384]);
    let av = session.av_info();
    assert_eq!((av.width, av.height), (640, 480));
    assert_eq!(av.aspect, ratio(4, 3));
    assert!(!session.rewind_by_default());
    assert_eq!(session.schema().len(), 2);
    assert_eq!(session.value("arcade_sw1"), Some("31khz"));
    assert_eq!(session.value("arcade_sw2"), Some("off"));

    // Both coin slots, Service, Test and both Start buttons, then the stick
    // and the five buttons of each player.
    let console = 0x353;
    push(&mut session, device(DevicePath::CONSOLE, console)).unwrap();
    push(&mut session, device(DevicePath::port(0), 0x1FF)).unwrap();
    push(&mut session, device(DevicePath::port(1), 0x155)).unwrap();
    let held = session.system.machine().inputs();
    assert_eq!(held.switches.bits, 0x53);
    assert_eq!(held.players[0].bits, 0x1FF | PlayerInput::START);
    assert_eq!(held.players[1].bits, 0x155 | PlayerInput::START);
    let shown = |path| session.device_state(path).unwrap().actions;
    assert_eq!(shown(DevicePath::CONSOLE), console);
    assert_eq!(shown(DevicePath::port(0)), 0x1FF);

    run(&mut session, 1);
    let sram = |session: &mut ArcadeSession| session.saves().image(NVRAM).unwrap().to_vec();
    let kept = sram(&mut session);
    assert_eq!(kept.len(), 131_072);
    assert_ne!(kept[..4], [0; 4]);
    // One mark and the byte that the program wrote.
    let changes = flash(&mut session);
    assert_eq!(changes.len(), 16_384 + 1);
    assert_eq!((changes[FLASH_CELL / 8], changes[16_384]), (1 << 3, 0x5A));
    let revision = |session: &ArcadeSession| {
        let ArcadeMachine::Atomiswave(board) = session.system.machine() else {
            panic!("an Atomiswave cabinet");
        };
        board.boot_flash_revision()
    };
    let recorded = session.flash_revision;
    assert_eq!(recorded, revision(&session));

    let bytes = session.save_named_slot("one").unwrap();
    run(&mut session, 1);
    let after = (sram(&mut session), session.cut());
    assert_ne!(after.0, kept);
    push(&mut session, device(DevicePath::CONSOLE, 0)).unwrap();
    session
        .load_state(StateContext::File, StateSource::Bytes(&bytes))
        .unwrap();
    assert_eq!(sram(&mut session), kept);
    assert_eq!(session.system.machine().inputs(), held);
    run(&mut session, 1);
    assert_eq!((sram(&mut session), session.cut()), after);
    assert_eq!(flash(&mut session), changes);

    // Without a write the flash is not compared again. Rewind can bring other
    // bytes, so the next confirmed frame compares it.
    let recorded = session.flash_revision;
    run(&mut session, 1);
    assert_eq!(revision(&session), recorded);
    let here = session.save_bytes(StateContext::SameInstance).unwrap();
    session
        .load_state(StateContext::SameInstance, StateSource::Bytes(&here))
        .unwrap();
    assert_eq!(session.flash_revision, recorded);
    assert_ne!(revision(&session), recorded);
    run(&mut session, 1);
    assert_eq!(session.flash_revision, revision(&session));
    assert_eq!(flash(&mut session), changes);

    // A state of another session brings both memories. Each one differs from
    // what that session started with, so each leaves its file alone.
    let mut other = boot(None);
    other
        .load_state(StateContext::File, StateSource::Bytes(&bytes))
        .unwrap();
    assert_eq!(sram(&mut other), kept);
    assert_eq!(flash(&mut other), changes);
    let detached = other.saves().detached(BOOT_FLASH);
    assert!(detached.is_some());
    assert_eq!(detached, other.saves().detached(NVRAM));

    // The battery memory of one session is the start of the next one.
    assert_eq!(sram(&mut boot(Some(&kept))), kept);
    let mount = |boot_flash| {
        let saves = AtomiswaveSaves {
            sram: Some(&kept),
            boot_flash: Some(boot_flash),
        };
        ArcadeSession::boot_atomiswave(game, &regions, 0b01, saves, NonZeroU64::MIN)
    };
    let mut next = mount(&changes).unwrap();
    assert_eq!(
        (sram(&mut next), flash(&mut next)),
        (kept.clone(), changes.clone())
    );
    let ArcadeMachine::Atomiswave(board) = next.system.machine() else {
        panic!("an Atomiswave cabinet");
    };
    assert_eq!(board.boot_flash()[FLASH_CELL], 0x5A);
    assert!(matches!(
        mount(&[0; 64]).err(),
        Some(top_state::StateError::IncompatibleOption(_))
    ));
}

fn holly_session(set: &str, files: &[(&str, &[u8])], dips: &[u8]) -> ArcadeSession {
    let game = REGISTRY.game(set).unwrap();
    let regions = assemble_regions(&REGISTRY.resolve(game.set).unwrap(), files).unwrap();
    ArcadeSession::boot(game, &regions, dips, None, NonZeroU64::MIN).unwrap()
}

fn naomi_session() -> ArcadeSession {
    use top_core::arcade::romset::naomi::{
        DIAGNOSTIC_BIOS_BYTES, DIAGNOSTIC_CART_BYTES, DIAGNOSTIC_MIE_BYTES,
    };
    let files = [
        ("naomi_diag.ic27", DIAGNOSTIC_BIOS_BYTES),
        ("naomi_diag.mie", DIAGNOSTIC_MIE_BYTES),
        ("naomi_diag.cart", DIAGNOSTIC_CART_BYTES),
    ];
    holly_session("naomi_diag", &files, &[15])
}

#[test]
fn holly_boards_number_their_samples_without_gaps() {
    use top_core::arcade::romset::atomiswave::{DIAGNOSTIC_BIOS_BYTES, DIAGNOSTIC_CART_BYTES};
    let files = [
        ("awbios_diag.ic23", DIAGNOSTIC_BIOS_BYTES),
        ("aw_diag.prog", DIAGNOSTIC_CART_BYTES),
    ];
    for mut session in [naomi_session(), holly_session("aw_diag", &files, &[0])] {
        // More than 4 MiB of state and no measurement yet (ADR-0071 §5.4).
        assert!(!session.rewind_by_default());
        let mut total = 0;
        for _ in 0..3 {
            let sound = run(&mut session, 1);
            assert_eq!(sound.first, [total]);
            total += sound.frames.len() as u64;
            assert_eq!(total, session.cut().edge.div_ceil(11_025_000));
        }
    }
}

#[test]
fn naomi_numbers_its_samples_through_a_reset_and_from_a_sample_edge() {
    const PERIOD: u64 = 11_025_000;
    let mut session = naomi_session();
    let mut total = run(&mut session, 2).frames.len() as u64;
    session.reset(ResetKind::Soft).unwrap();
    let sound = run(&mut session, 1);
    assert_eq!(sound.first, [total]);
    total += sound.frames.len() as u64;
    assert_eq!(total, session.cut().edge.div_ceil(PERIOD));

    for reset in [false, true] {
        // The sample of the edge at the cut belongs to the next run.
        let edge = Time::arcade((total + 10) * PERIOD);
        session.video.samples.clear();
        let outcome = session.system.run_arcade_with_output(
            &mut top_core::Play,
            edge,
            &mut session.recovery,
            &mut session.video,
        );
        assert!(matches!(outcome, top_core::RunOutcome::Reached(_)));
        assert_eq!(session.cut(), edge);
        assert_eq!(session.video.samples.len(), 10);
        total += 10;
        if reset {
            session.reset(ResetKind::Soft).unwrap();
        }
        let sound = run(&mut session, 1);
        assert_eq!(sound.first, [total]);
        total += sound.frames.len() as u64;
        assert_eq!(total, session.cut().edge.div_ceil(PERIOD));
    }
}

#[test]
fn naomi_rewinds_when_the_player_turns_it_on() {
    use sha2::{Digest, Sha256};

    let mut session = naomi_session();
    assert!(!session.rewind_by_default());
    assert_eq!(session.rewind_storage(), (0, 0, false));
    // The history has no room for one state of this board.
    assert!(!session.configure_rewind(1 << 22, 10));
    assert!(session.configure_rewind(512 << 20, 10));
    // The first frame ends before the board finishes a picture.
    run(&mut session, 2);
    session.capture_rewind().unwrap();
    let cut = session.cut();
    let picture = session.retained_picture().pixels.to_vec();
    // The digest keeps a failure from printing the whole state.
    let state = |session: &ArcadeSession| {
        Sha256::digest(session.save_bytes(StateContext::SameBinary).unwrap())
    };
    let saved = state(&session);
    let sound = run(&mut session, 1);
    session.capture_rewind().unwrap();
    session.video.pixels.fill(0);

    session.rewind(1).unwrap();
    assert_eq!(session.cut(), cut);
    assert_eq!(session.retained_picture().pixels, picture);
    assert_eq!(state(&session), saved);
    let replay = run(&mut session, 1);
    assert_eq!(replay.first, sound.first);
    assert_eq!(replay.frames, sound.frames);
}

#[test]
fn naomi_cabinet_controls_reach_the_io_board_and_follow_a_slot() {
    const START1: u32 = 1 << 8;
    let switches = |bits: u8| device(DevicePath::CONSOLE, u32::from(bits) | START1);
    // The program on the main board reads this board through the MIE.
    let board = |session: &ArcadeSession| {
        let ArcadeMachine::Naomi(cabinet) = session.system.machine() else {
            panic!("expected the NAOMI");
        };
        *cabinet.jvs().unwrap().state()
    };
    let held = CabinetSwitches::COIN1 | CabinetSwitches::SERVICE1 | CabinetSwitches::TEST;

    let mut session = naomi_session();
    push(&mut session, device(DevicePath::port(0), 1 | 1 << 4)).unwrap();
    let idle = board(&session);
    let mut seen = Vec::new();
    for bit in [
        CabinetSwitches::TEST,
        CabinetSwitches::SERVICE1,
        CabinetSwitches::COIN1,
        CabinetSwitches::COIN2,
    ] {
        push(&mut session, switches(bit)).unwrap();
        let state = board(&session);
        assert_eq!(state.switches.count_ones(), 1);
        assert!(!seen.contains(&state.switches));
        seen.push(state.switches);
        assert_eq!(state.players[1], idle.players[1]);
        // The start contact joins the stick and the button of the port.
        assert_eq!(state.players[0].count_ones(), 3);
    }
    assert_eq!(board(&session).coin_counts, [1, 1]);

    push(&mut session, switches(held)).unwrap();
    run(&mut session, 2);
    let at_slot = board(&session);
    assert_eq!(at_slot.coin_counts, [2, 1]);
    let picture = session.retained_picture().pixels.to_vec();
    let slot = session.save_named_slot("coin").unwrap();
    let sound = run(&mut session, 1);
    let end = session.save_named_slot("end").unwrap();

    let mut other = naomi_session();
    other
        .load_state(StateContext::File, StateSource::Bytes(&slot))
        .unwrap();
    assert_eq!(board(&other), at_slot);
    assert_eq!(other.retained_picture().pixels, picture);
    // The coin that is still held does not count again.
    push(&mut other, switches(held)).unwrap();
    assert_eq!(board(&other).coin_counts, [2, 1]);
    let replay = run(&mut other, 1);
    assert_eq!(replay.first, sound.first);
    assert_eq!(replay.frames, sound.frames);
    assert_eq!(other.save_named_slot("end").unwrap(), end);
}
