// SPDX-License-Identifier: MPL-2.0
//! Session tests with a synthetic 8048 program and a one-slice EF glyph.

use top_core::odyssey2::{Cartridge, ConsoleModel, PlusKey, PlusModel, ef934x};
use top_host_api::{DevicePath, KeySet};

use super::*;

const BOARDS: [PlusModel; 2] = [PlusModel::VideopacG7400, PlusModel::Jopac];
const PATH: DevicePath = DevicePath::CONSOLE;

fn launch(model: PlusModel) -> VideopacPlusBoot {
    let mut program = vec![
        0x1c, // INC R4 counts resets
        0x23, 0xdf, 0x39, // select the EF9341
    ];
    for (address, value) in [
        (2, 0x41),
        (3, 0xa0), // display enabled, 50 Hz
        (2, 0x40),
        (3, 0x80), // write without moving the cursor
        (0, 2),
        (1, 1), // green, internal character 1 at (0,0)
    ] {
        program.extend([0xb8, address, 0x23, value, 0x90]); // MOVX @R0,A
    }
    program.extend([
        0x23, 0x0b, 0x3d, // P5 makes EF green bright
        0x23, 0x0e, 0x3f, // P7 makes 8245 black transparent
        0x23, 0xfb, 0x39, // enable the keyboard
    ]);
    let scan = u8::try_from(program.len()).unwrap();
    program.extend([
        0x23, 0xfe, 0x3a, 0x0a, 0xaf, // row 6 to R7
        0x23, 0xff, 0x3a, 0x0a, 0xae, // row 7 to R6
        0x04, scan,
    ]);
    let mut firmware = Box::new([0; FIRMWARE_LEN]);
    firmware[..program.len()].copy_from_slice(&program);
    let mut font = Box::new(ef934x::CharacterRom::EMPTY);
    font.0[ef934x::CHAR_HEIGHT] = 0x05;
    let cart = Cartridge::from_dump(vec![0; 2048])
        .unwrap()
        .with_pin_b(true);
    VideopacPlusBoot {
        model,
        firmware,
        characters: CharacterRom([0; CHARACTER_ROM_LEN]),
        ef_characters: font,
        port: Some(cart).into(),
    }
}

fn start(boot: VideopacPlusBoot) -> Odyssey2Session {
    Odyssey2Session::boot_plus(boot, NonZeroU64::MIN).unwrap()
}

fn hold(down: KeySet) -> HostEventKind {
    HostEventKind::Keys { path: PATH, down }
}

#[test]
fn running_model_matches_the_board_without_extending_the_base_launcher() {
    let launcher = model_option();
    assert_eq!(launcher.values.len(), 4);
    for (model, key, _) in crate::odyssey2::MODELS {
        let base = session(model);
        assert_eq!(base.value(ODYSSEY2_MODEL_KEY), Some(key));
        assert!(base.schema().contains(&launcher));
    }
    for (model, key) in BOARDS.into_iter().zip(["g7400", "jopac"]) {
        assert!(!launcher.values.iter().any(|value| value.key == key));
        let mut plus = start(launch(model));
        let option = plus
            .schema()
            .iter()
            .find(|option| option.key == ODYSSEY2_MODEL_KEY)
            .unwrap();
        assert!(option.takes_effect_on_load);
        assert!(option.values.iter().any(|value| value.key == key));
        assert_eq!(plus.value(ODYSSEY2_MODEL_KEY), Some(key));
        plus.reset(ResetKind::PowerOn).unwrap();
        assert_eq!(plus.value(ODYSSEY2_MODEL_KEY), Some(key));
    }
}

#[test]
fn plus_fields_use_the_supplied_font_and_model_clock() {
    for (model, pixels_per_second) in BOARDS.into_iter().zip([7_093_600_u64, 7_125_000]) {
        let mut session = start(launch(model));
        assert_eq!(
            session.system().machine().model(),
            ConsoleModel::Plus(model)
        );
        let info = session.av_info();
        let grid = session.system().machine().timebase();
        assert_eq!(
            session.ticks_per_second().get(),
            pixels_per_second * grid.half_dot()
        );
        assert_eq!(
            info.fps.numerator * 456 * 313,
            info.fps.denominator.get() * pixels_per_second
        );
        run(&mut session);
        let from = session.cut();
        let first = session.system().odyssey2_audio_position();
        let (size, picture, audio) = run(&mut session);
        assert_eq!(size, [365, 243]);
        let glyph = 15 * 365 + 15;
        assert_eq!(
            &picture[glyph - 1..glyph + 4],
            &[0, 0x0056_c469, 0, 0x0056_c469, 0]
        );
        assert_eq!(picture[glyph + 365], 0);
        let field = session.retained_picture().unwrap().field.unwrap();
        assert_eq!((field.start, field.end), (from, session.cut()));
        assert!(field.complete);
        assert!(
            session
                .capture
                .projected
                .iter()
                .all(|line| line.origin.domain == from.domain)
        );
        assert_eq!(audio.0, first);
        assert!(audio.1 > 0);
        assert_eq!(
            first + audio.1 as u64,
            session.system().odyssey2_audio_position()
        );
        assert!(session.digests().is_some());
    }
}

#[test]
fn plus_keyboard_extends_the_base_codes_and_rejects_unwired_contacts_atomically() {
    assert_eq!(PLUS_KEYBOARD.validate(), Ok(()));
    assert_eq!(PLUS_KEYBOARD.keys.len(), KEYBOARD.keys.len() + 12);
    for key in KEYBOARD.keys {
        assert!(PLUS_KEYBOARD.keys.contains(key));
    }
    let mut plus = start(launch(PlusModel::Jopac));
    let mut base = session(Model::VideopacG7000);
    assert_eq!(plus.keys(PATH), Some(&PLUS_KEYBOARD));
    assert_eq!(plus.keys(DevicePath::port(0)), None);
    for code in (49..=58).chain([63, 64]) {
        let down = KeySet::EMPTY.with(code);
        assert_eq!(event(&mut base, hold(down)), Err(EventError::Refused));
        event(&mut plus, hold(down)).unwrap();
        assert_eq!(plus.key_state(PATH), Some(down));
    }
    let before = plus.state_hash().unwrap();
    for code in [10, 11, 59, 60, 61, 62, 65] {
        let down = KeySet::EMPTY.with(48).with(Key::P.code()).with(code);
        assert_eq!(event(&mut plus, hold(down)), Err(EventError::Refused));
        assert_eq!(plus.state_hash().unwrap(), before);
    }
}

#[test]
fn plus_return_is_distinct_from_reset_and_legacy_events_release_extra_rows() {
    for model in BOARDS {
        let mut session = start(launch(model));
        run(&mut session);
        let chord = KeySet::EMPTY.with(64).with(56).with(63);
        event(&mut session, hold(chord)).unwrap();
        run(&mut session);
        // RETURN, plus ESC over SHIFT. All three are still held.
        assert_eq!(seen(&session), [0xee, 0x0f, 0, 1]);
        assert_eq!(session.key_state(PATH), Some(chord));
        let board = session.system().machine().plus_board().unwrap();
        assert!(board.pressed(PlusKey::Return));
        assert!(board.pressed(PlusKey::Shift));
        for _ in 0..2 {
            event(&mut session, hold(chord.without(63).with(48))).unwrap();
            run(&mut session);
            assert_eq!(seen(&session), [0xee, 0xef, 0, 2]);
        }
        event(&mut session, keys(&[Key::T], false)).unwrap();
        run(&mut session);
        assert_eq!(seen(&session), [0xfe, 0xff, 0, 2]);
        assert_eq!(
            session.key_state(PATH),
            Some(KeySet::EMPTY.with(Key::T.code()))
        );
    }
}

#[test]
fn plus_power_and_restore_preserve_the_launch_and_replay_the_same_field() {
    for model in BOARDS {
        let mut session = start(launch(model));
        let power = session.state_hash().unwrap();
        let down = KeySet::EMPTY.with(Key::A.code()).with(49).with(55).with(58);
        event(&mut session, hold(down)).unwrap();
        run(&mut session);
        let bytes = session.save_bytes(StateContext::File).unwrap();
        let picture = run(&mut session).1;
        let digests = session.digests().unwrap();
        let after = session.state_hash().unwrap();
        session.reset(ResetKind::PowerOn).unwrap();
        assert_eq!(session.state_hash().unwrap(), power);
        assert_eq!(session.key_state(PATH), Some(KeySet::EMPTY));
        assert!(session.retained_picture().is_none());
        session.load_bytes(StateContext::File, &bytes).unwrap();
        assert_eq!(session.key_state(PATH), Some(down));
        assert_eq!(run(&mut session).1, picture);
        assert_eq!(session.digests(), Some(digests));
        assert_eq!(session.state_hash().unwrap(), after);
    }
}

#[test]
fn plus_files_bind_the_board_both_generators_and_cartridge_pin_b() {
    let boot = launch(PlusModel::VideopacG7400);
    let bytes = start(boot.clone()).save_bytes(StateContext::File).unwrap();
    let assert_refused = |mut foreign: Odyssey2Session| {
        let before = foreign.state_hash().unwrap();
        assert!(foreign.load_bytes(StateContext::File, &bytes).is_err());
        assert_eq!(foreign.state_hash().unwrap(), before);
    };
    assert_refused(start(launch(PlusModel::Jopac)));
    assert_refused(session(Model::VideopacG7000));

    let mut other_font = boot.clone();
    other_font.ef_characters.0[0] = 1;
    assert_refused(start(other_font));

    let mut other_video = boot.clone();
    other_video.characters.0[0] = 1;
    assert_refused(start(other_video));

    let mut other_pin = boot;
    let cart = other_pin.port.cartridge.take().unwrap();
    other_pin.port.cartridge = Some(cart.with_pin_b(false));
    assert_refused(start(other_pin));
}
