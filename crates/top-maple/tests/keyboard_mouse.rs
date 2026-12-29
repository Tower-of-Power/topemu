// SPDX-License-Identifier: MPL-2.0
//! Protocol-level Dreamcast Maple Keyboard (`FT6`, `MPL-09`) and Mouse (`FT9`,
//! `MPL-10`): device info, condition payloads, 6-key rollover, relative mouse
//! accumulation/clamping/reset-on-read, active-low buttons, error replies,
//! reset/kill lifecycle, and `top-state` snapshot round-trip + corruption
//! rejection.

use top_maple::device::{Device, Reply};
use top_maple::frame::{Command, MAX_PAYLOAD_WORDS};
use top_maple::function::FunctionSet;
use top_maple::keyboard::{
    self, DEFINITION_LEDS_FLAG, KEY_A, KEY_NONE, KEY_ROLLOVER, Keyboard, Layout, Leds, Modifiers,
};
use top_maple::mouse::{self, Buttons, DEFINITION as MOUSE_DEFINITION, Mouse, NEUTRAL_AXIS};
use top_state::{Pod, StateError};

fn ft6() -> u32 {
    FunctionSet::KEYBOARD.to_wire()
}

fn ft9() -> u32 {
    FunctionSet::MOUSE.to_wire()
}

fn ask<D: Device>(dev: &mut D, command: Command, payload: &[u32]) -> (Command, Vec<u32>) {
    let mut out = [0u32; MAX_PAYLOAD_WORDS];
    let reply = dev.request(command.to_byte(), payload, &mut out);
    (reply.command, out[..usize::from(reply.words)].to_vec())
}

fn words_to_bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

fn running_keyboard(layout: Layout) -> Keyboard {
    let mut kb = Keyboard::new(layout);
    let (cmd, _) = ask(&mut kb, Command::DeviceRequest, &[]);
    assert_eq!(cmd, Command::DeviceStatus);
    kb
}

fn running_mouse() -> Mouse {
    let mut mouse = Mouse::power_on();
    let (cmd, _) = ask(&mut mouse, Command::DeviceRequest, &[]);
    assert_eq!(cmd, Command::DeviceStatus);
    mouse
}

fn encode_pod<T: Pod>(value: &T) -> Vec<u8> {
    struct Buf(Vec<u8>);
    impl top_state::Put for Buf {
        fn put(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
    }
    let mut buf = Buf(Vec::new());
    value.put_file(&mut buf);
    assert_eq!(buf.0.len(), T::FILE_LEN);
    buf.0
}

fn decode_pod<T: Pod + Default>(bytes: &[u8]) -> Result<T, StateError> {
    let mut value = T::default();
    let mut cursor = bytes;
    value.get_file(&mut cursor)?;
    assert!(cursor.is_empty());
    Ok(value)
}

fn field_value_offset<T: Pod>(id: u16) -> usize {
    let mut offset = 0;
    for field in T::FIELDS {
        if field.id == id {
            return offset + 7;
        }
        offset += 7 + field.len;
    }
    panic!("missing State field id {id}");
}

#[test]
fn keyboard_device_status_all_status_and_layouts() {
    let mut kb = Keyboard::power_on();
    assert_eq!(kb.layout(), Layout::Us);
    let (cmd, words) = ask(&mut kb, Command::DeviceRequest, &[]);
    assert_eq!(cmd, Command::DeviceStatus);
    assert_eq!(words.len(), 28);
    let bytes = words_to_bytes(&words);
    assert_eq!(bytes[..4], [0x00, 0x00, 0x00, 0x40]);
    assert_eq!(bytes[4..8], [0x02, 0x05, 0x00, DEFINITION_LEDS_FLAG]);
    assert!(bytes[8..16].iter().all(|&b| b == 0));
    assert_eq!(bytes[16..18], [0xFF, 0x00]);
    assert_eq!(&bytes[18..48], b"Dreamcast Keyboard            ");
    assert!(
        bytes[48..108].starts_with(b"Produced By or Under License From SEGA ENTERPRISES,LTD. ")
    );
    assert_eq!(bytes[108..110], keyboard::STANDBY_CURRENT.to_le_bytes());
    assert_eq!(bytes[110..112], keyboard::MAXIMUM_CURRENT.to_le_bytes());

    let (all_cmd, all_words) = ask(&mut kb, Command::AllStatusRequest, &[]);
    assert_eq!(all_cmd, Command::DeviceAllStatus);
    assert_eq!(all_words.len(), 48);
    let all_bytes = words_to_bytes(&all_words);
    assert_eq!(all_bytes[..112], bytes[..]);
    assert!(all_bytes[112..192].iter().all(|&b| b == b' '));

    for (layout, code, count_code) in [
        (Layout::Japan, 1u8, 2u8),
        (Layout::Us, 2, 5),
        (Layout::Uk, 3, 6),
        (Layout::Germany, 4, 6),
        (Layout::France, 5, 6),
        (Layout::Italy, 6, 6),
        (Layout::Spain, 7, 6),
    ] {
        assert_eq!(Layout::from_code(code), Some(layout));
        kb.set_layout(layout);
        let (_, w) = ask(&mut kb, Command::DeviceRequest, &[]);
        let b = words_to_bytes(&w);
        assert_eq!(b[4..8], [code, count_code, 0x00, DEFINITION_LEDS_FLAG]);
    }
    assert_eq!(Layout::from_code(0), None);
    assert_eq!(Layout::from_code(8), None);
}

#[test]
fn keyboard_condition_modifiers_leds_and_rollover() {
    let mut kb = running_keyboard(Layout::Us);
    let (cmd, words) = ask(&mut kb, Command::GetCondition, &[ft6()]);
    assert_eq!(cmd, Command::DataTransfer);
    assert_eq!(words.len(), 3);
    assert_eq!(
        words_to_bytes(&words),
        [0, 0, 0, 0x40, 0, 0, 0, 0, 0, 0, 0, 0]
    );

    // Modifiers, LEDs (reserved bits 3..=4 masked clear), and keys in ascending order.
    kb.set_modifiers(Modifiers::L_CTRL | Modifiers::R_SHIFT | Modifiers::L_S1);
    kb.set_leds(Leds::NUM_LOCK | Leds::CAPS_LOCK | Leds::KANA | Leds::RESERVED_MASK);
    assert_eq!(kb.leds(), Leds::NUM_LOCK | Leds::CAPS_LOCK | Leds::KANA);
    kb.press_key(KEY_A + 2);
    kb.press_key(KEY_A);
    kb.press_key(KEY_NONE);
    kb.press_key(KEY_ROLLOVER);
    kb.press_key(KEY_A); // Duplicate does not consume a second slot.
    assert_eq!(kb.pressed_count(), 2);
    assert!(kb.is_key_pressed(KEY_A));
    assert!(!kb.is_key_pressed(KEY_NONE));
    assert!(!kb.is_key_pressed(KEY_ROLLOVER));

    let (_, words) = ask(&mut kb, Command::GetCondition, &[ft6()]);
    let bytes = words_to_bytes(&words);
    assert_eq!(bytes[..4], [0, 0, 0, 0x40]);
    assert_eq!(
        bytes[4..12],
        [
            Modifiers::L_CTRL | Modifiers::R_SHIFT | Modifiers::L_S1,
            Leds::NUM_LOCK | Leds::CAPS_LOCK | Leds::KANA,
            KEY_A,
            KEY_A + 2,
            KEY_NONE,
            KEY_NONE,
            KEY_NONE,
            KEY_NONE,
        ]
    );

    // Exactly 6 simultaneous keys report normally without rollover.
    let six = [0x04, 0x05, 0x06, 0x07, 0x08, 0x09];
    kb.set_keys(&six);
    assert_eq!(kb.condition().keys, six);

    // Adding a 7th key fills all six slots with KEY_ROLLOVER (0x01).
    kb.press_key(0x0A);
    assert_eq!(kb.pressed_count(), 7);
    let (_, words) = ask(&mut kb, Command::GetCondition, &[ft6()]);
    assert_eq!(words_to_bytes(&words)[6..12], [KEY_ROLLOVER; 6]);

    // Releasing one key drops back to 6 keys and exits rollover cleanly.
    kb.release_key(0x06);
    assert_eq!(kb.pressed_count(), 6);
    let (_, words) = ask(&mut kb, Command::GetCondition, &[ft6()]);
    assert_eq!(
        words_to_bytes(&words)[6..12],
        [0x04, 0x05, 0x07, 0x08, 0x09, 0x0A]
    );
}

#[test]
fn keyboard_errors_and_lifecycle() {
    let mut kb = Keyboard::new(Layout::Germany);
    for cmd in [
        Command::AllStatusRequest,
        Command::DeviceReset,
        Command::DeviceKill,
        Command::GetCondition,
    ] {
        assert_eq!(ask(&mut kb, cmd, &[ft6()]).0, Command::NoResponse);
    }

    assert_eq!(
        ask(&mut kb, Command::DeviceRequest, &[0]).0,
        Command::RequestResend
    );
    assert!(!kb.is_running());

    assert_eq!(
        ask(&mut kb, Command::DeviceRequest, &[]).0,
        Command::DeviceStatus
    );
    assert!(kb.is_running());

    let mut out = [0u32; MAX_PAYLOAD_WORDS];
    assert_eq!(
        kb.request(Command::GetCondition.to_byte(), &[ft9()], &mut out),
        Reply::UNSUPPORTED
    );
    assert_eq!(
        kb.request(Command::GetCondition.to_byte(), &[], &mut out),
        Reply::RESEND
    );
    assert_eq!(
        kb.request(Command::GetCondition.to_byte(), &[ft6(), 0], &mut out),
        Reply::RESEND
    );
    assert_eq!(
        kb.request(Command::AllStatusRequest.to_byte(), &[0], &mut out),
        Reply::RESEND
    );
    for raw in [0u8, 10, 11, 12, 13, 14, 0x55] {
        assert_eq!(kb.request(raw, &[ft6()], &mut out), Reply::UNKNOWN);
    }

    // DeviceReset clears keys/modifiers/LEDs while preserving layout.
    kb.set_modifiers(Modifiers::L_ALT);
    kb.set_leds(Leds::SCROLL_LOCK);
    kb.press_key(KEY_A);
    assert_eq!(
        ask(&mut kb, Command::DeviceReset, &[]).0,
        Command::DeviceReply
    );
    assert!(!kb.is_running());
    assert_eq!(kb.layout(), Layout::Germany);
    assert_eq!(kb.modifiers(), 0);
    assert_eq!(kb.leds(), 0);
    assert_eq!(kb.pressed_count(), 0);
    assert_eq!(
        ask(&mut kb, Command::GetCondition, &[ft6()]).0,
        Command::NoResponse
    );

    // DeviceKill silences even DeviceRequest until port_reset.
    assert_eq!(
        ask(&mut kb, Command::DeviceRequest, &[]).0,
        Command::DeviceStatus
    );
    kb.press_key(KEY_A);
    assert_eq!(
        ask(&mut kb, Command::DeviceKill, &[]).0,
        Command::DeviceReply
    );
    assert_eq!(kb.pressed_count(), 0);
    for cmd in [
        Command::DeviceRequest,
        Command::DeviceReset,
        Command::GetCondition,
    ] {
        assert_eq!(ask(&mut kb, cmd, &[ft6()]).0, Command::NoResponse);
    }
    kb.port_reset();
    assert_eq!(kb.layout(), Layout::Germany);
    assert_eq!(
        ask(&mut kb, Command::DeviceRequest, &[]).0,
        Command::DeviceStatus
    );
}

#[test]
fn keyboard_state_snapshot_round_trip_and_corruption_rejection() {
    let mut kb = running_keyboard(Layout::France);
    kb.set_modifiers(Modifiers::R_ALT | Modifiers::R_S2);
    kb.set_leds(Leds::CAPS_LOCK | Leds::POWER);
    kb.set_keys(&[0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A]);

    let encoded = encode_pod(kb.state());
    let decoded: keyboard::State = decode_pod(&encoded).expect("valid keyboard state must decode");
    assert_eq!(decoded, *kb.state());
    let restored = Keyboard::from_state(&decoded).expect("valid keyboard state must restore");
    assert_eq!(restored, kb);
    assert_eq!(restored.condition().keys, [KEY_ROLLOVER; 6]);

    // Corrupting reserved LED bit 3 must fail validation.
    let mut bad_leds = encoded.clone();
    bad_leds[field_value_offset::<keyboard::State>(4)] |= 0x08;
    let state: keyboard::State = decode_pod(&bad_leds).expect("u8 stays in wire range");
    assert_eq!(Keyboard::from_state(&state), Err(StateError::InvalidScalar));

    // Corrupting bitmap bit 0 (KEY_NONE) must fail validation.
    let mut bad_bitmap = encoded;
    bad_bitmap[field_value_offset::<keyboard::State>(5)] |= 0x01;
    let state: keyboard::State = decode_pod(&bad_bitmap).expect("bitmap stays in wire range");
    assert_eq!(Keyboard::from_state(&state), Err(StateError::InvalidScalar));
}

#[test]
fn mouse_device_status_and_condition_layout() {
    assert_eq!(FunctionSet::MOUSE, FunctionSet::POINTING);
    let mut mouse = Mouse::power_on();
    let (cmd, words) = ask(&mut mouse, Command::DeviceRequest, &[]);
    assert_eq!(cmd, Command::DeviceStatus);
    assert_eq!(words.len(), 28);
    let bytes = words_to_bytes(&words);
    assert_eq!(bytes[..4], [0x00, 0x00, 0x02, 0x00]);
    assert_eq!(bytes[4..8], MOUSE_DEFINITION.to_be_bytes());
    assert!(bytes[8..16].iter().all(|&b| b == 0));
    assert_eq!(bytes[16..18], [0xFF, 0x00]);
    assert_eq!(&bytes[18..48], b"Dreamcast Mouse               ");
    assert!(
        bytes[48..108].starts_with(b"Produced By or Under License From SEGA ENTERPRISES,LTD. ")
    );
    assert_eq!(bytes[108..110], mouse::STANDBY_CURRENT.to_le_bytes());
    assert_eq!(bytes[110..112], mouse::MAXIMUM_CURRENT.to_le_bytes());

    // Idle condition: 6 words (F + 20 bytes), buttons 0xFF, all 8 axes at 0x0200.
    let (cmd, words) = ask(&mut mouse, Command::GetCondition, &[ft9()]);
    assert_eq!(cmd, Command::DataTransfer);
    assert_eq!(words.len(), 6);
    let bytes = words_to_bytes(&words);
    assert_eq!(bytes.len(), 24);
    assert_eq!(bytes[..4], [0x00, 0x00, 0x02, 0x00]);
    assert_eq!(bytes[4..8], [0xFF, 0x00, 0x00, 0x00]);
    for chunk in bytes[8..24].chunks_exact(2) {
        assert_eq!(u16::from_le_bytes([chunk[0], chunk[1]]), NEUTRAL_AXIS);
    }
}

#[test]
fn mouse_buttons_accumulation_clamping_and_reset_on_read() {
    let mut mouse = running_mouse();
    mouse.set_button(Buttons::A, true);
    mouse.set_button(Buttons::START, true);
    assert_eq!(mouse.buttons(), 0xFF & !(Buttons::A | Buttons::START));
    assert!(Buttons(mouse.buttons()).is_pressed(Buttons::A));
    assert!(!Buttons(mouse.buttons()).is_pressed(Buttons::B));
    mouse.set_buttons(0x00); // Upper unused bits 4..=7 forced high.
    assert_eq!(mouse.buttons(), 0xF0);
    mouse.set_buttons(0xFF & !(Buttons::B | Buttons::C));

    // Accumulate deltas across multiple calls before reading.
    mouse.add_motion(1, -1, 5);
    mouse.add_motion(10, -20, -2);
    assert_eq!(mouse.pending_deltas(), (11, -21, 3));

    // Failed GetCondition must NOT clear pending deltas.
    let mut out = [0u32; MAX_PAYLOAD_WORDS];
    assert_eq!(
        mouse.request(Command::GetCondition.to_byte(), &[ft6()], &mut out),
        Reply::UNSUPPORTED
    );
    assert_eq!(
        mouse.request(Command::GetCondition.to_byte(), &[ft9(), 0], &mut out),
        Reply::RESEND
    );
    assert_eq!(mouse.pending_deltas(), (11, -21, 3));

    let (cmd, words) = ask(&mut mouse, Command::GetCondition, &[ft9()]);
    assert_eq!(cmd, Command::DataTransfer);
    let bytes = words_to_bytes(&words);
    assert_eq!(bytes[4], 0xFF & !(Buttons::B | Buttons::C));
    assert_eq!(bytes[5..8], [0, 0, 0]);
    assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]), NEUTRAL_AXIS + 11);
    assert_eq!(
        u16::from_le_bytes([bytes[10], bytes[11]]),
        NEUTRAL_AXIS - 21
    );
    assert_eq!(u16::from_le_bytes([bytes[12], bytes[13]]), NEUTRAL_AXIS + 3);
    for chunk in bytes[14..24].chunks_exact(2) {
        assert_eq!(u16::from_le_bytes([chunk[0], chunk[1]]), NEUTRAL_AXIS);
    }

    // Relative deltas are cleared upon read; buttons stay held.
    assert_eq!(mouse.pending_deltas(), (0, 0, 0));
    assert_eq!(mouse.buttons(), 0xFF & !(Buttons::B | Buttons::C));

    // +1 encodes as LE bytes [0x01, 0x02] per Maple spec.
    mouse.add_motion(1, 0, 0);
    let (_, words) = ask(&mut mouse, Command::GetCondition, &[ft9()]);
    let bytes = words_to_bytes(&words);
    assert_eq!(bytes[8..10], [0x01, 0x02]);

    // Clamping to 10-bit range 0x000..=0x3FF (-512..=511).
    mouse.add_motion(1000, -1000, 9999);
    let (_, words) = ask(&mut mouse, Command::GetCondition, &[ft9()]);
    let bytes = words_to_bytes(&words);
    assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]), 0x03FF);
    assert_eq!(u16::from_le_bytes([bytes[10], bytes[11]]), 0x0000);
    assert_eq!(u16::from_le_bytes([bytes[12], bytes[13]]), 0x03FF);
}

#[test]
fn mouse_errors_and_lifecycle() {
    let mut mouse = Mouse::power_on();
    for cmd in [
        Command::DeviceReset,
        Command::DeviceKill,
        Command::GetCondition,
    ] {
        assert_eq!(ask(&mut mouse, cmd, &[ft9()]).0, Command::NoResponse);
    }
    assert_eq!(
        ask(&mut mouse, Command::DeviceRequest, &[0]).0,
        Command::RequestResend
    );
    assert!(!mouse.is_running());

    assert_eq!(
        ask(&mut mouse, Command::DeviceRequest, &[]).0,
        Command::DeviceStatus
    );
    assert!(mouse.is_running());

    let mut out = [0u32; MAX_PAYLOAD_WORDS];
    assert_eq!(
        mouse.request(Command::GetCondition.to_byte(), &[], &mut out),
        Reply::RESEND
    );
    assert_eq!(
        mouse.request(Command::GetCondition.to_byte(), &[ft6()], &mut out),
        Reply::UNSUPPORTED
    );
    for cmd in [
        Command::AllStatusRequest,
        Command::GetMediaInfo,
        Command::BlockRead,
        Command::BlockWrite,
        Command::GetLastError,
        Command::SetCondition,
    ] {
        assert_eq!(
            mouse.request(cmd.to_byte(), &[ft9()], &mut out),
            Reply::UNKNOWN
        );
    }

    // DeviceReset clears buttons and pending deltas and waits for DeviceRequest.
    mouse.set_button(Buttons::A, true);
    mouse.add_motion(42, -13, 2);
    assert_eq!(
        ask(&mut mouse, Command::DeviceReset, &[]).0,
        Command::DeviceReply
    );
    assert!(!mouse.is_running());
    assert_eq!(mouse.buttons(), Buttons::IDLE.0);
    assert_eq!(mouse.pending_deltas(), (0, 0, 0));
    assert_eq!(
        ask(&mut mouse, Command::GetCondition, &[ft9()]).0,
        Command::NoResponse
    );

    // DeviceKill clears state, ignores motion, and silences until port_reset.
    assert_eq!(
        ask(&mut mouse, Command::DeviceRequest, &[]).0,
        Command::DeviceStatus
    );
    mouse.set_button(Buttons::B, true);
    mouse.add_motion(5, 5, 1);
    assert_eq!(
        ask(&mut mouse, Command::DeviceKill, &[]).0,
        Command::DeviceReply
    );
    assert_eq!(mouse.buttons(), Buttons::IDLE.0);
    assert_eq!(mouse.pending_deltas(), (0, 0, 0));
    mouse.add_motion(10, 10, 10);
    assert_eq!(mouse.pending_deltas(), (0, 0, 0));
    for cmd in [
        Command::DeviceRequest,
        Command::DeviceReset,
        Command::GetCondition,
    ] {
        assert_eq!(ask(&mut mouse, cmd, &[ft9()]).0, Command::NoResponse);
    }
    mouse.port_reset();
    assert_eq!(
        ask(&mut mouse, Command::DeviceRequest, &[]).0,
        Command::DeviceStatus
    );
}

#[test]
fn mouse_state_snapshot_round_trip_and_corruption_rejection() {
    let mut mouse = running_mouse();
    mouse.set_button(Buttons::A, true);
    mouse.add_motion(123, -45, 7);

    let encoded = encode_pod(&mouse.state());
    let decoded: mouse::State = decode_pod(&encoded).expect("valid mouse state must decode");
    assert_eq!(decoded, mouse.state());
    let restored = Mouse::from_state(decoded).expect("valid mouse state must restore");
    assert_eq!(restored, mouse);
    assert_eq!(restored.pending_deltas(), (123, -45, 7));

    // Corrupting upper active-low button bit 7 low must fail validation.
    let mut bad_buttons = encoded.clone();
    bad_buttons[field_value_offset::<mouse::State>(2)] &= !0x80;
    let state: mouse::State = decode_pod(&bad_buttons).expect("u8 stays in wire range");
    assert_eq!(Mouse::from_state(state), Err(StateError::InvalidScalar));

    // Corrupting mode to Killed while pending deltas are non-zero must fail validation.
    let mut bad_mode = encoded;
    bad_mode[field_value_offset::<mouse::State>(1)] = 2;
    let state: mouse::State = decode_pod(&bad_mode).expect("enum stays in wire range");
    assert_eq!(Mouse::from_state(state), Err(StateError::InvalidScalar));
}
