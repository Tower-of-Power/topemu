// SPDX-License-Identifier: MPL-2.0
//! From the host input latch to the port reads of a synthetic SM85 program.
//! The pin assignments and grid are single-source (MAME), as specified in
//! `crates/top-gamecom/src/input.rs:11-45` (U-4445, U-4446).

use top_core::gamecom::STYLUS_DOWN;
use top_gfx::{Rect, Rotation, Scaling, gun_aim, viewport};
use top_host_api::{DevicePath, HostEventKind, PointerInput, StateContext, StateSource, wire};
use top_session::GamecomMovie;

use super::{Console, GamecomPalette, Model, RUNTIME, RuntimeSession, open, tests::media};
use crate::{
    input::{
        Button, Control, ControlChange, Input, InputProvider, Layout, ProfileBindings,
        ScriptedInput, declared_devices,
    },
    session::save_file,
    tool::{Frame, run_frame},
};

/// Read all thirteen touch columns, the main keys and the idle keys in a
/// loop. Each pair at E000h records P0 and P1 under one selection.
fn scanner(model: Model) -> Console {
    let mut images = media();
    let set = |file, value| [0x58, value, file];
    let mut code = Vec::new();
    code.extend(set(0x21, 0xa8)); // P12..P17 outputs, P10 and P11 inputs.
    code.extend(set(0x22, 0xaa)); // All of P2 outputs.
    for group in 0..15_u8 {
        let select = if group == 14 {
            u16::MAX
        } else {
            !(1_u16 << (group + 2))
        };
        let [p1, p2] = select.to_le_bytes();
        code.extend(set(0x15, p1));
        code.extend(set(0x16, p2));
        for offset in 0..2 {
            code.extend([0x48, 0x14 + offset, 1]); // MOV R1, P0 or P1
            code.extend([0x39, 0x88, 0xe0, group * 2 + offset]); // MOV @address, R1
        }
    }
    code.extend([0x98, 0x10, 0x26]); // JMP T to the first selection.
    images.internal_rom[0x20..][..code.len()].copy_from_slice(&code);
    let mut console = open(model, images, GamecomPalette::Grey, None).unwrap();
    // Let the oscillator start before supplying the first sample.
    for _ in 0..2 {
        run_frame(console.core(), &Frame::default()).unwrap();
    }
    console
}

struct Host {
    keys: ScriptedInput,
    pen: std::vec::IntoIter<Option<PointerInput>>,
}

impl InputProvider for Host {
    fn poll(&mut self, field: u64, change: &mut dyn FnMut(ControlChange)) {
        self.keys.poll(field, change);
    }

    fn gun(&mut self) -> Option<PointerInput> {
        self.pen.next().expect("one pointer sample per field")
    }
}

fn host(keys: ScriptedInput, pen: Vec<Option<PointerInput>>) -> Input {
    let provider = Host {
        keys,
        pen: pen.into_iter(),
    };
    Input::for_layout(provider, Vec::new(), Layout::Declared).declares(RUNTIME.declares())
}

fn hold(keys: &mut ScriptedInput, control: Control, from: u64, until: u64) {
    for (field, pressed) in [(from, true), (until, false)] {
        keys.push(field, ControlChange { control, pressed });
    }
}

/// The ten active-low returns, expressed as the contacts pulled low.
fn scan(console: &mut Console, input: &mut Input, field: u64) -> [u16; 15] {
    let cut = console.cut();
    let ports = [console.port_one_device(), None];
    input.observe_declared(&declared_devices(console.core().ports()));
    let mut pointers = 0;
    input
        .latch(field, cut, ports, |event| {
            assert_eq!(event.at, Some(cut));
            match event.kind {
                HostEventKind::Device { .. } => assert_eq!(pointers, 0),
                HostEventKind::Gun { .. } => pointers += 1,
                _ => panic!("unexpected event {event:?}"),
            }
            let mut bytes = Vec::new();
            wire::encode_event(&event, &mut bytes);
            let mut rest = bytes.as_slice();
            let decoded = wire::decode_event(&mut rest).unwrap();
            assert!(rest.is_empty());
            assert_eq!(decoded, event);
            console.core().push_event(decoded)
        })
        .unwrap();
    assert_eq!(pointers, 1);
    run_frame(console.core(), &Frame::default()).unwrap();
    let ram = console.session.extended_ram();
    std::array::from_fn(|i| !u16::from_le_bytes([ram[2 * i], ram[2 * i + 1]]) & 0x03ff)
}

fn touch(console: &Console, image: Rect, point: [f64; 2]) -> PointerInput {
    let geometry = console.software_gun_geometry().unwrap();
    PointerInput {
        buttons: STYLUS_DOWN,
        ..gun_aim(point, image, Rotation::R0, geometry)
    }
}

#[test]
fn gamecom_scaled_stylus_reaches_every_matrix_cell_on_both_models() {
    for model in [Model::Original, Model::PocketPro] {
        let mut console = scanner(model);
        let aspect = console.core().av_info().aspect;
        let image = viewport([960, 480], aspect, Rotation::R0, Scaling::Fit);
        // The picture starts at (180, 0) and each guest pixel covers 3 x 3.
        let mut pen = Vec::new();
        for row in 0..10 {
            for col in 0..13 {
                let point = [180.0 + f64::from(col * 48), f64::from(row * 48)];
                pen.push(Some(touch(&console, image, point)));
            }
        }
        let mut input = host(ScriptedInput::default(), pen);
        for cell in 0..130_usize {
            let mut expected = [0; 15];
            expected[cell % 13] = 1 << (cell / 13);
            let actual = scan(&mut console, &mut input, u64::try_from(cell).unwrap());
            assert_eq!(actual, expected, "{model:?} cell {cell}");
        }
    }
}

#[test]
fn gamecom_keyboard_and_pad_drive_the_same_twelve_physical_keys() {
    let mut console = scanner(Model::Original);
    let mut keys = ScriptedInput::default();
    let mut expected = Vec::new();
    // In return-line order, including D and Power with every select high.
    for (button, usage, group, mask) in [
        (Button::Up, 0x52, 13_usize, 1_u16),
        (Button::Down, 0x51, 13, 2),
        (Button::Left, 0x50, 13, 4),
        (Button::Right, 0x4f, 13, 8),
        (Button::Select, 0x15, 13, 16),
        (Button::Start, 0x28, 13, 32),
        (Button::L, 0x14, 13, 64),
        (Button::A, 0x07, 13, 128),
        (Button::B, 0x16, 13, 256),
        (Button::X, 0x1a, 13, 512),
        (Button::R, 0x08, 14, 1),
        (Button::Y, 0x04, 14, 2),
    ] {
        for control in [Control::Gamepad(0, button), Control::Key(usage)] {
            let field = u64::try_from(expected.len()).unwrap();
            hold(&mut keys, control, field, field + 1);
            let mut lines = [0; 15];
            lines[group] = mask;
            expected.push(lines);
        }
    }
    expected.push([0; 15]);
    let mut input = host(keys, vec![None; expected.len()]);
    for (field, lines) in (0..).zip(expected) {
        let actual = scan(&mut console, &mut input, field);
        assert_eq!(actual, lines, "field {field}");
    }
}

#[test]
fn gamecom_rewind_and_load_restore_contacts_until_the_next_poll() {
    let mut console = scanner(Model::Original);
    assert!(console.session.configure_rewind(1 << 22, 4));
    let mut keys = ScriptedInput::default();
    hold(&mut keys, Control::Gamepad(0, Button::A), 0, 1);
    let down = PointerInput {
        x: 191,
        y: 145,
        offscreen: false,
        buttons: STYLUS_DOWN,
    };
    let mut input = host(keys, vec![Some(down), None, None, None]);
    let mut held = [0; 15];
    held[11] = 1 << 9;
    held[13] = 1 << 7;
    assert_eq!(scan(&mut console, &mut input, 0), held);
    let saved = save_file(console.core()).unwrap();
    console.session.capture_rewind().unwrap();
    assert_eq!(scan(&mut console, &mut input, 1), [0; 15]);
    let released = save_file(console.core()).unwrap();
    console.session.rewind(1).unwrap();
    for load in [false, true] {
        if load {
            console
                .core()
                .load_state(StateContext::File, StateSource::Bytes(&saved))
                .unwrap();
        }
        assert_eq!(save_file(console.core()).unwrap(), saved);
        let state = console.core().ports().device_state(DevicePath::port(0));
        assert_eq!(state.unwrap().actions, 1 << 8);
        // The previous host sample was already a release on this field.
        // Loading must allow the latch to publish it again.
        input.loaded();
        assert_eq!(scan(&mut console, &mut input, 1), [0; 15]);
        assert_eq!(save_file(console.core()).unwrap(), released);
    }
}

#[test]
fn gamecom_drag_lift_and_remapped_keys_replay_across_window_sizes() {
    let record = |scale: u32| {
        let mut console = scanner(Model::PocketPro);
        let image = Rect {
            x: 25,
            y: 30,
            width: 200 * scale,
            height: 160 * scale,
        };
        let press = |x: i32, y: i32| {
            let point = [
                25.0 + f64::from(x) * f64::from(scale),
                30.0 + f64::from(y) * f64::from(scale),
            ];
            touch(&console, image, point)
        };
        let corner = press(199, 159);
        let pen = vec![
            Some(press(95, 127)),
            Some(press(96, 128)),
            Some(press(-1, 0)),
            Some(press(200, 159)),
            Some(press(199, 160)),
            Some(corner),
            Some(PointerInput {
                buttons: 2,
                ..corner
            }),
            Some(corner),
            None,
        ];
        let mut keys = ScriptedInput::default();
        for control in [Control::Key(0x2c), Control::Gamepad(0, Button::Y)] {
            hold(&mut keys, control, 0, 7);
        }
        let mut input = host(keys, pen);
        let mut profiles = ProfileBindings::default();
        assert!(profiles.declared.read("input.gamecom.0.c", r#"{"Key":44}"#));
        input.set_profiles(profiles);
        console.session.begin_movie().unwrap();
        for field in 0..9 {
            let mut expected = [0; 15];
            if field < 7 {
                expected[13] = 512; // C
                expected[14] = 2; // D
            }
            match field {
                0 => expected[5] = 1 << 7,
                1 => expected[6] = 1 << 8,
                5 | 7 => expected[12] = 1 << 9,
                _ => {}
            }
            let actual = scan(&mut console, &mut input, field);
            assert_eq!(actual, expected, "field {field}");
        }
        let movie = console.session.finish_movie().unwrap().encode().unwrap();
        (movie, save_file(console.core()).unwrap())
    };
    let (movie, state) = record(1);
    let (large_movie, large_state) = record(4);
    assert_eq!(large_movie, movie);
    assert_eq!(large_state, state);
    let mut player = scanner(Model::PocketPro);
    player
        .session
        .play_movie(GamecomMovie::decode(&movie).unwrap().into())
        .unwrap();
    for _ in 0..9 {
        run_frame(player.core(), &Frame::default()).unwrap();
    }
    assert!(player.session.movie_finished());
    assert_eq!(save_file(player.core()).unwrap(), state);
}
