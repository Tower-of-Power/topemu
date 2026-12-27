// SPDX-License-Identifier: MPL-2.0
//! Power cycles with locally assembled cartridges and the real save writer.

use std::{fs, path::Path, time::Duration};

use top_host_api::clock::{ClockValue, HostInstant};

use super::*;
use crate::{
    family::{check_ports, check_saves},
    input::{Control, ControlChange, Input, Layout, ScriptedInput, declared_devices},
    save_media::SaveMedia,
    tool::{Frame, cartridge, run_frame},
};

fn start(config: &Config, title: u8, save: u8, clock: bool, code: &[u8]) -> Start {
    let mut rom = vec![0; 0x1_0000];
    rom[..code.len()].copy_from_slice(code);
    rom[code.len()] = 0xf4;
    let footer = &mut rom[0xfff0..];
    footer[..5].copy_from_slice(&[0xea, 0, 0, 0, 0xf0]);
    footer[7] = title & 1;
    footer[8] = title;
    footer[11] = save;
    footer[12] = 4;
    footer[13] = u8::from(clock);
    Start::prepare(&StartRequest {
        config,
        key: "game",
        content: &cartridge(Family::Wswan, &rom),
        firmware: Path::new(""),
    })
    .unwrap()
}

fn open(start: &Start, dir: &Path) -> Console {
    start.boot(Some(dir.to_owned().into())).unwrap()
}

fn close(mut console: Console) {
    let mut worker = SaveMedia::take(&mut console).unwrap().unwrap();
    worker.commit(Duration::ZERO, &mut console).unwrap();
    worker.close(&mut console).unwrap();
}

fn write_word(port: u8) -> Vec<u8> {
    // EWEN followed by WRITE 1,1234h on the short command interface.
    [
        (2, 0x30),
        (3, 1),
        (4, 0x40),
        (0, 0x34),
        (1, 0x12),
        (2, 0x41),
        (4, 0x20),
    ]
    .into_iter()
    .flat_map(|(offset, value)| [0xb0, value, 0xe6, port + offset])
    .collect()
}

#[test]
fn wswan_footer_and_override_select_a_console_and_its_devices() {
    check_saves("wswan", SAVES).unwrap();
    let mut config = Config::default();
    let mono = start(&config, 0, 0, false, &[]);
    let color = start(&config, 1, 0, false, &[]);
    assert_eq!(mono.model, Model::Aswan);
    assert_eq!(color.model, Model::Sphinx);
    assert_eq!(
        mono.expected_saves().unwrap(),
        [("wswan-eeprom-swan.eep".into(), 128)]
    );
    let session = color.boot(None).unwrap().session;
    check_ports(PORTS, &session).unwrap();
    assert!(session.clock_reading().is_none());
    config.options.insert(MODEL_KEY.into(), "crystal".into());
    let crystal = start(&config, 0, 0, false, &[]);
    assert_eq!(crystal.model, Model::Sphinx2);
    config
        .game_options
        .entry("game".into())
        .or_default()
        .insert(MODEL_KEY.into(), "swan".into());
    assert_eq!(start(&config, 1, 0, false, &[]).model, Model::Aswan);
    assert!(
        WonderSwan
            .check_medium("cartridge", &Medium::Bytes(vec![0; 16].into()))
            .is_err()
    );
}

#[test]
fn wswan_vsync_measures_the_whole_frame_step() {
    let short = [0xb0, 0, 0xe6, 0x16];
    // The first scan ends after line 144. Subsequent scans include the
    // blanking interval. One-line fields alternately join in 80s and 79s.
    let regular = [145 * 1024, FIELD_TICKS];
    let joined = [80 * 1024, 79 * 1024];
    for (code, steps) in [(&[][..], regular), (&short[..], joined)] {
        let game = start(&Config::default(), 0, 0, false, code);
        let mut console = game.boot(None).unwrap();
        let nominal = console.fixed_vsync_field().unwrap();
        assert_eq!((nominal.ticks, nominal.tolerance), (162_816, 0));
        assert!(console.take_field_cadence().is_none());
        for ticks in steps {
            run_frame(console.core(), &Frame::default()).unwrap();
            let measured = console.take_field_cadence().unwrap();
            assert_eq!((measured.ticks, measured.aligned), (ticks, true));
            assert!(console.take_field_cadence().is_none());
        }
    }
}

#[test]
fn wswan_two_games_share_one_owner_but_other_models_and_saves_are_separate() {
    let folder = tempfile::tempdir().unwrap();
    let dir = folder.path();
    let mut config = Config::default();
    let mut code = write_word(0xba);
    code.extend(write_word(0xc4));
    let game = start(&config, 1, 0x10, false, &code);
    let mut first = open(&game, dir);
    run_frame(first.core(), &Frame::default()).unwrap();
    close(first);
    let other = start(&config, 3, 0x10, false, &[]);
    let second = open(&other, dir);
    assert_eq!(&second.session.console_eeprom()[2..4], &[0x34, 0x12]);
    assert_eq!(second.session.console_eeprom()[0x78], 3);
    assert_eq!(&second.session.cartridge_save()[2..4], &[0, 0]);
    close(second);
    // Both color models have 2 KiB. They must still use different files.
    config.options.insert(MODEL_KEY.into(), "crystal".into());
    let crystal = start(&config, 1, 0x10, false, &code);
    let again = open(&crystal, dir);
    assert_eq!(&again.session.console_eeprom()[2..4], &[0, 0]);
    assert_eq!(&again.session.cartridge_save()[2..4], &[0x34, 0x12]);
    close(again);
    assert!(dir.join("wswan-eeprom-color.eep").is_file());
    assert!(dir.join("wswan-eeprom-crystal.eep").is_file());
}

#[test]
fn wswan_sram_survives_close_and_a_bad_size_is_not_overwritten() {
    let folder = tempfile::tempdir().unwrap();
    let dir = folder.path();
    let code = [0xb8, 0, 0x10, 0x8e, 0xd8, 0xc6, 6, 3, 0, 0x5a];
    let game = start(&Config::default(), 0, 2, false, &code);
    let mut first = open(&game, dir);
    run_frame(first.core(), &Frame::default()).unwrap();
    close(first);
    assert!(!dir.join("wswan-eeprom-swan.eep").exists());
    let second = open(&game, dir);
    assert_eq!(second.session.cartridge_save()[3], 0x5a);
    close(second);
    let names = game.expected_saves().unwrap();
    let (name, length) = &names[1];
    assert_eq!(*length, 32768);
    let path = dir.join(name);
    fs::write(&path, [1, 2, 3]).unwrap();
    let error = game.boot(Some(dir.to_owned().into())).err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert_eq!(fs::read(path).unwrap(), [1, 2, 3]);
}

#[test]
fn wswan_clock_only_board_writes_no_sram_and_fixed_time_leaves_the_clock_alone() {
    let folder = tempfile::tempdir().unwrap();
    let dir = folder.path();
    let mut game = start(&Config::default(), 0, 0, true, &[]);
    let at = |utc| {
        ClockChoice::Host(HostInstant {
            utc,
            offset_seconds: 0,
        })
    };
    let now = CivilTime::Y2000.seconds() + 500;
    game.set_clock(at(now));
    let mut first = open(&game, dir);
    run_frame(first.core(), &Frame::default()).unwrap();
    close(first);
    let files = game.media().unwrap().pop().unwrap().1;
    assert!(files.memory.is_none());
    let path = dir.join(files.clock.unwrap());
    let kept = fs::read(&path).unwrap();
    game.set_clock(FIXED);
    let fixed = open(&game, dir);
    assert_eq!(
        fixed.clock_readings()[0].value,
        ClockValue::Date(Some(CivilTime::Y2000))
    );
    close(fixed);
    assert_eq!(fs::read(&path).unwrap(), kept);
    game.set_clock(at(now + 600));
    let resumed = open(&game, dir);
    assert_eq!(
        resumed.clock_readings()[0].value,
        ClockValue::Date(CivilTime::new(now + 600))
    );
    close(resumed);
}

#[test]
fn wswan_automatic_turn_uses_the_footer_when_the_game_has_no_clear_request() {
    use top_gfx::Rotation::{R0, R90};

    for (flags, icons, initial, after) in [
        (4, 2, R0, R90),
        (5, 4, R90, R0),
        (5, 0, R90, R90),
        (4, 6, R0, R0),
        (5, 6, R90, R90),
    ] {
        let mut rom = vec![0; 0x1_0000];
        rom[..5].copy_from_slice(&[0xb0, icons, 0xe6, 0x15, 0xf4]);
        rom[0xfff0..0xfff5].copy_from_slice(&[0xea, 0, 0, 0, 0xf0]);
        rom[0xfffc] = flags;
        let game = Start::prepare(&StartRequest {
            config: &Config::default(),
            key: "turn",
            content: &cartridge(Family::Wswan, &rom),
            firmware: Path::new(""),
        })
        .unwrap();
        let mut console = game.boot(None).unwrap();
        assert_eq!(console.video_rotation(), initial);
        let frame = run_frame(console.core(), &Frame::default()).unwrap();
        assert_eq!((frame.width, frame.height), (224, 144));
        assert_eq!(console.video_rotation(), after);
        check_ports(PORTS, &console.session).unwrap();
    }
}

#[test]
fn wswan_live_and_startup_options_share_the_game_overrides() {
    use top_gfx::Rotation::{R0, R90};
    use top_host_api::wswan::Output;

    let mut config = Config::default();
    let launch = |config: &Config| {
        start(config, 0, 0, false, &[0xb0, 2, 0xe6, 0x15])
            .boot(None)
            .unwrap()
    };
    config.options.insert(OUTPUT_KEY.into(), "speaker".into());
    config
        .options
        .insert(ORIENTATION_KEY.into(), "horizontal".into());
    let mut global = launch(&config);
    run_frame(global.core(), &Frame::default()).unwrap();
    assert_eq!(global.video_rotation(), R0);
    assert_eq!(global.session.panel().output, Output::Speaker);
    let own = config.game_options.entry("game".into()).or_default();
    own.insert(OUTPUT_KEY.into(), "headphones".into());
    own.insert(ORIENTATION_KEY.into(), "auto".into());
    let mut local = launch(&config);
    assert_eq!(local.video_rotation(), R0);
    run_frame(local.core(), &Frame::default()).unwrap();
    assert_eq!(local.video_rotation(), R90);
    assert_eq!(local.session.panel().output, Output::Headphones);
    let mut core = start(&config, 0, 0, false, &[]).session().unwrap();
    assert_eq!(core.options().value(ORIENTATION_KEY), Some("auto"));
    assert_eq!(core.options().value(OUTPUT_KEY), Some("headphones"));
}

fn sample(input: &mut Input, session: &mut WswanSession, field: u64) -> u32 {
    input.observe_declared(&declared_devices(session.ports()));
    let cut = session.cut();
    input
        .latch(field, cut, [Some(KEYS_ID), None], |event| {
            session.push_event(event)
        })
        .unwrap();
    let held = session.ports().device_state(DevicePath::port(0)).unwrap();
    held.actions
}

#[test]
fn wswan_both_grips_map_held_directions_before_the_device_event() {
    use crate::input::{Button, SECOND_PAD_KEYS};

    let game = start(&Config::default(), 0, 0, false, &[0xb0, 2, 0xe6, 0x15]);
    let mut session = game.boot(None).unwrap().session;
    PAD.validate().unwrap();
    VERTICAL.validate().unwrap();
    CONSOLE.validate().unwrap();
    for (a, b) in PAD.controls.iter().zip(VERTICAL.controls) {
        assert_eq!((a.key, a.kind), (b.key, b.kind));
    }
    let buttons = [
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
        Button::A,
        Button::B,
        Button::Start,
    ];
    let controls = buttons
        .map(|button| Control::Gamepad(0, button))
        .into_iter()
        .chain(SECOND_PAD_KEYS.map(Control::Key));
    let horizontal = [4, 5, 6, 7, 8, 0, 3, 16, 17, 18, 19];
    let vertical = [19, 18, 16, 17, 8, 0, 3, 7, 6, 4, 5];
    let mut script = ScriptedInput::default();
    for (slot, control) in controls.enumerate() {
        let field = slot as u64 * 3;
        for (at, pressed) in [(field, true), (field + 2, false)] {
            script.push(at, ControlChange { control, pressed });
        }
    }
    let mut input = Input::for_layout(script, vec![], Layout::Declared);
    // Hold each source across a turn, then release it in the new grip.
    let turn = |session: &mut WswanSession, grip: &str| {
        session
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: ORIENTATION_KEY.into(),
                    value: grip.into(),
                },
            })
            .unwrap();
    };
    for (slot, (normal, turned)) in horizontal.into_iter().zip(vertical).enumerate() {
        let field = slot as u64 * 3;
        if slot != 0 {
            turn(&mut session, "horizontal");
        }
        let held = sample(&mut input, &mut session, field);
        assert_eq!(held, 1 << normal, "{slot}");
        if slot == 0 {
            run_frame(&mut session, &Frame::default()).unwrap();
        } else {
            turn(&mut session, "vertical");
        }
        let held = sample(&mut input, &mut session, field + 1);
        assert_eq!(held, 1 << turned, "{slot}");
        assert_eq!(sample(&mut input, &mut session, field + 2), 0);
    }
}

#[test]
fn wswan_an_explicit_binding_stays_on_its_printed_button_across_a_turn() {
    use crate::input::ProfileBindings;

    let game = start(&Config::default(), 0, 0, false, &[0xb0, 2, 0xe6, 0x15]);
    let mut session = game.boot(None).unwrap().session;
    let mut profiles = ProfileBindings::default();
    let row = "input.wswan-keys.0.x1";
    assert!(profiles.declared.read(row, r#"{"Key":20}"#));
    let mut script = ScriptedInput::default();
    for (field, pressed) in [(0, true), (2, false)] {
        let control = Control::Key(20);
        script.push(field, ControlChange { control, pressed });
    }
    let mut input = Input::for_layout(script, vec![], Layout::Declared);
    input.set_profiles(profiles);
    for (field, expected) in [(0, 1 << 4), (1, 1 << 4), (2, 0)] {
        assert_eq!(sample(&mut input, &mut session, field), expected);
        if field == 0 {
            run_frame(&mut session, &Frame::default()).unwrap();
            assert_eq!(session.orientation(), Orientation::Vertical);
        }
    }
}

#[test]
fn wswan_turn_preserves_trigger_hysteresis_while_remapping_held_defaults() {
    use crate::input::{Button, InputProvider, ProfileBindings, Triggers};

    struct Trigger(i16);

    impl InputProvider for Trigger {
        fn poll(&mut self, field: u64, change: &mut dyn FnMut(ControlChange)) {
            if field == 0 {
                change(ControlChange {
                    control: Control::Gamepad(0, Button::Down),
                    pressed: true,
                });
            }
            self.0 = match field {
                0 => 20_000, // Above the 50% press threshold.
                3 => 12_000, // Below the 40% release threshold.
                _ => 14_745, // Between them, so the previous level matters.
            };
        }

        fn triggers(&mut self) -> Triggers {
            let mut triggers = Triggers::default();
            triggers[0][1] = self.0;
            triggers
        }
    }

    let game = start(&Config::default(), 0, 0, false, &[0xb0, 2, 0xe6, 0x15]);
    let mut session = game.boot(None).unwrap().session;
    let mut profiles = ProfileBindings::default();
    let trigger = r#"{"source":{"Trigger":{"slot":0,"side":"Right"}},"dead_zone":0}"#;
    // A keeps its hint. X1 changes its hint but has an explicit binding.
    for row in ["input.wswan-keys.0.a", "input.wswan-keys.0.x1"] {
        assert!(profiles.declared.read(row, trigger));
    }
    let mut input = Input::for_layout(Trigger(0), vec![], Layout::Declared);
    input.set_profiles(profiles);
    let held = (1 << 8) | (1 << 4);
    let down = [1 << 5, 1 << 18]; // X3 upright, Y4 after a left turn.
    for field in [0, 1] {
        assert_eq!(sample(&mut input, &mut session, field), held | down[0]);
    }
    run_frame(&mut session, &Frame::default()).unwrap();
    assert_eq!(sample(&mut input, &mut session, 2), held | down[1]);
    for field in [3, 4] {
        assert_eq!(sample(&mut input, &mut session, field), down[1]);
    }
}
