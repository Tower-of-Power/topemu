// SPDX-License-Identifier: MPL-2.0
use std::sync::{Arc, Mutex};

use top_host_api::controls::{ControlKind, ControlSpec, DeviceControls, Hint, Rest, Side};
use top_host_api::keys::{Cap, KeySize, KeySpec, admit_keys};
use top_host_api::{ControlError, PortDevice, PortSet};

use super::super::super::{Button, InputProvider, Layout, ProfileBindings};
use super::super::declared_devices;
use super::*;

const fn cap(code: u8) -> Cap {
    Cap::Key {
        mark: "x",
        code,
        width: 4,
    }
}

const fn key(code: u8, name: &'static str, usage: [u16; 2], quick: bool) -> KeySpec {
    KeySpec {
        code,
        key: name,
        label: name,
        usage,
        hint: Hint::None,
        quick,
        modifier: false,
    }
}

/// Host keys of the tests, as usages.
const ONE: u16 = 0x1e;
const TWO: u16 = 0x1f;
const PAD_ONE: u16 = 0x59;
const PAD_TWO: u16 = 0x5a;
const A: u16 = 4;
const B: u16 = 5;
const LEFT_SHIFT: u16 = 0xe1;

const PAD: DeviceKeys = DeviceKeys {
    key: "pad",
    size: KeySize::Pad,
    rows: &[&[cap(1), cap(2), cap(200)]],
    keys: &[
        key(1, "digit-1", [ONE, PAD_ONE], true),
        key(2, "digit-2", [TWO, PAD_TWO], true),
        KeySpec {
            hint: Hint::Pad(10),
            ..key(200, "star", [0, 0], true)
        },
    ],
    characters: &[],
    serial: false,
    tap: 3,
};

/// A whole keyboard with one key that games ask for.
const WIDE: DeviceKeys = DeviceKeys {
    key: "wide",
    size: KeySize::Wide,
    rows: &[&[cap(9), cap(1), cap(64)]],
    keys: &[
        KeySpec {
            modifier: true,
            ..key(9, "shift", [LEFT_SHIFT, 0], false)
        },
        key(1, "digit-1", [ONE, PAD_ONE], true),
        key(64, "a", [A, 0], false),
    ],
    characters: &[],
    serial: false,
    tap: 1,
};

const SERIAL: DeviceKeys = DeviceKeys {
    key: "serial",
    size: KeySize::Wide,
    rows: &[&[cap(9), cap(10), cap(11)]],
    keys: &[
        KeySpec {
            modifier: true,
            ..key(9, "shift", [LEFT_SHIFT, 0], true)
        },
        key(10, "a", [A, 0], true),
        key(11, "b", [B, 0], true),
    ],
    characters: &[],
    serial: true,
    tap: 1,
};

const STICK: DeviceControls = DeviceControls {
    key: "pad",
    controls: &[ControlSpec {
        key: "fire",
        label: "fire",
        kind: ControlKind::Action {
            bit: 0,
            latching: false,
        },
        hint: Hint::Pad(0),
    }],
    motors: &[],
};

#[derive(Default)]
struct Machine {
    keys: BTreeMap<DevicePath, &'static DeviceKeys>,
    controls: BTreeMap<DevicePath, &'static DeviceControls>,
    refuses: Option<EventError>,
    log: Vec<(DevicePath, Vec<u8>)>,
    /// Every other event.
    rest: Vec<HostEventKind>,
}

impl PortSet for Machine {
    fn devices(&self, _: u32) -> &[PortDevice] {
        &[]
    }
    fn device(&self, _: u32) -> Option<u32> {
        None
    }
    fn set_device(&mut self, _: u32, _: u32) -> Result<(), ControlError> {
        Err(ControlError::Unsupported)
    }
    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        self.controls.get(&path).copied()
    }
    fn keys(&self, path: DevicePath) -> Option<&'static DeviceKeys> {
        self.keys.get(&path).copied()
    }
    fn socket_devices(&self, path: DevicePath) -> &[PortDevice] {
        const ANY: &[PortDevice] = &[PortDevice {
            id: 1,
            label: String::new(),
        }];
        if self.keys.contains_key(&path) {
            ANY
        } else {
            &[]
        }
    }
}

#[derive(Clone, Default)]
struct DeskState {
    changes: Vec<ControlChange>,
    typing: Option<DevicePath>,
    keyboard: Vec<TypedKey>,
    sticks: Sticks,
    triggers: super::super::super::Triggers,
}

#[derive(Clone, Default)]
struct Desk(Arc<Mutex<DeskState>>);

impl InputProvider for Desk {
    fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
        let changes = std::mem::take(&mut self.0.lock().unwrap().changes);
        changes.into_iter().for_each(change);
    }

    fn sticks(&mut self) -> Sticks {
        self.0.lock().unwrap().sticks
    }

    fn triggers(&mut self) -> super::super::super::Triggers {
        self.0.lock().unwrap().triggers
    }

    fn typing_target(&self) -> Option<DevicePath> {
        self.0.lock().unwrap().typing
    }

    fn keyboard(&mut self, capacity: usize, change: &mut dyn FnMut(ControlChange)) {
        self.keyboard_typed(capacity, &mut |edge| change(edge.edge()));
    }

    fn keyboard_typed(&mut self, capacity: usize, change: &mut dyn FnMut(TypedKey)) {
        let mut state = self.0.lock().unwrap();
        let count = state.keyboard.len().min(capacity);
        let drained: Vec<_> = state.keyboard.drain(..count).collect();
        drop(state);
        drained.into_iter().for_each(change);
    }
}

struct Rig {
    desk: Desk,
    input: Input,
    machine: Machine,
    field: u64,
}

const PORT: DevicePath = DevicePath::port(0);
const SECOND: DevicePath = DevicePath::port(1);

impl Rig {
    /// The first field, which always sends, is over.
    fn new(devices: &[(DevicePath, &'static DeviceKeys)]) -> Self {
        let desk = Desk::default();
        let mut rig = Self {
            input: Input::for_layout(desk.clone(), Vec::new(), Layout::Libretro),
            desk,
            machine: Machine {
                keys: devices.iter().copied().collect(),
                ..Machine::default()
            },
            field: 0,
        };
        let first = rig.field();
        assert_eq!(
            first,
            devices
                .iter()
                .map(|&(path, _)| (path, Vec::new()))
                .collect::<Vec<_>>()
        );
        rig
    }

    fn host(&self, control: Control, pressed: bool) {
        self.desk
            .0
            .lock()
            .unwrap()
            .changes
            .push(ControlChange { control, pressed });
    }

    fn set_typing(&self, path: Option<DevicePath>) {
        self.desk.0.lock().unwrap().typing = path;
    }

    fn type_key(&self, usage: u16, pressed: bool) {
        self.type_char(usage, None, pressed);
    }

    fn type_char(&self, usage: u16, character: Option<char>, pressed: bool) {
        self.desk.0.lock().unwrap().keyboard.push(TypedKey {
            control: Control::Key(usage),
            pressed,
            character,
        });
    }

    fn key(&self, usage: u16, pressed: bool) {
        self.host(Control::Key(usage), pressed);
    }

    fn set_stick(&self, slot: u8, axes: [i16; 4]) {
        self.desk.0.lock().unwrap().sticks[usize::from(slot)] = axes;
    }

    fn set_trigger(&self, slot: u8, triggers: [i16; 2]) {
        self.desk.0.lock().unwrap().triggers[usize::from(slot)] = triggers;
    }

    fn panel(&mut self, path: DevicePath, codes: &[u8]) {
        let down = codes.iter().fold(KeySet::EMPTY, |set, &c| set.with(c));
        self.input.set_panel_keys(path, down);
    }

    fn try_field(&mut self) -> Result<(), EventError> {
        let cut = Time::default();
        self.input
            .observe_declared(&declared_devices(&self.machine));
        let machine = &mut self.machine;
        let result = self.input.latch(self.field, cut, [None; 2], |event| {
            let HostEventKind::Keys { path, down } = event.kind else {
                machine.rest.push(event.kind);
                return Ok(());
            };
            admit_keys(&*machine, cut, event.at, path, &down).expect("inside the declaration");
            if let Some(error) = machine.refuses {
                return Err(error);
            }
            let codes = (0..=u8::MAX).filter(|&code| down.contains(code)).collect();
            machine.log.push((path, codes));
            Ok(())
        });
        self.field += 1;
        result
    }

    fn field(&mut self) -> Vec<(DevicePath, Vec<u8>)> {
        self.try_field().unwrap();
        std::mem::take(&mut self.machine.log)
    }

    /// What each of the next fields sends to a machine with one device.
    fn fields<const N: usize>(&mut self) -> [Option<Vec<u8>>; N] {
        std::array::from_fn(|_| {
            let mut sent = self.field();
            assert!(sent.len() <= 1, "one event per field");
            sent.pop().map(|(_, codes)| codes)
        })
    }

    fn rebind(&mut self, rows: &[(&str, &str)]) {
        let mut profiles = ProfileBindings::default();
        for (key, value) in rows {
            assert!(profiles.declared.read(key, value), "{key} = {value}");
        }
        self.input.set_profiles(profiles);
    }
}

#[allow(clippy::unnecessary_wraps)] // It stands beside `None` in the tables.
fn set(codes: &[u8]) -> Option<Vec<u8>> {
    Some(codes.to_vec())
}

#[test]
fn the_test_devices_are_sound() {
    for keys in [&PAD, &WIDE, &SERIAL] {
        assert_eq!(keys.validate(), Ok(()), "{}", keys.key);
    }
}

#[test]
fn a_held_key_is_sent_once_and_its_release_once() {
    let mut rig = Rig::new(&[(PORT, &PAD)]);
    rig.key(ONE, true);
    assert_eq!(rig.fields(), [set(&[1]), None, None, None, None]);
    rig.key(TWO, true);
    assert_eq!(rig.fields(), [set(&[1, 2]), None]);
    rig.key(ONE, false);
    rig.key(TWO, false);
    // The second press is two fields old.
    assert_eq!(rig.fields(), [set(&[2]), set(&[]), None]);
}

#[test]
fn a_short_press_lasts_the_declared_fields() {
    let mut rig = Rig::new(&[(PORT, &PAD)]);
    rig.key(ONE, true);
    rig.key(ONE, false);
    assert_eq!(rig.fields(), [set(&[1]), None, None, set(&[]), None]);
    // The same from the panel, down and up before the next field.
    rig.panel(PORT, &[2]);
    rig.panel(PORT, &[]);
    assert_eq!(rig.fields(), [set(&[2]), None, None, set(&[]), None]);
}

#[test]
fn start_keys_from_the_panel_and_host_record_identical_movie_events() {
    use top_host_api::wire::{decode_event, encode_event};
    use top_session::{coleco, intv, odyssey2};

    for (path, device, count) in [
        (DevicePath::CONSOLE, &odyssey2::KEYBOARD, 10),
        (PORT, &coleco::HAND_KEYS, 8),
        (PORT, &coleco::SUPER_ACTION_KEYS, 8),
        (PORT, &coleco::ROLLER_KEYS, 8),
        (SECOND, &intv::KEYS, 12),
    ] {
        let starts: Vec<_> = device.keys.iter().filter(|key| key.hint.starts()).collect();
        assert_eq!(starts.len(), count, "{}", device.key);
        for key in starts {
            let record = |panel: bool| {
                let mut rig = Rig::new(&[(path, device)]);
                if panel {
                    rig.panel(path, &[key.code]);
                    rig.panel(path, &[]);
                } else {
                    rig.key(key.usage[0], true);
                    rig.key(key.usage[0], false);
                }
                let mut bytes = Vec::new();
                for edge in 1..=u64::from(device.tap) + 1 {
                    let cut = Time {
                        edge,
                        ..Time::default()
                    };
                    rig.input
                        .latch(edge, cut, [None; 2], |event| {
                            if matches!(event.kind, HostEventKind::Keys { .. }) {
                                encode_event(&event, &mut bytes);
                            }
                            Ok(())
                        })
                        .unwrap();
                }
                bytes
            };
            let movie = record(true);
            assert_eq!(movie, record(false), "{} {}", device.key, key.key);
            let mut replay = movie.as_slice();
            for (edge, down) in [
                (1, KeySet::EMPTY.with(key.code)),
                (u64::from(device.tap) + 1, KeySet::EMPTY),
            ] {
                assert_eq!(
                    decode_event(&mut replay).unwrap(),
                    HostEvent {
                        at: Some(Time {
                            edge,
                            ..Time::default()
                        }),
                        kind: HostEventKind::Keys { path, down },
                    }
                );
            }
            assert!(replay.is_empty());
        }
    }
}

#[test]
fn only_an_accepted_start_key_then_controller_input_retires_the_hint() {
    use top_session::{intv, odyssey2};

    let mut rig = Rig::new(&[(DevicePath::CONSOLE, &odyssey2::KEYBOARD)]);
    rig.input.set_bindings(Layout::Libretro.defaults());
    let fire = Control::Gamepad(0, Button::B);
    rig.panel(DevicePath::CONSOLE, &[48]); // RESET
    rig.field();
    rig.host(fire, true);
    rig.field();
    assert!(!rig.input.played_after_start_key());
    rig.host(fire, false);
    rig.panel(DevicePath::CONSOLE, &[]);
    rig.key(ONE, true);
    rig.key(ONE, false);
    rig.machine.refuses = Some(EventError::Full);
    assert_eq!(rig.try_field(), Err(EventError::Full));
    rig.machine.refuses = None;
    rig.host(fire, true);
    rig.field();
    assert!(
        !rig.input.played_after_start_key(),
        "the retry just arrived"
    );
    rig.host(fire, false);
    rig.field();
    assert!(!rig.input.played_after_start_key());
    rig.host(fire, true);
    rig.field();
    assert!(rig.input.played_after_start_key());

    let mut rig = Rig::new(&[(PORT, &intv::KEYS)]);
    rig.machine.controls.insert(PORT, &intv::HAND);
    rig.panel(PORT, &[0]);
    rig.field();
    rig.panel(PORT, &[]);
    rig.field();
    assert!(!rig.input.played_after_start_key());
    rig.set_stick(0, [i16::MAX, 0, 0, 0]);
    rig.field();
    assert!(rig.input.played_after_start_key(), "the disc moved");
}

#[test]
fn the_panel_and_the_host_hold_one_key_together() {
    let mut rig = Rig::new(&[(PORT, &PAD)]);
    rig.panel(PORT, &[1]);
    rig.key(ONE, true);
    assert_eq!(rig.fields(), [set(&[1]), None, None, None]);
    rig.key(ONE, false);
    assert_eq!(rig.fields(), [None]);
    rig.panel(PORT, &[]);
    assert_eq!(rig.fields(), [set(&[])]);
}

#[test]
fn a_panel_without_a_device_and_an_undeclared_code_do_nothing() {
    let mut rig = Rig::new(&[(PORT, &PAD)]);
    rig.panel(SECOND, &[1]);
    rig.panel(PORT, &[3, 255]);
    assert_eq!(rig.fields(), [None, None]);
}

#[test]
fn a_refused_press_is_sent_again_with_its_whole_length() {
    for error in [EventError::Full, EventError::Refused] {
        let mut rig = Rig::new(&[(PORT, &PAD)]);
        rig.key(ONE, true);
        rig.key(ONE, false);
        rig.machine.refuses = Some(error);
        for _ in 0..5 {
            assert_eq!(rig.try_field(), Err(error));
        }
        rig.machine.refuses = None;
        assert_eq!(rig.fields(), [set(&[1]), None, None, set(&[]), None]);
    }
}

#[test]
fn a_load_and_a_movie_send_the_held_keys_and_end_the_short_press() {
    for skip in [false, true] {
        let mut rig = Rig::new(&[(PORT, &PAD)]);
        rig.panel(PORT, &[1]);
        rig.key(TWO, true);
        rig.key(TWO, false);
        assert_eq!(rig.fields(), [set(&[1, 2])]);
        if skip {
            rig.input.skipped();
        } else {
            rig.input.loaded();
        }
        assert_eq!(rig.fields(), [set(&[1]), None]);
    }
}

#[test]
fn the_keyboard_reaches_only_the_quick_keys_of_a_whole_keyboard() {
    let mut rig = Rig::new(&[(PORT, &WIDE)]);
    rig.key(A, true);
    rig.key(LEFT_SHIFT, true);
    assert_eq!(rig.fields(), [None]);
    rig.key(ONE, true);
    assert_eq!(rig.fields(), [set(&[1])]);
    rig.panel(PORT, &[9, 64]);
    assert_eq!(rig.fields(), [set(&[1, 9, 64])]);
    // A controller reaches every key, the keyboard still does not.
    rig.panel(PORT, &[]);
    rig.rebind(&[("input.wide.0.a", r#"[{"Key":4},{"Gamepad":[0,"X"]}]"#)]);
    assert_eq!(rig.fields(), [set(&[1])]);
    rig.host(Control::Gamepad(0, Button::X), true);
    assert_eq!(rig.fields(), [set(&[1, 64])]);
}

#[test]
fn a_serial_device_gets_the_host_order_one_key_a_field() {
    for (first, second, codes) in [(A, B, [10, 11]), (B, A, [11, 10])] {
        let mut rig = Rig::new(&[(PORT, &SERIAL)]);
        for usage in [first, second] {
            rig.key(usage, true);
            rig.key(usage, false);
        }
        assert_eq!(
            rig.fields(),
            [set(&[codes[0]]), set(&[]), set(&[codes[1]]), set(&[]), None]
        );
    }
}

#[test]
fn a_serial_press_waits_for_a_full_device_and_loses_nothing() {
    let mut rig = Rig::new(&[(PORT, &SERIAL)]);
    rig.key(A, true);
    rig.key(A, false);
    rig.machine.refuses = Some(EventError::Full);
    assert_eq!(rig.try_field(), Err(EventError::Full));
    assert_eq!(rig.try_field(), Err(EventError::Full));
    rig.machine.refuses = None;
    assert_eq!(rig.fields(), [set(&[10]), set(&[]), None]);
}

#[test]
fn a_load_gives_a_serial_device_every_held_key_and_drops_what_waits() {
    let mut rig = Rig::new(&[(PORT, &SERIAL)]);
    rig.panel(PORT, &[9, 10]);
    assert_eq!(rig.fields(), [set(&[9])]);
    rig.input.loaded();
    assert_eq!(rig.fields(), [set(&[9, 10]), None]);
}

#[test]
fn a_serial_device_that_is_far_behind_gets_the_held_keys() {
    let mut rig = Rig::new(&[(PORT, &SERIAL)]);
    for _ in 0..WAITING {
        rig.key(A, true);
        rig.key(A, false);
    }
    rig.key(B, true);
    // Only what is held now, and nothing after it.
    assert_eq!(rig.fields(), [set(&[11]), None, None]);
}

#[test]
fn one_keypad_has_both_columns_and_two_have_one_each() {
    let mut rig = Rig::new(&[(SECOND, &PAD)]);
    rig.key(ONE, true);
    rig.key(PAD_TWO, true);
    assert_eq!(rig.field(), [(SECOND, vec![1, 2])]);

    // The other keypad arrives, and this one has the second column.
    rig.machine.keys.insert(PORT, &PAD);
    assert_eq!(rig.field(), [(PORT, vec![1])]);
    for _ in 0..2 {
        rig.field();
    }
    rig.key(PAD_TWO, false);
    assert_eq!(rig.field(), [(SECOND, vec![])]);

    // A third has no default key, only what the player binds.
    let third = DevicePath::port(2);
    rig.machine.keys.insert(third, &PAD);
    assert_eq!(rig.field(), [(third, vec![])]);
    rig.rebind(&[("input.pad.2.digit-1", r#"{"Key":30}"#)]);
    assert_eq!(rig.field(), [(third, vec![1])]);
}

#[test]
fn a_stored_row_replaces_both_columns() {
    let mut rig = Rig::new(&[(PORT, &PAD)]);
    rig.rebind(&[("input.pad.0.digit-1", r#"{"Key":4}"#)]);
    rig.key(ONE, true);
    rig.key(PAD_ONE, true);
    assert_eq!(rig.fields(), [None]);
    rig.key(A, true);
    assert_eq!(rig.fields(), [set(&[1])]);
}

#[test]
fn a_hint_gives_the_pad_button_of_the_player_in_the_port() {
    let mut rig = Rig::new(&[(PORT, &PAD), (SECOND, &PAD)]);
    rig.host(Control::Gamepad(1, Button::L), true);
    assert_eq!(rig.field(), [(SECOND, vec![200])]);
}

#[test]
fn a_session_with_keys_only_keeps_its_older_layout() {
    let mut rig = Rig::new(&[(PORT, &PAD)]);
    rig.input.set_bindings(Layout::Libretro.defaults());
    rig.machine.rest.clear();
    let fire = Control::Gamepad(0, Button::B);
    rig.host(fire, true);
    rig.key(ONE, true);
    assert_eq!(rig.fields(), [set(&[1])]);
    assert_eq!(
        rig.machine.rest[0],
        HostEventKind::Pad {
            port: 0,
            buttons: 1
        }
    );
}

#[test]
fn a_device_with_controls_and_keys_gets_both_in_one_field() {
    let mut rig = Rig::new(&[(PORT, &PAD)]);
    rig.machine.controls.insert(PORT, &STICK);
    rig.host(Control::Gamepad(0, Button::B), true);
    rig.key(ONE, true);
    rig.key(ONE, false);
    assert_eq!(rig.fields(), [set(&[1])]);
    assert!(
        rig.machine.rest.iter().any(
            |event| matches!(event, HostEventKind::Device { path, input }
                if *path == PORT && input.actions == 1)
        ),
        "{:?}",
        rig.machine.rest
    );
}

#[test]
fn a_pad_button_that_a_key_has_drives_no_axis() {
    const PEDAL: DeviceControls = DeviceControls {
        key: "pad",
        controls: &[ControlSpec {
            key: "pedal",
            label: "pedal",
            kind: ControlKind::Absolute {
                slot: 0,
                low: 0,
                high: 255,
                rest: Rest::Springs(0),
                travel: None,
            },
            hint: Hint::Trigger(Side::Left),
        }],
        motors: &[],
    };
    for (keys, pedal) in [(None, 255), (Some(&PAD), 0)] {
        let mut rig = Rig::new(&[]);
        rig.machine.controls.insert(PORT, &PEDAL);
        rig.machine.keys.extend(keys.map(|keys| (PORT, keys)));
        rig.host(Control::Gamepad(0, Button::L), true);
        rig.field();
        let axis = rig.machine.rest.iter().find_map(|event| match event {
            HostEventKind::Device { input, .. } => Some(input.axes[0]),
            _ => None,
        });
        assert_eq!(axis, Some(pedal));
    }
}

#[test]
fn a_device_that_changes_player_drops_what_the_other_player_did() {
    let socket = |number| DevicePath {
        port: 0,
        sockets: [number, 0, 0],
    };
    let mut rig = Rig::new(&[(socket(1), &PAD), (socket(2), &PAD), (SECOND, &SERIAL)]);
    let third = Control::Gamepad(2, Button::X);
    rig.rebind(&[("input.serial.1.a", r#"{"Gamepad":[2,"X"]}"#)]);
    for _ in 0..4 {
        rig.host(third, true);
        rig.host(third, false);
    }
    rig.panel(SECOND, &[11]);
    assert_eq!(rig.field(), [(SECOND, vec![11])]);
    assert_eq!(rig.field(), [(SECOND, vec![10, 11])]);

    // A place before it is free, and the second player has it now.
    rig.machine.keys.remove(&socket(2));
    assert_eq!(rig.field(), [(SECOND, vec![])]);
    assert_eq!(rig.field(), [(SECOND, vec![11])]);
    for _ in 0..8 {
        assert_eq!(rig.field(), []);
    }
}

#[test]
fn typing_mode_routes_all_keys_to_one_path_and_keeps_controllers_working() {
    let mut rig = Rig::new(&[(DevicePath::CONSOLE, &WIDE), (PORT, &PAD)]);
    // Play mode: quick keys arrive, non-quick keys (A = 0x04) do not.
    rig.key(0x04, true);
    rig.key(0x1e, true);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![1])]);
    rig.key(0x04, false);
    rig.key(0x1e, false);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![])]);

    // Typing mode on CONSOLE: non-quick key A (code 64) reaches CONSOLE, PAD's
    // quick key on the keyboard stays silent, while PAD's controller button
    // (Hint::Pad(10), code 200, tap 3) still works.
    rig.set_typing(Some(DevicePath::CONSOLE));
    rig.type_key(0x04, true);
    rig.key(0x59, true); // PAD column 1 quick key on keyboard -> silent in typing mode.
    rig.host(Control::Gamepad(0, Button::L), true); // PAD hint button -> still works!
    assert_eq!(
        rig.field(),
        [(DevicePath::CONSOLE, vec![64]), (PORT, vec![200])]
    );

    // Leaving typing mode releases the typed key on the next field; PAD keeps
    // code 200 down for its configured tap duration of 3 fields before releasing.
    rig.set_typing(None);
    rig.key(0x59, false);
    rig.host(Control::Gamepad(0, Button::L), false);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![])]);
    assert_eq!(rig.field(), []);
    assert_eq!(rig.field(), [(PORT, vec![])]);
}

#[test]
fn typing_mode_preserves_key_order_for_a_serial_keyboard() {
    let mut rig = Rig::new(&[(PORT, &SERIAL)]);
    rig.set_typing(Some(PORT));
    rig.type_key(0x04, true);
    rig.type_key(0x05, true);
    assert_eq!(rig.field(), [(PORT, vec![10])]);
    assert_eq!(rig.field(), [(PORT, vec![10, 11])]);
}

/// US-layout guest keyboard used to verify ADR-0067 §4.4 (H12–H16).
const US_SHIFT: u8 = 0;
const US_1: u8 = 1;
const US_2: u8 = 2;
const US_3: u8 = 3;
const US_A: u8 = 4;
const US_Z: u8 = 5;
const US_COMMA: u8 = 6;
const US_ENTER: u8 = 7;

const US_STROKES: &[Stroke] = &[
    Stroke {
        character: '1',
        code: US_1,
        with: None,
    },
    Stroke {
        character: '!',
        code: US_1,
        with: Some(US_SHIFT),
    },
    Stroke {
        character: '2',
        code: US_2,
        with: None,
    },
    Stroke {
        character: '"',
        code: US_2,
        with: Some(US_SHIFT),
    },
    Stroke {
        character: '3',
        code: US_3,
        with: None,
    },
    Stroke {
        character: 'a',
        code: US_A,
        with: None,
    },
    Stroke {
        character: 'A',
        code: US_A,
        with: Some(US_SHIFT),
    },
    Stroke {
        character: 'z',
        code: US_Z,
        with: None,
    },
    Stroke {
        character: ',',
        code: US_COMMA,
        with: None,
    },
    Stroke {
        character: '<',
        code: US_COMMA,
        with: Some(US_SHIFT),
    },
];

const US_GUEST: DeviceKeys = DeviceKeys {
    key: "us-guest",
    size: KeySize::Wide,
    rows: &[&[
        cap(US_SHIFT),
        cap(US_1),
        cap(US_2),
        cap(US_3),
        cap(US_A),
        cap(US_Z),
        cap(US_COMMA),
        cap(US_ENTER),
    ]],
    keys: &[
        KeySpec {
            modifier: true,
            ..key(US_SHIFT, "shift", [LEFT_SHIFT, 0], false)
        },
        key(US_1, "digit-1", [0x1e, 0], false),
        key(US_2, "digit-2", [0x1f, 0], false),
        key(US_3, "digit-3", [0x20, 0], false),
        key(US_A, "a", [0x04, 0], false),
        key(US_Z, "z", [0x1d, 0], false),
        key(US_COMMA, "comma", [0x36, 0], false),
        key(US_ENTER, "enter", [0x28, 0], false),
    ],
    characters: US_STROKES,
    serial: false,
    tap: 1,
};

const US_SERIAL: DeviceKeys = DeviceKeys {
    key: "us-serial",
    serial: true,
    ..US_GUEST
};

#[test]
fn french_host_layout_types_sentence_on_us_guest_table() {
    assert_eq!(US_GUEST.validate(), Ok(()));
    let mut rig = Rig::new(&[(DevicePath::CONSOLE, &US_GUEST)]);
    rig.rebind(&[("input.us-guest.console.layout", "character")]);
    rig.set_typing(Some(DevicePath::CONSOLE));

    // French AZERTY -> US guest:
    // 1. Shift + physical Q (0x14) produces 'A' -> guest {SHIFT, A}
    rig.type_char(LEFT_SHIFT, None, true);
    rig.type_char(0x14, Some('A'), true);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![US_SHIFT, US_A])]);
    rig.type_char(0x14, None, false);
    rig.type_char(LEFT_SHIFT, None, false);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![])]);

    // 2. Unshifted physical 3 (0x20) produces '"' -> guest {SHIFT, 2} (H14)
    rig.type_char(0x20, Some('"'), true);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![US_SHIFT, US_2])]);
    rig.type_char(0x20, None, false);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![])]);

    // 3. Shift + physical 3 (0x20) produces '3' -> guest {3} (host Shift NOT passed, H14)
    rig.type_char(LEFT_SHIFT, None, true);
    rig.type_char(0x20, Some('3'), true);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![US_3])]);
    rig.type_char(0x20, None, false);
    rig.type_char(LEFT_SHIFT, None, false);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![])]);

    // 4. Unshifted physical / (0x38) produces '!' -> guest {SHIFT, 1}
    rig.type_char(0x38, Some('!'), true);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![US_SHIFT, US_1])]);
    rig.type_char(0x38, None, false);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![])]);

    // 5. ISO NonUsBackslash (0x64) produces '<' -> guest {SHIFT, COMMA}
    rig.type_char(0x64, Some('<'), true);
    assert_eq!(
        rig.field(),
        [(DevicePath::CONSOLE, vec![US_SHIFT, US_COMMA])]
    );
    rig.type_char(0x64, None, false);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![])]);

    // 6. Physical W (0x1a) produces 'z' -> guest {Z}
    rig.type_char(0x1a, Some('z'), true);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![US_Z])]);
    rig.type_char(0x1a, None, false);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![])]);

    // 7. Key without character (Enter, 0x28) goes by position (H15).
    rig.type_char(0x28, None, true);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![US_ENTER])]);
    rig.type_char(0x28, None, false);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![])]);

    // 8. Unmapped character ('é' on physical 2 = 0x1f) falls back to position (H15).
    rig.type_char(0x1f, Some('é'), true);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![US_2])]);
    rig.type_char(0x1f, None, false);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![])]);
}

#[test]
fn shift_released_early_leaves_no_key_down() {
    let mut rig = Rig::new(&[(DevicePath::CONSOLE, &US_GUEST)]);
    rig.rebind(&[("input.us-guest.console.layout", "character")]);
    rig.set_typing(Some(DevicePath::CONSOLE));

    // Hold host Shift, press French Q -> 'A' ({SHIFT, A}).
    rig.type_char(LEFT_SHIFT, None, true);
    rig.type_char(0x14, Some('A'), true);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![US_SHIFT, US_A])]);

    // Release host Shift while 0x14 is still held: stroke stays {SHIFT, A} (H13).
    rig.type_char(LEFT_SHIFT, None, false);
    assert_eq!(rig.field(), []);

    // Release 0x14: every guest key is released (no key left down).
    rig.type_char(0x14, None, false);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![])]);
}

#[test]
fn overlapping_strokes_let_last_stroke_own_guest_modifiers() {
    let mut rig = Rig::new(&[(DevicePath::CONSOLE, &US_GUEST)]);
    rig.rebind(&[("input.us-guest.console.layout", "character")]);
    rig.set_typing(Some(DevicePath::CONSOLE));

    // Press '"' ({SHIFT, 2}), then press 'a' ({A}, no modifier) while '"' stays held.
    rig.type_char(0x20, Some('"'), true);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![US_SHIFT, US_2])]);

    rig.type_char(0x14, Some('a'), true);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![US_2, US_A])]);

    // Releasing 'a' returns modifier ownership to still-held '"'.
    rig.type_char(0x14, None, false);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![US_SHIFT, US_2])]);

    rig.type_char(0x20, None, false);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![])]);
}

#[test]
fn serial_keyboard_in_character_mode_sends_modifier_before_key() {
    assert_eq!(US_SERIAL.validate(), Ok(()));
    let mut rig = Rig::new(&[(DevicePath::CONSOLE, &US_SERIAL)]);
    rig.rebind(&[("input.us-serial.console.layout", "character")]);
    rig.set_typing(Some(DevicePath::CONSOLE));

    rig.type_char(0x20, Some('"'), true);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![US_SHIFT])]);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![US_SHIFT, US_2])]);
}

#[test]
fn layout_change_releases_held_keys_before_next_field() {
    let mut rig = Rig::new(&[(DevicePath::CONSOLE, &US_GUEST)]);
    rig.set_typing(Some(DevicePath::CONSOLE));
    // Hold US 'a' (0x04) in default Position mode.
    rig.type_char(0x04, Some('q'), true);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![US_A])]);

    // Switching to Character mode releases held keys first (H16).
    rig.rebind(&[("input.us-guest.console.layout", "character")]);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![])]);

    // Next press uses Character mode immediately without restarting the game.
    rig.type_char(0x14, Some('a'), true);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![US_A])]);
}

#[test]
fn character_mode_emits_same_guest_events_as_position_mode_for_movie_replay() {
    // Record French AZERTY typing '"' in Character mode.
    let mut french = Rig::new(&[(DevicePath::CONSOLE, &US_GUEST)]);
    french.rebind(&[("input.us-guest.console.layout", "character")]);
    french.set_typing(Some(DevicePath::CONSOLE));
    french.type_char(0x20, Some('"'), true);
    let french_down = french.field();
    french.type_char(0x20, None, false);
    let french_up = french.field();

    // Compare against US QWERTY typing Shift+2 in default Position mode.
    let mut us = Rig::new(&[(DevicePath::CONSOLE, &US_GUEST)]);
    us.set_typing(Some(DevicePath::CONSOLE));
    us.type_key(LEFT_SHIFT, true);
    us.type_key(0x1f, true);
    let us_down = us.field();
    us.type_key(0x1f, false);
    us.type_key(LEFT_SHIFT, false);
    let us_up = us.field();

    assert_eq!(french_down, us_down);
    assert_eq!(french_up, us_up);
}

/// Two rows of quick keys (2x2) + one non-quick key (ignored by picker).
const PICKER_GRID: DeviceKeys = DeviceKeys {
    key: "picker-grid",
    size: KeySize::Pad,
    rows: &[&[cap(1), cap(2)], &[cap(3), cap(4)], &[cap(99)]],
    keys: &[
        key(1, "k1", [0, 0], true),
        key(2, "k2", [0, 0], true),
        key(3, "k3", [0, 0], true),
        KeySpec {
            hint: Hint::Pad(10),
            ..key(4, "k4", [0, 0], true)
        },
        key(99, "extra", [0, 0], false),
    ],
    characters: &[],
    serial: false,
    tap: 1,
};

const STICK_AND_BUTTON: DeviceControls = DeviceControls {
    key: "picker-grid",
    controls: &[
        ControlSpec {
            key: "fire",
            label: "Fire",
            kind: ControlKind::Action {
                bit: 0,
                latching: false,
            },
            hint: Hint::Pad(0),
        },
        ControlSpec {
            key: "x",
            label: "X",
            kind: ControlKind::Absolute {
                slot: 0,
                low: -128,
                high: 127,
                rest: Rest::Springs(0),
                travel: None,
            },
            hint: Hint::Stick {
                index: 0,
                axis: super::super::Axis::X,
            },
        },
        ControlSpec {
            key: "pedal",
            label: "Pedal",
            kind: ControlKind::Absolute {
                slot: 1,
                low: 0,
                high: 255,
                rest: Rest::Springs(0),
                travel: None,
            },
            hint: Hint::Trigger(Side::Right),
        },
    ],
    motors: &[],
};

const USES_R3: DeviceControls = DeviceControls {
    key: "picker-grid",
    controls: &[ControlSpec {
        key: "r3-action",
        label: "R3 action",
        kind: ControlKind::Action {
            bit: 0,
            latching: false,
        },
        hint: Hint::Pad(15),
    }],
    motors: &[],
};

#[test]
fn key_picker_defaults_to_r3_unless_used_and_honors_override_or_null() {
    assert_eq!(PICKER_GRID.validate(), Ok(()));

    // When a control uses R3 (Hint::Pad(15)), default picker is None (ADR-0067 §5.3).
    let mut rig = Rig::new(&[(PORT, &PICKER_GRID)]);
    rig.machine.controls.insert(PORT, &USES_R3);
    rig.field();
    rig.host(Control::Gamepad(0, Button::R3), true);
    rig.field();
    assert!(rig.input.key_pickers().is_empty());
    assert!(rig.machine.rest.iter().any(|event| matches!(
        event,
        HostEventKind::Device { path, input } if *path == PORT && input.actions == 1
    )));
    rig.host(Control::Gamepad(0, Button::R3), false);
    rig.field();

    // Explicit override (L3) enables the picker even when R3 is used.
    rig.rebind(&[("input.picker-grid.0.picker", r#"{"Gamepad":[0,"L3"]}"#)]);
    rig.host(Control::Gamepad(0, Button::L3), true);
    rig.field();
    let pickers: Vec<_> = rig.input.key_pickers().iter().copied().collect();
    assert_eq!(pickers.len(), 1);
    assert_eq!(pickers[0].path, PORT);
    assert_eq!(pickers[0].selected, 0);
    rig.host(Control::Gamepad(0, Button::L3), false);
    rig.field();
    assert!(rig.input.key_pickers().is_empty());

    // Explicit `null` disables the default R3 picker even when R3 is free.
    let mut free = Rig::new(&[(PORT, &PICKER_GRID)]);
    free.rebind(&[("input.picker-grid.0.picker", "null")]);
    free.host(Control::Gamepad(0, Button::R3), true);
    free.field();
    assert!(free.input.key_pickers().is_empty());
}

#[test]
fn key_picker_navigates_with_dpad_and_left_stick_and_keeps_controller_neutral() {
    let mut rig = Rig::new(&[(PORT, &PICKER_GRID)]);
    rig.machine.controls.insert(PORT, &STICK_AND_BUTTON);
    rig.field();
    rig.machine.rest.clear();

    // Hold R3 to open picker (starts at quick cap 0 = code 1).
    rig.host(Control::Gamepad(0, Button::R3), true);
    // Also press Fire (B), direct key binding (L -> code 4), lean stick, pull trigger.
    rig.host(Control::Gamepad(0, Button::L), true);
    rig.set_stick(0, [28_000, 0, 0, 0]);
    rig.set_trigger(0, [0, 30_000]);
    // Stick right moved selection from cap 0 (code 1) to cap 1 (code 2).
    assert_eq!(rig.field(), []);
    let active: Vec<_> = rig.input.key_pickers().iter().copied().collect();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].selected, 1);
    assert_eq!(active[0].held, None);
    // Picking controller stayed completely neutral for the guest (zero actions, stick, trigger).
    assert!(rig.machine.rest.iter().all(|event| match event {
        HostEventKind::Device { input, .. } => input.actions == 0 && input.axes == [0; 8],
        _ => true,
    }));

    // Return stick to center, move Down with D-pad (cap 1 -> cap 3 = code 4), press South (B).
    rig.set_stick(0, [0, 0, 0, 0]);
    rig.host(Control::Gamepad(0, Button::L), false);
    rig.host(Control::Gamepad(0, Button::Down), true);
    rig.host(Control::Gamepad(0, Button::B), true);
    assert_eq!(rig.field(), [(PORT, vec![4])]);
    assert_eq!(rig.input.key_pickers().iter().next().unwrap().held, Some(4));
    // South did NOT fire the guest's Fire action while picking.
    assert!(rig.machine.rest.iter().all(|event| match event {
        HostEventKind::Device { input, .. } => input.actions == 0 && input.axes == [0; 8],
        _ => true,
    }));

    // Pressing Down again stays on bottom row (does not select non-quick code 99).
    rig.host(Control::Gamepad(0, Button::Down), false);
    rig.host(Control::Gamepad(0, Button::B), false);
    assert_eq!(rig.field(), [(PORT, vec![])]);
    rig.host(Control::Gamepad(0, Button::Down), true);
    rig.host(Control::Gamepad(0, Button::B), true);
    assert_eq!(rig.field(), [(PORT, vec![4])]);

    // Letting go of R3 closes the picker and releases the held key.
    rig.host(Control::Gamepad(0, Button::R3), false);
    rig.host(Control::Gamepad(0, Button::Down), false);
    rig.host(Control::Gamepad(0, Button::B), false);
    assert_eq!(rig.field(), [(PORT, vec![])]);
    assert!(rig.input.key_pickers().is_empty());

    // Normal play resumes immediately on the next field.
    rig.set_trigger(0, [0, 0]);
    rig.host(Control::Gamepad(0, Button::B), true);
    rig.field();
    assert!(rig.machine.rest.iter().any(|event| matches!(
        event,
        HostEventKind::Device { path, input } if *path == PORT && input.actions == 1
    )));
}

/// Step 8 proof (ADR-0067 §11): two controllers pick at once, each picking
/// controller stays neutral for the guest, and a non-picking player keeps
/// playing normally.
#[test]
fn two_controllers_pick_at_once_while_neutral_for_guest_and_other_player_plays() {
    let mut rig = Rig::new(&[(PORT, &PICKER_GRID), (SECOND, &PICKER_GRID)]);
    rig.machine.controls.insert(PORT, &STICK_AND_BUTTON);
    rig.machine.controls.insert(SECOND, &STICK_AND_BUTTON);
    rig.field();
    rig.machine.rest.clear();

    // Player 1 opens picker (R3) and presses cap 0 (code 1).
    // Player 2 does NOT open picker and plays normally (Fire + stick right).
    rig.host(Control::Gamepad(0, Button::R3), true);
    rig.host(Control::Gamepad(0, Button::B), true);
    rig.host(Control::Gamepad(1, Button::B), true);
    rig.set_stick(1, [30_000, 0, 0, 0]);
    assert_eq!(rig.field(), [(PORT, vec![1])]);
    assert_eq!(rig.input.key_pickers().iter().count(), 1);
    // Port 0 is neutral; Port 1 received Fire and stick right.
    assert!(rig.machine.rest.iter().all(|event| match event {
        HostEventKind::Device { path, input } if *path == PORT => {
            input.actions == 0 && input.axes == [0; 8]
        }
        _ => true,
    }));
    assert!(rig.machine.rest.iter().any(|event| matches!(
        event,
        HostEventKind::Device { path, input }
            if *path == SECOND && input.actions == 1 && input.axes[0] > 0
    )));

    // Now Player 2 ALSO opens their picker (R3) while Player 1 is still picking!
    rig.machine.rest.clear();
    rig.host(Control::Gamepad(1, Button::B), false);
    rig.set_stick(1, [0, 0, 0, 0]);
    rig.host(Control::Gamepad(1, Button::R3), true);
    rig.host(Control::Gamepad(1, Button::Right), true);
    rig.host(Control::Gamepad(1, Button::Down), true);
    rig.host(Control::Gamepad(1, Button::B), true);
    // Player 1 keeps holding code 1; Player 2 moved to (row 1, col 1) = code 4!
    assert_eq!(rig.field(), [(SECOND, vec![4])]);
    let both: Vec<_> = rig.input.key_pickers().iter().copied().collect();
    assert_eq!(both.len(), 2);
    assert_eq!(
        (both[0].player, both[0].path, both[0].selected, both[0].held),
        (0, PORT, 0, Some(1))
    );
    assert_eq!(
        (both[1].player, both[1].path, both[1].selected, both[1].held),
        (1, SECOND, 3, Some(4))
    );
    // Both ports are neutral for the guest while picking (Port 1's Fire/stick returned to 0).
    assert!(rig.machine.rest.iter().any(|event| matches!(
        event,
        HostEventKind::Device { path, input }
            if *path == SECOND && input.actions == 0 && input.axes == [0; 8]
    )));

    // Release both pickers.
    rig.host(Control::Gamepad(0, Button::R3), false);
    rig.host(Control::Gamepad(0, Button::B), false);
    rig.host(Control::Gamepad(1, Button::R3), false);
    rig.host(Control::Gamepad(1, Button::B), false);
    assert_eq!(rig.field(), [(PORT, vec![]), (SECOND, vec![])]);
    assert!(rig.input.key_pickers().is_empty());
}

#[test]
fn key_picker_does_not_fire_if_south_held_before_open_and_closes_on_load() {
    let mut rig = Rig::new(&[(PORT, &PICKER_GRID)]);

    // Player is holding South (B) before opening picker with R3.
    rig.host(Control::Gamepad(0, Button::B), true);
    rig.field();
    rig.host(Control::Gamepad(0, Button::R3), true);
    // Picker opens, but South was already held so cap 0 is NOT pressed yet.
    assert_eq!(rig.field(), []);
    let picker = rig.input.key_pickers().iter().next().copied().unwrap();
    assert_eq!(picker.held, None);

    // Releasing and re-pressing South while R3 is held presses cap 0.
    rig.host(Control::Gamepad(0, Button::B), false);
    rig.field();
    rig.host(Control::Gamepad(0, Button::B), true);
    assert_eq!(rig.field(), [(PORT, vec![1])]);

    // State load closes the picker and releases held picker keys.
    rig.input.loaded();
    assert!(rig.input.key_pickers().is_empty());
}

/// B1 proof: on the legacy pad path (`latch_older` / `pad_masks`), a picking
/// controller stays neutral (`HostEventKind::Pad { buttons: 0 }`) while the
/// other player's pad continues reaching the guest.
#[test]
fn legacy_pad_path_stays_neutral_while_picking_and_other_player_plays() {
    let desk = Desk::default();
    let mut rig = Rig {
        input: Input::for_layout(desk.clone(), Layout::Libretro.defaults(), Layout::Libretro),
        desk,
        machine: Machine {
            keys: [(PORT, &PICKER_GRID), (SECOND, &PICKER_GRID)].into(),
            ..Machine::default()
        },
        field: 0,
    };
    rig.field();
    rig.machine.rest.clear();

    // Player 1 opens picker (R3) and presses South (B) + East (A); Player 2 presses B.
    rig.host(Control::Gamepad(0, Button::R3), true);
    rig.host(Control::Gamepad(0, Button::B), true);
    rig.host(Control::Gamepad(0, Button::A), true);
    rig.host(Control::Gamepad(1, Button::B), true);
    assert_eq!(rig.field(), [(PORT, vec![1])]);
    assert!(rig.machine.rest.iter().any(|event| matches!(
        event,
        HostEventKind::Pad {
            port: 0,
            buttons: 0
        }
    )));
    assert!(rig.machine.rest.iter().all(|event| !matches!(
        event,
        HostEventKind::Pad { port: 0, buttons } if *buttons != 0
    )));
    assert!(rig.machine.rest.iter().any(|event| matches!(
        event,
        HostEventKind::Pad { port: 1, buttons } if *buttons != 0
    )));
}

/// N1 proof: a keyed device with no quick keys never opens a key picker.
#[test]
fn device_without_quick_keys_has_no_picker() {
    const NO_QUICK: DeviceKeys = DeviceKeys {
        key: "no-quick",
        size: KeySize::Wide,
        rows: &[&[cap(10)]],
        keys: &[key(10, "a", [A, 0], false)],
        characters: &[],
        serial: false,
        tap: 1,
    };
    assert_eq!(NO_QUICK.validate(), Ok(()));
    let mut rig = Rig::new(&[(PORT, &NO_QUICK)]);
    rig.host(Control::Gamepad(0, Button::R3), true);
    rig.field();
    assert!(rig.input.key_pickers().is_empty());

    rig.rebind(&[("input.no-quick.0.picker", r#"{"Gamepad":[0,"L3"]}"#)]);
    rig.host(Control::Gamepad(0, Button::L3), true);
    rig.field();
    assert!(rig.input.key_pickers().is_empty());

    // South (Button::B) is rejected as a picker binding because it confirms keys.
    let mut bindings = DeclaredBindings::default();
    assert!(!bindings.read("input.picker-grid.0.picker", r#"{"Gamepad":[0,"B"]}"#));
}

#[test]
fn legacy_odyssey2_bindings_read_and_yield_to_new_names() {
    use top_host_api::DevicePath;

    let mut bindings = DeclaredBindings::default();
    assert!(bindings.read("input.odyssey2-keyboard.0.32", r#"{"Key":20}"#));
    assert!(bindings.read("input.odyssey2-keyboard.0.48", "null"));
    assert!(!bindings.read("input.odyssey2-keyboard.0.10", r#"{"Key":20}"#));
    assert_eq!(
        bindings.row(DevicePath::CONSOLE, "odyssey2-keyboard", "a"),
        Some(&[HostSource::Control(Control::Key(20))][..])
    );
    assert_eq!(
        bindings.row(DevicePath::CONSOLE, "odyssey2-keyboard", "reset"),
        Some(&[][..])
    );

    // New name wins over legacy name regardless of read order.
    let mut new_first = DeclaredBindings::default();
    assert!(new_first.read("input.odyssey2-keyboard.console.a", r#"[{"Key":21}]"#));
    assert!(new_first.read("input.odyssey2-keyboard.0.32", r#"{"Key":20}"#));
    assert_eq!(
        new_first.row(DevicePath::CONSOLE, "odyssey2-keyboard", "a"),
        Some(&[HostSource::Control(Control::Key(21))][..])
    );

    // A per-game legacy override beats a global new-name binding via overlay.
    let mut game = DeclaredBindings::default();
    assert!(game.read("input.odyssey2-keyboard.0.32", r#"{"Key":22}"#));
    new_first.overlay(game);
    assert_eq!(
        new_first.row(DevicePath::CONSOLE, "odyssey2-keyboard", "a"),
        Some(&[HostSource::Control(Control::Key(22))][..])
    );
}

#[test]
fn legacy_sc_bindings_read_and_dual_usage_non_quick_keys_both_bind() {
    use top_host_api::DevicePath;

    let mut bindings = DeclaredBindings::default();
    assert!(bindings.read("input.sc-keyboard.0.18", r#"{"Key":98}"#));
    assert!(bindings.read("input.sc-keyboard.0.112", "null"));
    assert!(!bindings.read("input.sc-keyboard.0.9", r#"{"Key":98}"#));
    assert_eq!(
        bindings.row(DevicePath::CONSOLE, "sc-keyboard", "s"),
        Some(&[HostSource::Control(Control::Key(98))][..])
    );
    assert_eq!(
        bindings.row(DevicePath::CONSOLE, "sc-keyboard", "reset"),
        Some(&[][..])
    );

    // SC-3000 Shift declares [0xe1, 0xe5] (Left & Right Shift) as a non-quick key:
    // both host keys bind by default in typing mode.
    let mut rig = Rig::new(&[(DevicePath::CONSOLE, &top_session::SC_KEYBOARD)]);
    rig.set_typing(Some(DevicePath::CONSOLE));
    rig.type_key(0xe5, true);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![0x6b])]);
    rig.type_key(0xe5, false);
    assert_eq!(rig.field(), [(DevicePath::CONSOLE, vec![])]);
}

#[test]
fn legacy_jaguar_keypad_bindings_read_on_both_ports_and_yield_to_new_names() {
    use top_host_api::DevicePath;

    let mut bindings = DeclaredBindings::default();
    assert!(bindings.read("input.jag-keypad.0.16", r#"{"Key":21}"#));
    assert!(bindings.read("input.jag-keypad.1.27", "null"));
    assert!(!bindings.read("input.jag-keypad.0.15", r#"{"Key":21}"#));
    assert!(!bindings.read("input.jag-keypad.0.28", r#"{"Key":21}"#));
    assert!(!bindings.read("input.jag-keypad.2.16", r#"{"Key":21}"#));
    assert_eq!(
        bindings.row(DevicePath::port(0), "jag-keypad", "digit-1"),
        Some(&[HostSource::Control(Control::Key(21))][..])
    );
    assert_eq!(
        bindings.row(DevicePath::port(1), "jag-keypad", "hash"),
        Some(&[][..])
    );
    assert_eq!(
        super::super::legacy_key_option("jag-keypad", DevicePath::port(1), 11).as_deref(),
        Some("input.jag-keypad.1.27")
    );
    assert_eq!(
        super::super::legacy_key_option(
            "jag-keypad",
            DevicePath {
                port: 0,
                sockets: [1, 0, 0],
            },
            0,
        ),
        None
    );

    // New named key wins over legacy numeric key regardless of read order.
    let mut new_first = DeclaredBindings::default();
    assert!(new_first.read("input.jag-keypad.0.digit-1", r#"[{"Key":22}]"#));
    assert!(new_first.read("input.jag-keypad.0.16", r#"{"Key":21}"#));
    assert_eq!(
        new_first.row(DevicePath::port(0), "jag-keypad", "digit-1"),
        Some(&[HostSource::Control(Control::Key(22))][..])
    );
}
