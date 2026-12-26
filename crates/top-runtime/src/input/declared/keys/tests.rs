// SPDX-License-Identifier: MPL-2.0
use std::sync::{Arc, Mutex};

use top_host_api::controls::{ControlKind, ControlSpec, DeviceControls, Rest, Side};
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
    keyboard: Vec<ControlChange>,
}

#[derive(Clone, Default)]
struct Desk(Arc<Mutex<DeskState>>);

impl InputProvider for Desk {
    fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
        let changes = std::mem::take(&mut self.0.lock().unwrap().changes);
        changes.into_iter().for_each(change);
    }

    fn typing_target(&self) -> Option<DevicePath> {
        self.0.lock().unwrap().typing
    }

    fn keyboard(&mut self, capacity: usize, change: &mut dyn FnMut(ControlChange)) {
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
        self.desk.0.lock().unwrap().keyboard.push(ControlChange {
            control: Control::Key(usage),
            pressed,
        });
    }

    fn key(&self, usage: u16, pressed: bool) {
        self.host(Control::Key(usage), pressed);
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
