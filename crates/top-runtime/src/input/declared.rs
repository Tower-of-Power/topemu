// SPDX-License-Identifier: MPL-2.0
//! Host sampling of the devices that declare their controls (ADR-0065 §5).
//!
//! One latch serves every declared device, on any port or socket. It has no
//! family branch: ranges, bits and slots come from the declaration, and only
//! integers in the guest's units leave this module.
//!
//! # Rules
//!
//! 1. A device gets at most one event per field, and only when its sample
//!    differs from the last one the session accepted or has motion. After a
//!    load it always gets one.
//! 2. An event that is not accepted changes nothing here, so the next field
//!    sends the sample again, with its motion.
//! 3. The position of a control that stays lives here with its fraction. After
//!    a load, a rewind, a movie or a device change it is read again from the
//!    machine.
//! 4. Speeds are per guest field. Fast forward does not change them.
//! 5. A session with a declared device takes all its input here. Its pointer
//!    goes out in every field as a `Gun` event, for each port that declares
//!    one and for port 0 of a session with a contact pointer.
//!    A device with a light probe gets the light at that pointer as a level of
//!    its own sample ([`Input::observe_light`]).
//! 6. The declared keys of a device are read in [`keys`], beside its controls.
//! 7. The host can place a control that stays, set a latching switch, or press a
//!    button for [`TAP_FIELDS`] fields, from a panel ([`Input::set_control`]).
//!    It acts with the next sample, and a source moves the control again from
//!    there. After a load, what was asked before it is forgotten.
//! 8. A control with a travel limit goes towards its sources by at most that
//!    many counts in each field, from the value that the session accepted last.
//!    It sends until it arrives, also when no source changes. After a load it
//!    goes on from the value of the machine.
//!
//! # Default bindings
//!
//! They come from the hints. A stick axis and a knob also take the direction
//! or shoulder buttons that the device leaves free, so that a player without
//! sticks can use them. Buttons bring the keys of the `RetroPad` layout, and a
//! second direction pad has [`SECOND_PAD_KEYS`] for the first player. A
//! stick places a control that stays; it turns it only when the player asks
//! (decision Q5). The console's own knobs have no default: the first player's
//! sticks belong to the device in the port.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use top_host_api::controls::{
    AXES, Axis, ControlKind, ControlSpec, DeviceControls, DeviceInput, Direction, Hint, Rest, Side,
};
use top_host_api::{
    DeviceKeys, DevicePath, EventError, FrameRef, GunInput, HostEvent, HostEventKind, PortSet,
    Time, TrackballInput,
};

use super::{
    Binding, Button, Control, ControlChange, HOST_BUTTONS, Input, Layout, Port, STICK_DEAD_ZONE,
    StickCalibration, Sticks, Triggers, apply_change, calibration::PADS,
};
use crate::HostPointer;

pub mod edit;
mod keys;
pub(crate) use keys::PickingSlots;
pub use keys::{KeyPickerState, KeyPickers};

/// The first player's keys for a second direction pad: T, G, F and H, in the
/// order up, down, left, right. They are no key of either player's pad and no
/// default shortcut.
pub const SECOND_PAD_KEYS: [u16; 4] = [0x17, 0x0a, 0x09, 0x0b];

/// Ports looked at for declared devices.
const PORTS: u32 = 8;
/// Sockets looked at on each unit.
const SOCKETS: u8 = 8;
/// Fields a control needs from one end to the other at full speed.
const SWEEP_FIELDS: f64 = 60.0;
/// Fields a relative control needs for one turn at full speed.
const TURN_FIELDS: f64 = 30.0;
/// Guest counts that a held direction gives in each field ([`AxisBinding::counts`]).
const DIRECTION_COUNTS: f64 = 6.0;
/// Mouse counts from one end of an absolute control to the other.
const MOUSE_SWEEP: f64 = 1024.0;
/// Mouse counts of one turn of a relative control.
const MOUSE_TURN: f64 = 200.0;
/// What a position moved by the mouse keeps in each field without motion.
const MOUSE_RETURN: f64 = 0.875;
/// Fields that a button pressed on a panel stays down: a click has no length of
/// its own. The firmware of the Channel F sees a press of one field at its
/// prompt (measured, 1 to 6 and 30 fields). Four, as on the panels of the Atari
/// consoles, also reach a program that polls in every second or third field.
const TAP_FIELDS: u8 = 4;
/// An action turns on at this part of the travel.
const PRESS: f64 = 0.5;
/// It turns off below this one.
const RELEASE: f64 = 0.4;

#[derive(Serialize, Deserialize)]
#[serde(remote = "Side")]
enum SideName {
    Left,
    Right,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Axis")]
enum AxisName {
    X,
    Y,
}

/// The host movement that drives an axis.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum AxisSource {
    #[default]
    None,
    Stick {
        slot: u8,
        #[serde(with = "SideName")]
        stick: Side,
        #[serde(with = "AxisName")]
        axis: Axis,
    },
    Trigger {
        slot: u8,
        #[serde(with = "SideName")]
        side: Side,
    },
    Mouse(#[serde(with = "AxisName")] Axis),
    MouseButton(u8),
    /// Two controls: towards `low` and towards `high`. One may be missing.
    Controls {
        low: Option<Control>,
        high: Option<Control>,
    },
    /// The light of the picture under the host pointer.
    PointerLight,
    /// The main button of the host pointer over the game.
    PointerPress,
}

#[allow(clippy::struct_excessive_bools)] // Independent settings of one source.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AxisBinding {
    pub source: AxisSource,
    #[serde(default)]
    pub invert: bool,
    /// Percent of travel.
    #[serde(default = "dead_zone")]
    pub dead_zone: u8,
    /// Percent; 100 is the declared scale.
    #[serde(default = "sensitivity")]
    pub sensitivity: u16,
    /// A stick turns the control instead of placing it.
    #[serde(default)]
    pub turn: bool,
    /// For an absolute control: it moves in guest counts. At a sensitivity of
    /// 100 a mouse count is one of them, and on a control that stays a held
    /// direction gives [`DIRECTION_COUNTS`] in each field. A control with a
    /// spring then keeps the place where the mouse left it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub counts: bool,
    /// A stick only has the ends: past half its travel it is at one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub digital: bool,
}

const fn dead_zone() -> u8 {
    STICK_DEAD_ZONE
}

const fn sensitivity() -> u16 {
    100
}

impl Default for AxisBinding {
    fn default() -> Self {
        Self {
            source: AxisSource::None,
            invert: false,
            dead_zone: dead_zone(),
            sensitivity: sensitivity(),
            turn: false,
            counts: false,
            digital: false,
        }
    }
}

impl From<AxisSource> for AxisBinding {
    fn from(source: AxisSource) -> Self {
        Self {
            source,
            ..Self::default()
        }
    }
}

/// One thing on the host that drives a declared control. On an axis, a plain
/// control pushes towards its high end.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum HostSource {
    Control(Control),
    Axis(AxisBinding),
}

impl HostSource {
    /// The host controller that it reads.
    pub(super) fn slot(self) -> Option<u8> {
        match self {
            Self::Control(control) => control.slot(),
            Self::Axis(binding) => match binding.source {
                AxisSource::Stick { slot, .. } | AxisSource::Trigger { slot, .. } => Some(slot),
                AxisSource::Controls { low, high } => {
                    [low, high].into_iter().flatten().find_map(Control::slot)
                }
                AxisSource::None
                | AxisSource::Mouse(_)
                | AxisSource::MouseButton(_)
                | AxisSource::PointerLight
                | AxisSource::PointerPress => None,
            },
        }
    }

    /// Whether this source reads the exact host control `target`.
    pub(super) fn uses(self, target: Control) -> bool {
        match self {
            Self::Control(control) => control == target,
            Self::Axis(binding) => match binding.source {
                AxisSource::Controls { low, high } => low == Some(target) || high == Some(target),
                _ => false,
            },
        }
    }
}

/// The settings name of one declared control.
#[must_use]
pub fn option_key(path: DevicePath, device: &str, control: &str) -> String {
    format!("input.{}", row_key(path, device, control))
}

/// The legacy settings name of a key moved from a pre-ADR-0067 [`Profile`]
/// table, when one exists (ADR-0067 §10).
#[must_use]
pub fn legacy_key_option(device: &str, path: DevicePath, code: u8) -> Option<String> {
    if (device == top_session::odyssey2::KEYBOARD.key || device == top_session::SC_KEYBOARD.key)
        && path == DevicePath::CONSOLE
    {
        return Some(format!("input.{device}.0.{code}"));
    }
    if device == top_session::jag::KEYPAD.key && path.sockets == [0; 3] && path.port < 2 {
        return Some(format!(
            "input.{device}.{}.{}",
            path.port,
            u16::from(code) + 16
        ));
    }
    None
}

/// Map a pre-ADR-0067 numeric key setting (`input.<device>.<port>.<action>`)
/// to its declared `row_key`, when the device moved to declared keys.
fn legacy_key_row(device: &str, place: &str, control: &str) -> Option<String> {
    if place == "0"
        && (device == top_session::odyssey2::KEYBOARD.key || device == top_session::SC_KEYBOARD.key)
    {
        let keys = if device == top_session::odyssey2::KEYBOARD.key {
            &top_session::odyssey2::KEYBOARD
        } else {
            &top_session::SC_KEYBOARD
        };
        let code: u8 = control.parse().ok()?;
        let spec = keys.keys.iter().find(|spec| spec.code == code)?;
        return Some(row_key(DevicePath::CONSOLE, device, spec.key));
    }
    if device == top_session::jag::KEYPAD.key
        && let Ok(port) = place.parse::<u32>()
        && port < 2
    {
        let action: u16 = control.parse().ok()?;
        let code = u8::try_from(action.checked_sub(16)?).ok()?;
        let spec = top_session::jag::KEYPAD
            .keys
            .iter()
            .find(|spec| spec.code == code)?;
        return Some(row_key(DevicePath::port(port), device, spec.key));
    }
    None
}

fn row_key(path: DevicePath, device: &str, control: &str) -> String {
    use std::fmt::Write as _;
    let mut place = if path.port == DevicePath::CONSOLE.port {
        "console".to_owned()
    } else {
        path.port.to_string()
    };
    for socket in path.sockets.into_iter().take_while(|&socket| socket != 0) {
        let _ = write!(place, "-{socket}");
    }
    format!("{device}.{place}.{control}")
}

/// The last part of the settings name of the strength of a device's motors.
const VIBRATION: &str = "vibration";
/// The strength that the machine asks for, in percent.
pub const FULL_VIBRATION: u8 = 100;
/// The last part of the settings name of a declared keyboard's layout mode.
const LAYOUT: &str = "layout";
/// The last part of the settings name of a declared keyboard's typing-mode start.
const TYPING: &str = "typing";
/// The last part of the settings name of a declared keypad's picker button.
const PICKER: &str = "picker";

/// How the host keyboard maps to a declared keyboard (ADR-0067 §4.4, §7).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum KeyLayout {
    #[default]
    Position,
    Character,
}

/// How typing mode starts for a declared keyboard (ADR-0067 §4.2, §7).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TypingStart {
    #[default]
    Menu,
    Start,
}

/// The settings name of the strength of the motors of one device.
#[must_use]
pub fn vibration_key(path: DevicePath, device: &str) -> String {
    option_key(path, device, VIBRATION)
}

/// The settings name of a declared keyboard's layout mode (ADR-0067 §7).
#[must_use]
pub fn layout_key(path: DevicePath, device: &str) -> String {
    option_key(path, device, LAYOUT)
}

/// The settings name of a declared keyboard's typing-mode start (ADR-0067 §7).
#[must_use]
pub fn typing_key(path: DevicePath, device: &str) -> String {
    option_key(path, device, TYPING)
}

/// The settings name of a declared keypad's key-picker binding (ADR-0067 §7).
#[must_use]
pub fn picker_key(path: DevicePath, device: &str) -> String {
    option_key(path, device, PICKER)
}

/// The settings name of the recorded travel of one stick. It belongs to the
/// controller, not to a device of the machine.
#[must_use]
pub fn calibration_key(slot: u8, stick: Side) -> String {
    let side = match stick {
        Side::Left => "left",
        Side::Right => "right",
    };
    format!("stick.{slot}.{side}.calibration")
}

/// The recorded travel of the sticks, by controller, left then right.
#[derive(Clone, Debug, Default, PartialEq)]
struct Calibrations([[Option<StickCalibration>; 2]; PADS]);

impl Calibrations {
    fn of(&self, slot: u8, stick: Side) -> StickCalibration {
        self.0
            .get(usize::from(slot))
            .and_then(|pad| pad[stick as usize])
            .unwrap_or_default()
    }

    /// Take one setting. Returns whether it is a usable record.
    fn read(&mut self, key: &str, value: &str) -> bool {
        for (slot, pad) in (0..).zip(&mut self.0) {
            for (stick, record) in [Side::Left, Side::Right].into_iter().zip(pad) {
                if key == calibration_key(slot, stick) {
                    *record = StickCalibration::from_setting(value);
                    return record.is_some();
                }
            }
        }
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DeviceSetting {
    Vibration(u8),
    Layout(KeyLayout),
    Typing(TypingStart),
    Picker(Option<Control>),
}

/// The stored bindings of the declared controls and keys, the travel of the
/// sticks that drive them, the strength of the motors in percent, and the
/// keyboard/keypad settings of ADR-0067 §7. A control or key without a row here
/// has its default bindings, and a device its full strength.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeclaredBindings {
    pub(super) rows: BTreeMap<String, Vec<HostSource>>,
    legacy_rows: BTreeMap<String, Vec<HostSource>>,
    calibrations: Calibrations,
    settings: BTreeMap<String, DeviceSetting>,
}

impl DeclaredBindings {
    /// Take one setting. Its value is one source, a list of them, or `null`
    /// for a control without any. Returns whether it is such a setting.
    pub fn read(&mut self, key: &str, value: &str) -> bool {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Row {
            Many(Vec<HostSource>),
            One(Option<HostSource>),
        }
        let Some(name) = key.strip_prefix("input.") else {
            return key.starts_with("stick.") && self.calibrations.read(key, value);
        };
        let mut parts = name.split('.');
        let (Some(device), Some(place), Some(control), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return false;
        };
        // Reserved words (ADR-0065 §11, ADR-0067 §7): no control or key uses them.
        if control == VIBRATION {
            let strength = value.parse().ok().filter(|&value| value <= FULL_VIBRATION);
            return strength.is_some_and(|strength| {
                self.settings
                    .insert(name.to_owned(), DeviceSetting::Vibration(strength));
                true
            });
        }
        if control == LAYOUT {
            let layout = match value {
                "position" => KeyLayout::Position,
                "character" => KeyLayout::Character,
                _ => return false,
            };
            self.settings
                .insert(name.to_owned(), DeviceSetting::Layout(layout));
            return true;
        }
        if control == TYPING {
            let start = match value {
                "start" => TypingStart::Start,
                "menu" => TypingStart::Menu,
                _ => return false,
            };
            self.settings
                .insert(name.to_owned(), DeviceSetting::Typing(start));
            return true;
        }
        if control == PICKER {
            let Ok(picker) = serde_json::from_str::<Option<Control>>(value) else {
                return false;
            };
            // South confirms the picked key, so it cannot be the hold button.
            if matches!(picker, Some(Control::Gamepad(_, Button::B))) {
                return false;
            }
            self.settings
                .insert(name.to_owned(), DeviceSetting::Picker(picker));
            return true;
        }
        // An action of the older settings is a number. Devices that moved to
        // declared keys read their legacy numeric bindings when the new named
        // key is absent (ADR-0067 §10).
        if !control.bytes().any(|byte| byte.is_ascii_lowercase()) {
            let Some(target) = legacy_key_row(device, place, control) else {
                return false;
            };
            let Ok(row) = serde_json::from_str(value) else {
                return false;
            };
            let row = match row {
                Row::Many(row) => row,
                Row::One(row) => row.into_iter().collect(),
            };
            self.legacy_rows.insert(target, row);
            return true;
        }
        let Ok(row) = serde_json::from_str(value) else {
            return false;
        };
        let row = match row {
            Row::Many(row) => row,
            Row::One(row) => row.into_iter().collect(),
        };
        self.rows.insert(name.to_owned(), row);
        true
    }

    /// Overlay a higher-precedence layer (such as per-game overrides) on top of
    /// this layer. Any row set in `higher` — whether under its new declared key
    /// or a legacy numeric key — replaces any row in `self`; within `higher`
    /// itself, new declared keys still win over legacy ones.
    pub fn overlay(&mut self, higher: Self) {
        for (key, row) in higher.legacy_rows {
            if !higher.rows.contains_key(&key) {
                self.rows.remove(&key);
                self.legacy_rows.insert(key, row);
            }
        }
        for (key, row) in higher.rows {
            self.legacy_rows.remove(&key);
            self.rows.insert(key, row);
        }
        self.settings.extend(higher.settings);
        for (dst, src) in self.calibrations.0.iter_mut().zip(higher.calibrations.0) {
            for (dst, src) in dst.iter_mut().zip(src) {
                if src.is_some() {
                    *dst = src;
                }
            }
        }
    }

    pub(super) fn get_row(&self, key: &str) -> Option<&Vec<HostSource>> {
        self.rows.get(key).or_else(|| self.legacy_rows.get(key))
    }

    /// The stored sources of a control or key. `None` leaves it its default ones.
    #[must_use]
    pub fn row(&self, path: DevicePath, device: &str, control: &str) -> Option<&[HostSource]> {
        self.get_row(&row_key(path, device, control))
            .map(Vec::as_slice)
    }

    /// The strength of the motors of a device, in percent.
    #[must_use]
    pub fn vibration(&self, path: DevicePath, device: &str) -> u8 {
        match self.settings.get(&row_key(path, device, VIBRATION)) {
            Some(&DeviceSetting::Vibration(strength)) => strength,
            _ => FULL_VIBRATION,
        }
    }

    /// The layout mode of a declared keyboard (ADR-0067 §7).
    #[must_use]
    pub fn key_layout(&self, path: DevicePath, device: &str) -> KeyLayout {
        match self.settings.get(&row_key(path, device, LAYOUT)) {
            Some(&DeviceSetting::Layout(layout)) => layout,
            _ => KeyLayout::default(),
        }
    }

    /// How typing mode starts for a declared keyboard (ADR-0067 §7).
    #[must_use]
    pub fn typing_start(&self, path: DevicePath, device: &str) -> TypingStart {
        match self.settings.get(&row_key(path, device, TYPING)) {
            Some(&DeviceSetting::Typing(start)) => start,
            _ => TypingStart::default(),
        }
    }

    /// The stored key-picker binding of a device, if overridden (`Some(None)` is
    /// explicitly unbound; `None` uses the default).
    #[must_use]
    pub fn picker(&self, path: DevicePath, device: &str) -> Option<Option<Control>> {
        match self.settings.get(&row_key(path, device, PICKER)) {
            Some(&DeviceSetting::Picker(picker)) => Some(picker),
            _ => None,
        }
    }
}

/// A device that declares controls, keys or both, at the cut of a field.
#[derive(Clone, Debug)]
pub(crate) struct Declared {
    pub(crate) path: DevicePath,
    pub(crate) controls: Option<&'static DeviceControls>,
    /// Alternate defaults, independent of which device is plugged in.
    pub(crate) hints: Option<&'static DeviceControls>,
    pub(crate) keys: Option<&'static DeviceKeys>,
    pub(crate) state: Option<DeviceInput>,
}

/// The declared devices of a session: the console first, then each port with
/// the units plugged into it.
pub(crate) fn declared_devices(ports: &dyn PortSet) -> Vec<Declared> {
    fn visit(ports: &dyn PortSet, path: DevicePath, found: &mut Vec<Declared>) {
        let (controls, keys) = (ports.controls(path), ports.keys(path));
        if controls.is_some() || keys.is_some() {
            found.push(Declared {
                path,
                controls,
                hints: ports.binding_hints(path),
                keys,
                state: ports.device_state(path),
            });
        }
        let Some(depth) = path.sockets.iter().position(|&socket| socket == 0) else {
            return;
        };
        for socket in 1..=SOCKETS {
            let mut inner = path;
            inner.sockets[depth] = socket;
            if !ports.socket_devices(inner).is_empty() {
                visit(ports, inner, found);
            }
        }
    }
    let mut found = Vec::new();
    for port in [DevicePath::CONSOLE.port].into_iter().chain(0..PORTS) {
        visit(ports, DevicePath::port(port), &mut found);
    }
    found
}

/// The unit that holds this one.
fn parent(path: DevicePath) -> Option<DevicePath> {
    let last = path.sockets.iter().rposition(|&socket| socket != 0)?;
    let mut outer = path;
    outer.sockets[last] = 0;
    Some(outer)
}

/// The host player of each device. A port has the player of its number, or a
/// later one when a multitap before it holds more. The console and a device
/// with a pointer belong to the first player, who has the mouse. A unit in a
/// declared device belongs to the player of that device.
fn players(devices: &[Declared]) -> Vec<u8> {
    let mut next = 0;
    let mut players: Vec<u8> = Vec::with_capacity(devices.len());
    for device in devices {
        let controls = device.controls.map_or(&[][..], |device| device.controls);
        let points = controls.iter().any(|control| {
            matches!(control.kind, ControlKind::Pointer { .. }) || sees_light(control)
        });
        let held = parent(device.path)
            .and_then(|outer| devices.iter().position(|other| other.path == outer))
            .and_then(|outer| players.get(outer).copied());
        let player = if let Some(player) = held {
            player
        } else if points
            || device.path == DevicePath::CONSOLE
            || controls.is_empty() && device.keys.is_none()
        {
            0
        } else {
            let player = next.max(u8::try_from(device.path.port).unwrap_or(u8::MAX));
            next = player.saturating_add(1);
            player
        };
        players.push(player);
    }
    players
}

/// Host controller slot for a keys-only non-console device whose pad buttons
/// still come from `older` bindings (such as Jaguar pads and Team Tap sockets).
fn older_key_slot(path: DevicePath, older: &[Binding]) -> u8 {
    let port = u8::try_from(path.port).unwrap_or(u8::MAX);
    if path.sockets[0] > 1 {
        return top_host_api::multitap_pad(port, path.sockets[0] - 1, false);
    }
    let side = match port {
        0 => Some(Port::One),
        1 => Some(Port::Two),
        _ => None,
    };
    side.and_then(|side| {
        older.iter().find_map(|binding| match binding.control {
            Control::Gamepad(slot, _) if binding.port == side => Some(slot),
            _ => None,
        })
    })
    .unwrap_or(port)
}

/// Positional column rank for a keys-only non-console device on a mixed family:
/// direct port or first tap socket uses `port`, while tap sockets 2..4 use
/// `multitap_pad(port, socket - 1, false)` so Port 1 and Port 2 keep the two
/// keyboard columns even when a Team Tap is plugged in or pads are remapped.
fn older_key_rank(path: DevicePath) -> u8 {
    let port = u8::try_from(path.port).unwrap_or(u8::MAX);
    if path.sockets[0] > 1 {
        top_host_api::multitap_pad(port, path.sockets[0] - 1, false)
    } else {
        port
    }
}

/// Whether `device` is a keys-only port or socket whose pad buttons live in
/// `older` bindings rather than in declared [`DeviceControls`].
fn follows_older_pad(device: &Declared, older: &[Binding]) -> bool {
    !older.is_empty()
        && device.controls.is_none()
        && device.keys.is_some()
        && device.path != DevicePath::CONSOLE
}

/// Host controller slot of each device's keys: identical to [`players`] except
/// for keys-only mixed-family ports and multitap sockets, which follow their
/// pad's controller slot from `older` (and `multitap_pad` for sockets 2..4).
fn key_players(devices: &[Declared], older: &[Binding]) -> Vec<u8> {
    let mut result = players(devices);
    for (device, player) in devices.iter().zip(&mut result) {
        if follows_older_pad(device, older) {
            *player = older_key_slot(device.path, older);
        }
    }
    result
}

/// Positional rank used to assign the two default quick-key keyboard columns
/// (ADR-0067 §4.3).
fn key_column_ranks(devices: &[Declared], older: &[Binding]) -> Vec<u8> {
    let mut result = players(devices);
    for (device, rank) in devices.iter().zip(&mut result) {
        if follows_older_pad(device, older) {
            *rank = older_key_rank(device.path);
        }
    }
    result
}

/// What a player has to give to a device.
struct Seat {
    player: u8,
    /// The player's keys, by pad button.
    keys: Vec<super::Binding>,
    /// Pad buttons that a control or a key of the device has.
    taken: BTreeSet<Button>,
}

impl Seat {
    fn new(controls: &DeviceControls, keys: Option<&DeviceKeys>, player: u8) -> Self {
        let port = [Port::One, Port::Two].get(usize::from(player)).copied();
        Self {
            player,
            keys: Layout::Libretro
                .defaults()
                .into_iter()
                .filter(|row| Some(row.port) == port && row.control.is_key())
                .collect(),
            taken: controls
                .controls
                .iter()
                .map(|control| control.hint)
                .chain(
                    keys.into_iter()
                        .flat_map(|keys| keys.keys)
                        .map(|key| key.hint),
                )
                .filter_map(|hint| HOST_BUTTONS.get(usize::from(hint.pad()?)).copied())
                .collect(),
        }
    }

    fn pad(&self, button: Button) -> Control {
        Control::Gamepad(self.player, button)
    }

    fn key(&self, button: Button) -> Option<Control> {
        self.keys
            .iter()
            .find(|row| row.button == button)
            .map(|row| row.control)
    }

    /// The pad button and its key.
    fn button(&self, button: Button) -> Vec<HostSource> {
        [Some(self.pad(button)), self.key(button)]
            .into_iter()
            .flatten()
            .map(HostSource::Control)
            .collect()
    }

    /// Two buttons the device leaves free, as an axis.
    fn spare(&mut self, low: Button, high: Button) -> Vec<HostSource> {
        if self.taken.contains(&low) || self.taken.contains(&high) {
            return Vec::new();
        }
        self.taken.extend([low, high]);
        [
            Some((self.pad(low), self.pad(high))),
            self.key(low).zip(self.key(high)),
        ]
        .into_iter()
        .flatten()
        .map(|(low, high)| {
            let (low, high) = (Some(low), Some(high));
            HostSource::Axis(AxisSource::Controls { low, high }.into())
        })
        .collect()
    }

    fn stick(&self, stick: Side, axis: Axis) -> AxisBinding {
        AxisSource::Stick {
            slot: self.player,
            stick,
            axis,
        }
        .into()
    }

    /// The mouse, which only the first player has.
    fn mouse(&self, axis: Axis) -> Option<HostSource> {
        (self.player == 0).then(|| HostSource::Axis(AxisSource::Mouse(axis).into()))
    }
}

const fn directions(axis: Axis) -> (Button, Button) {
    match axis {
        Axis::X => (Button::Left, Button::Right),
        Axis::Y => (Button::Up, Button::Down),
    }
}

/// The first attached device with this declaration can own a shared source.
fn first_of_kind(devices: &[Declared], device: &Declared) -> bool {
    devices
        .iter()
        .find(|other| other.controls == device.controls)
        .is_some_and(|first| first.path == device.path)
}

/// What the rows of an older binding table give one control of the device in
/// `port`: a pair for each two controls that push its axis to one end and the
/// other. Every pair is `like` this one. It is for the defaults of a device
/// whose family still has such a table (ADR-0065 §5).
pub(crate) fn older_pairs(
    older: &[Binding],
    port: u32,
    [low, high]: [Button; 2],
    like: AxisBinding,
) -> Vec<HostSource> {
    let mut pairs = Vec::new();
    for pads in [true, false] {
        let mut ends = [low, high].map(|button| {
            older_controls(older, port, button)
                .filter(move |control| matches!(control, Control::Gamepad(..)) == pads)
        });
        loop {
            let [low, high] = ends.each_mut().map(Iterator::next);
            if low.is_none() && high.is_none() {
                break;
            }
            pairs.push(HostSource::Axis(AxisBinding {
                source: AxisSource::Controls { low, high },
                ..like
            }));
        }
    }
    pairs
}

/// The controls that an older binding table has for one button of `port`.
pub(crate) fn older_controls(
    older: &[Binding],
    port: u32,
    button: Button,
) -> impl Iterator<Item = Control> {
    older
        .iter()
        .filter(move |row| row.port as u32 == port && row.button == button)
        .map(|row| row.control)
}

/// The default sources of every control, in declaration order. `older` is the
/// older binding table of the family, for a device that still follows it.
fn defaults(
    path: DevicePath,
    controls: &DeviceControls,
    keys: Option<&DeviceKeys>,
    player: u8,
    first: bool,
    older: &[Binding],
) -> Vec<Vec<HostSource>> {
    let mut seat = Seat::new(controls, keys, player);
    let left_stick = controls
        .controls
        .iter()
        .any(|control| matches!(control.hint, Hint::Stick { index: 0, .. }));
    let light = has_light_probe(controls);
    let mut knobs = [Axis::X, Axis::Y].into_iter();
    controls
        .controls
        .iter()
        .map(|control| {
            if let Some(row) = crate::family::FAMILIES.iter().find_map(|(_, family)| {
                family.control_defaults(path, controls, control, first, older)
            }) {
                return row;
            }
            let mut row = Vec::new();
            match control.hint {
                // The hand that aims fires. A pad button or a key would be one
                // that the first player's pad has too.
                Hint::Pad(0) if light => {
                    row.push(HostSource::Axis(AxisSource::PointerPress.into()));
                }
                Hint::Pad(id) | Hint::Starts(id) => {
                    if let Some(&button) = HOST_BUTTONS.get(usize::from(id)) {
                        row = seat.button(button);
                    }
                }
                Hint::SecondPad(direction) => {
                    let (axis, invert) = match direction {
                        Direction::Up => (Axis::Y, true),
                        Direction::Down => (Axis::Y, false),
                        Direction::Left => (Axis::X, true),
                        Direction::Right => (Axis::X, false),
                    };
                    row.push(HostSource::Axis(AxisBinding {
                        invert,
                        ..seat.stick(Side::Right, axis)
                    }));
                    if player == 0 {
                        let key = SECOND_PAD_KEYS[direction as usize];
                        row.push(HostSource::Control(Control::Key(key)));
                    }
                }
                Hint::Stick { index, axis } => {
                    if let Some(&side) = [Side::Left, Side::Right].get(usize::from(index)) {
                        row.push(HostSource::Axis(seat.stick(side, axis)));
                    }
                    if matches!(control.kind, ControlKind::Relative { .. }) {
                        row.extend(seat.mouse(axis));
                    }
                    let (low, high) = if index == 0 {
                        directions(axis)
                    } else {
                        (Button::L, Button::R)
                    };
                    row.extend(seat.spare(low, high));
                }
                Hint::Trigger(side) => {
                    row.push(HostSource::Axis(
                        AxisSource::Trigger { slot: player, side }.into(),
                    ));
                    let button = match side {
                        Side::Left => Button::L,
                        Side::Right => Button::R,
                    };
                    if seat.taken.insert(button) {
                        row.extend(seat.button(button));
                    }
                }
                // The sticks and the mouse belong to the devices in the ports.
                Hint::Knob | Hint::Spin if path != DevicePath::CONSOLE => {
                    if let Some(axis) = knobs.next() {
                        if !left_stick {
                            row.push(HostSource::Axis(seat.stick(Side::Left, axis)));
                        }
                        row.extend(seat.mouse(axis));
                        let (low, high) = directions(axis);
                        row.extend(seat.spare(low, high));
                    }
                }
                Hint::Light => row.push(HostSource::Axis(AxisSource::PointerLight.into())),
                Hint::Knob | Hint::Spin | Hint::None | Hint::StartKey => {}
            }
            row
        })
        .collect()
}

const fn sees_light(control: &ControlSpec) -> bool {
    matches!(control.hint, Hint::Light)
}

/// Whether a device measures the light at the host pointer. The host then
/// publishes its pointer on [`top_gfx::LIGHT_SURFACE`] as [`InputProvider::gun`].
///
/// [`InputProvider::gun`]: super::InputProvider::gun
#[must_use]
pub fn has_light_probe(controls: &DeviceControls) -> bool {
    controls.controls.iter().any(sees_light)
}

/// Whether the control keeps its place without the player: a panel can set it.
#[must_use]
pub const fn stays(kind: ControlKind) -> bool {
    matches!(
        kind,
        ControlKind::Action { latching: true, .. }
            | ControlKind::Absolute {
                rest: Rest::Stays,
                ..
            }
    )
}

/// The guest value of a host fraction from -1 to 1. Zero is the rest of a
/// control that has one; the ends are `low` and `high`.
fn quantise(value: f64, low: i32, high: i32, rest: Rest) -> i32 {
    let value = value.clamp(-1.0, 1.0);
    let (low, high) = (f64::from(low), f64::from(high));
    let place = match rest {
        Rest::Springs(rest) => {
            let rest = f64::from(rest);
            let end = if value < 0.0 { low } else { high };
            rest + (end - rest) * value.abs()
        }
        Rest::Stays => low + (high - low) * f64::midpoint(value, 1.0),
    };
    whole(place.round())
}

/// The value `most` counts from `at` on the way to `target`, or `target`.
fn towards(at: i32, target: i32, most: u16) -> i32 {
    let most = i32::from(most);
    if at < target {
        at.saturating_add(most).min(target)
    } else {
        at.saturating_sub(most).max(target)
    }
}

/// The host fraction of a guest value on a control that stays.
fn fraction(value: i32, low: i32, high: i32) -> f64 {
    let (low, high) = (f64::from(low), f64::from(high));
    (f64::from(value) - low) / (high - low) * 2.0 - 1.0
}

#[allow(clippy::cast_possible_truncation)] // Whole, and saturated at the ends.
fn whole(value: f64) -> i32 {
    value as i32
}

/// What one source says in this field.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reading {
    /// The place of a stick, -1 to 1.
    Lean(f64),
    /// The travel of a trigger, 0 to 1, or to -1 when inverted.
    Pull(f64),
    /// The end that the buttons hold: -1, 0 or 1. The sensitivity is for a
    /// control that they turn.
    Held { end: f64, sensitivity: f64 },
    /// Mouse counts since the last field.
    Motion(f64),
}

impl Reading {
    /// The part of the whole travel, or of a turn, that a control moves in
    /// one field: at full speed it takes `fields`, and `counts` of the mouse.
    fn motion(self, fields: f64, counts: f64) -> f64 {
        match self {
            Self::Lean(speed) | Self::Pull(speed) => speed / fields,
            Self::Held { end, sensitivity } => end * sensitivity / fields,
            Self::Motion(moved) => moved / counts,
        }
    }
}

/// What a light probe at the host pointer sees in this field.
#[derive(Clone, Copy, Debug, Default)]
struct Probe {
    light: u16,
    aim: GunInput,
}

/// The host's controls in one field.
struct Host<'a> {
    pressed: &'a BTreeSet<Control>,
    /// Controls that went down since the last field, released again or not.
    edges: &'a BTreeSet<Control>,
    sticks: Sticks,
    triggers: Triggers,
    mouse: TrackballInput,
    probe: Probe,
    calibrations: &'a Calibrations,
    controllers: Controllers,
    /// Controller slots currently holding a key picker open stay neutral (§5.3).
    picking: PickingSlots,
}

/// The host controller in each slot. A route of the bench may put any
/// controller in any slot, and the travel of a stick belongs to the controller.
#[derive(Clone, Copy, Debug)]
struct Controllers([u8; PADS]);

impl Default for Controllers {
    fn default() -> Self {
        Self([0, 1, 2, 3])
    }
}

impl Controllers {
    fn of(self, slot: u8) -> u8 {
        self.0.get(usize::from(slot)).copied().unwrap_or(slot)
    }
}

impl Host<'_> {
    fn on(&self, control: Control) -> bool {
        self.pressed.contains(&control) || self.edges.contains(&control)
    }

    fn read(&self, source: HostSource) -> Reading {
        let binding = match source {
            HostSource::Control(control) => {
                return Reading::Held {
                    end: f64::from(u8::from(self.on(control))),
                    sensitivity: 1.0,
                };
            }
            HostSource::Axis(binding) => binding,
        };
        let sign = if binding.invert { -1.0 } else { 1.0 };
        let sensitivity = f64::from(binding.sensitivity) / 100.0;
        let scale = sensitivity * sign;
        match binding.source {
            AxisSource::None => Reading::Lean(0.0),
            AxisSource::Stick { slot, stick, axis } => {
                if self.picking.contains(slot) {
                    return Reading::Lean(0.0);
                }
                let [lx, ly, rx, ry] = self
                    .sticks
                    .get(usize::from(slot))
                    .copied()
                    .unwrap_or_default();
                let raw = match stick {
                    Side::Left => [lx, ly],
                    Side::Right => [rx, ry],
                };
                let [x, y] = self
                    .calibrations
                    .of(self.controllers.of(slot), stick)
                    .shape(raw, binding.dead_zone);
                let value = match axis {
                    Axis::X => x,
                    Axis::Y => y,
                };
                let mut value = f64::from(value);
                if binding.digital {
                    value = (value / PRESS).trunc().clamp(-1.0, 1.0);
                }
                Reading::Lean((value * scale).clamp(-1.0, 1.0))
            }
            AxisSource::Trigger { slot, side } => {
                if self.picking.contains(slot) {
                    return Reading::Pull(0.0);
                }
                let [left, right] = self
                    .triggers
                    .get(usize::from(slot))
                    .copied()
                    .unwrap_or_default();
                let raw = match side {
                    Side::Left => left,
                    Side::Right => right,
                };
                let travel = (f64::from(raw) / f64::from(i16::MAX)).clamp(0.0, 1.0);
                let dead = f64::from(binding.dead_zone.min(90)) / 100.0;
                let travel = ((travel - dead) / (1.0 - dead)).max(0.0);
                Reading::Pull((travel * scale).clamp(-1.0, 1.0))
            }
            AxisSource::Mouse(axis) => {
                let [x, y] = self.mouse.delta;
                let counts = match axis {
                    Axis::X => x,
                    Axis::Y => y,
                };
                Reading::Motion(f64::from(counts) * scale)
            }
            AxisSource::MouseButton(bit) => {
                let held =
                    self.mouse.buttons & 1_u8.checked_shl(bit.into()).unwrap_or_default() != 0;
                Reading::Held {
                    end: f64::from(u8::from(held)),
                    sensitivity,
                }
            }
            // A quotient of 16-bit numbers: the quantiser gives the level back.
            AxisSource::PointerLight => {
                let level = f64::from(self.probe.light) / f64::from(u16::MAX);
                Reading::Pull((level * scale).clamp(-1.0, 1.0))
            }
            AxisSource::PointerPress => Reading::Held {
                end: sign * f64::from(self.probe.aim.buttons & 1),
                sensitivity,
            },
            AxisSource::Controls { low, high } => {
                let end = |control: Option<Control>| {
                    f64::from(u8::from(control.is_some_and(|control| self.on(control))))
                };
                Reading::Held {
                    end: sign * (end(high) - end(low)),
                    sensitivity,
                }
            }
        }
    }
}

/// One source of one control, with what it needs from the last field.
#[derive(Clone, Debug)]
struct Line {
    source: HostSource,
    /// Where a source that places a control was. It moves the control only
    /// when it moves itself, so that a loaded position stays.
    last: Option<f64>,
    /// Whether the source holds its action on.
    on: bool,
}

impl Line {
    fn new(source: HostSource) -> Self {
        Self {
            source,
            last: None,
            on: false,
        }
    }
}

#[derive(Clone, Debug)]
struct Device {
    path: DevicePath,
    controls: &'static DeviceControls,
    hints: Option<&'static DeviceControls>,
    keys: Option<&'static DeviceKeys>,
    player: u8,
    first: bool,
    /// The sources of each control, in declaration order.
    lines: Vec<Vec<Line>>,
    /// The sample the session accepted last.
    accepted: Option<DeviceInput>,
    /// By slot: the fraction of an absolute control, or the counts of a
    /// relative one that wait to be sent.
    held: [f64; AXES],
    latched: u32,
    /// By slot: where the machine has each axis. A control with a travel limit
    /// moves from there.
    at: [i32; AXES],
    /// What a panel asked for, by place in the declaration, for the next sample.
    asked: BTreeMap<usize, i32>,
    /// Fields left to the buttons that a panel pressed, by place too.
    tapped: BTreeMap<usize, u8>,
    /// Take the positions from the machine before the next sample.
    stale: bool,
}

impl Device {
    fn new(seen: &Declared, controls: &'static DeviceControls, player: u8, first: bool) -> Self {
        Self {
            path: seen.path,
            controls,
            hints: seen.hints,
            keys: seen.keys,
            player,
            first,
            lines: Vec::new(),
            accepted: None,
            held: [0.0; AXES],
            latched: 0,
            at: [0; AXES],
            asked: BTreeMap::new(),
            tapped: BTreeMap::new(),
            stale: true,
        }
    }

    fn is(&self, seen: &Declared, controls: &DeviceControls, player: u8) -> bool {
        self.path == seen.path
            && self.controls == controls
            && self.keys == seen.keys
            && self.player == player
    }

    fn defaults(&self, older: &[Binding]) -> Vec<Vec<HostSource>> {
        defaults(
            self.path,
            self.hints.unwrap_or(self.controls),
            self.keys,
            self.player,
            self.first,
            older,
        )
    }

    /// Turning the device changes defaults without unplugging it. Keep the
    /// previous position and press threshold of each source that still drives
    /// the same control, including every explicit binding.
    fn change_hints(
        &mut self,
        hints: Option<&'static DeviceControls>,
        bindings: &DeclaredBindings,
        older: &[Binding],
    ) {
        self.hints = hints;
        let defaults = self.defaults(older);
        let rows = self.controls.controls.iter().zip(&mut self.lines);
        for ((control, lines), sources) in rows.zip(defaults) {
            if bindings
                .row(self.path, self.controls.key, control.key)
                .is_some()
            {
                continue;
            }
            *lines = sources
                .into_iter()
                .map(|source| {
                    lines
                        .iter()
                        .find(|line| line.source == source)
                        .cloned()
                        .unwrap_or_else(|| Line::new(source))
                })
                .collect();
        }
    }

    fn bind(&mut self, bindings: &DeclaredBindings, older: &[Binding]) {
        let defaults = self.defaults(older);
        self.lines = self
            .controls
            .controls
            .iter()
            .zip(defaults)
            .map(|(control, defaults)| {
                bindings
                    .get_row(&row_key(self.path, self.controls.key, control.key))
                    .cloned()
                    .unwrap_or(defaults)
                    .into_iter()
                    .map(Line::new)
                    .collect()
            })
            .collect();
    }

    /// The host controller that plays the device: the first one that a control
    /// has.
    fn controller(&self) -> Option<u8> {
        self.lines
            .iter()
            .flatten()
            .find_map(|line| line.source.slot())
    }

    /// Take the positions the machine holds.
    fn recall(&mut self, state: Option<DeviceInput>) {
        self.stale = false;
        self.accepted = None;
        self.at = state
            .unwrap_or_else(|| neutral_device_input(self.controls, None))
            .axes;
        for line in self.lines.iter_mut().flatten() {
            line.last = None;
        }
        for (control, lines) in self.controls.controls.iter().zip(&self.lines) {
            match control.kind {
                ControlKind::Action {
                    bit,
                    latching: true,
                } => {
                    if let Some(state) = state {
                        self.latched = (self.latched & !(1 << bit)) | (state.actions & (1 << bit));
                    }
                }
                ControlKind::Absolute {
                    slot,
                    low,
                    high,
                    rest: Rest::Stays,
                    ..
                } => {
                    if let Some(state) = state {
                        let slot = usize::from(slot);
                        self.held[slot] = fraction(state.axes[slot], low, high);
                    }
                }
                // The hand on the mouse did not move with the machine.
                ControlKind::Absolute { .. } if lines.iter().any(left_by_mouse) => {}
                ControlKind::Absolute { slot, .. } | ControlKind::Relative { slot, .. } => {
                    self.held[usize::from(slot)] = 0.0;
                }
                ControlKind::Action { .. } | ControlKind::Pointer { .. } => {}
            }
        }
    }

    /// Put the controls where a panel asked for them.
    fn answer(&mut self) {
        for (place, value) in std::mem::take(&mut self.asked) {
            match self.controls.controls[place].kind {
                ControlKind::Action {
                    bit,
                    latching: true,
                } => {
                    self.latched = (self.latched & !(1 << bit)) | (u32::from(value != 0) << bit);
                }
                ControlKind::Action { .. } => {
                    if value != 0 {
                        self.tapped.insert(place, TAP_FIELDS);
                    }
                }
                ControlKind::Absolute {
                    slot, low, high, ..
                } => {
                    let value = value.clamp(low.min(high), low.max(high));
                    self.held[usize::from(slot)] = fraction(value, low, high);
                }
                ControlKind::Relative { .. } | ControlKind::Pointer { .. } => {}
            }
        }
    }

    fn sample(&mut self, host: &Host<'_>) -> DeviceInput {
        self.answer();
        let mut input = DeviceInput::default();
        self.tapped.retain(|&place, fields| {
            if let ControlKind::Action { bit, .. } = self.controls.controls[place].kind {
                input.actions |= 1 << bit;
            }
            *fields -= 1;
            *fields != 0
        });
        for (control, lines) in self.controls.controls.iter().zip(&mut self.lines) {
            match control.kind {
                ControlKind::Action { bit, latching } => {
                    let (level, pressed) = action(lines, host);
                    if latching {
                        self.latched ^= u32::from(pressed) << bit;
                        input.actions |= self.latched & (1 << bit);
                    } else {
                        input.actions |= u32::from(level) << bit;
                    }
                }
                ControlKind::Absolute {
                    slot,
                    low,
                    high,
                    rest,
                    travel,
                } => {
                    let slot = usize::from(slot);
                    let held = &mut self.held[slot];
                    let range = (f64::from(high) - f64::from(low)).abs();
                    let value = match rest {
                        Rest::Springs(_) => spring(lines, host, held, range),
                        Rest::Stays => {
                            stay(lines, host, held, range);
                            *held
                        }
                    };
                    let target = quantise(value, low, high, rest);
                    input.axes[slot] =
                        travel.map_or(target, |most| towards(self.at[slot], target, most));
                }
                ControlKind::Relative { slot, per_turn } => {
                    let slot = usize::from(slot);
                    self.held[slot] += turns(lines, host) * f64::from(per_turn);
                    input.axes[slot] = whole(self.held[slot].trunc());
                }
                ControlKind::Pointer { .. } => {}
            }
        }
        input
    }

    fn moves(&self, input: &DeviceInput) -> bool {
        self.controls.controls.iter().any(|control| {
            matches!(control.kind, ControlKind::Relative { slot, .. }
                if input.axes[usize::from(slot)] != 0)
        })
    }

    /// The session has the sample: its motion is spent, its levels are known.
    fn accept(&mut self, mut input: DeviceInput) {
        for control in self.controls.controls {
            if let ControlKind::Relative { slot, .. } = control.kind {
                let slot = usize::from(slot);
                self.held[slot] -= f64::from(std::mem::take(&mut input.axes[slot]));
            }
        }
        self.at = input.axes;
        self.accepted = Some(input);
    }
}

/// Whether an action is on, and whether it was pressed in this field.
fn action(lines: &mut [Line], host: &Host<'_>) -> (bool, bool) {
    let (mut level, mut pressed) = (false, false);
    for line in lines {
        let was = line.on;
        let (travel, again) = match (line.source, host.read(line.source)) {
            (HostSource::Control(control), Reading::Held { end, .. }) => {
                (end, host.edges.contains(&control))
            }
            (_, Reading::Lean(value) | Reading::Pull(value) | Reading::Held { end: value, .. }) => {
                (value, false)
            }
            (_, Reading::Motion(_)) => (0.0, false),
        };
        line.on = travel >= if was { RELEASE } else { PRESS };
        level |= line.on;
        pressed |= again || line.on && !was;
    }
    (level, pressed)
}

/// Whether the mouse moves a control with a spring in guest counts, and leaves
/// it where it is.
fn left_by_mouse(line: &Line) -> bool {
    matches!(line.source, HostSource::Axis(AxisBinding {
        source: AxisSource::Mouse(_), counts, ..
    }) if counts)
}

/// A control with a spring: the source that pushes it furthest wins, and of
/// equal ones the first.
#[allow(clippy::float_cmp)] // No motion is exactly zero.
fn spring(lines: &[Line], host: &Host<'_>, moved: &mut f64, range: f64) -> f64 {
    let mut furthest = 0.0_f64;
    let mut motion = 0.0;
    let remains = lines.iter().any(left_by_mouse);
    for line in lines {
        match host.read(line.source) {
            Reading::Lean(value) | Reading::Pull(value) | Reading::Held { end: value, .. } => {
                if value.abs() > furthest.abs() {
                    furthest = value;
                }
            }
            Reading::Motion(counts) if left_by_mouse(line) => {
                motion += counts * MOUSE_SWEEP / range;
            }
            Reading::Motion(counts) => motion += counts,
        }
    }
    *moved = if motion == 0.0 && remains {
        *moved
    } else if motion == 0.0 {
        // Under a thousandth no guest range shows it.
        Some(*moved * MOUSE_RETURN)
            .filter(|left| left.abs() > 0.001)
            .unwrap_or(0.0)
    } else {
        (*moved + motion * 2.0 / MOUSE_SWEEP).clamp(-1.0, 1.0)
    };
    if moved.abs() > furthest.abs() {
        *moved
    } else {
        furthest
    }
}

/// A control that stays where the player leaves it.
fn stay(lines: &mut [Line], host: &Host<'_>, place: &mut f64, range: f64) {
    let mut counts = 0.0;
    let mut held = [0.0_f64; 2];
    for line in lines {
        let reading = host.read(line.source);
        if let HostSource::Axis(binding) = line.source
            && binding.counts
        {
            match binding.source {
                AxisSource::Controls { low, high } => {
                    let directions = if binding.invert {
                        [high, low]
                    } else {
                        [low, high]
                    };
                    for (counts, control) in held.iter_mut().zip(directions) {
                        if control.is_some_and(|control| host.on(control)) {
                            *counts = counts
                                .max(DIRECTION_COUNTS * f64::from(binding.sensitivity) / 100.0);
                        }
                    }
                    continue;
                }
                AxisSource::Mouse(_) => {
                    counts += reading.motion(1.0, 1.0);
                    continue;
                }
                _ => {}
            }
        }
        let (turn, invert) = match line.source {
            HostSource::Axis(binding) => (binding.turn, binding.invert),
            HostSource::Control(_) => (true, false),
        };
        let to = match reading {
            Reading::Lean(value) if !turn => value,
            // Released is the low end, or the high one when inverted.
            Reading::Pull(value) if !turn => value * 2.0 + if invert { 1.0 } else { -1.0 },
            _ => {
                *place =
                    (*place + 2.0 * reading.motion(SWEEP_FIELDS, MOUSE_SWEEP)).clamp(-1.0, 1.0);
                continue;
            }
        };
        #[allow(clippy::float_cmp)] // The same host sample gives the same number.
        if line.last.replace(to).is_some_and(|last| last != to) {
            *place = to;
        }
    }
    let [low, high] = held;
    if low <= 0.0 || high <= 0.0 {
        counts += high - low;
    }
    *place = (*place + 2.0 * counts / range).clamp(-1.0, 1.0);
}

/// The turns of a relative control in this field.
fn turns(lines: &[Line], host: &Host<'_>) -> f64 {
    lines
        .iter()
        .map(|line| host.read(line.source).motion(TURN_FIELDS, MOUSE_TURN))
        .sum()
}

#[derive(Clone, Debug, Default)]
pub(super) struct State {
    /// The devices with controls.
    devices: Vec<Device>,
    keys: keys::State,
    bindings: DeclaredBindings,
    /// The older binding table, which some defaults follow.
    older: Vec<Binding>,
    /// Set for one sample, when a device has a probe.
    probe: Option<Probe>,
    controllers: Controllers,
}

impl State {
    /// Whether no device has controls. The session then has an older layout,
    /// also when a device has keys.
    pub(super) fn is_empty(&self) -> bool {
        self.devices.is_empty()
    }

    /// Whether the device in this port has controls.
    pub(super) fn holds(&self, port: u32) -> bool {
        self.devices
            .iter()
            .any(|device| device.path == DevicePath::port(port))
    }

    /// The first port with a device that takes the mouse.
    pub(super) fn mouse_port(&self) -> Option<u32> {
        self.devices
            .iter()
            .filter(|device| device.path.port != DevicePath::CONSOLE.port)
            .find(|device| {
                device.lines.iter().flatten().any(|line| {
                    matches!(line.source, HostSource::Axis(binding)
                        if matches!(binding.source, AxisSource::Mouse(_) | AxisSource::MouseButton(_)))
                })
            })
            .map(|device| device.path.port)
    }

    /// The host pointer, when a probe already took the sample of this field.
    pub(super) fn aim(&self) -> Option<GunInput> {
        self.probe.map(|probe| probe.aim)
    }

    /// The session has this sample.
    pub(super) fn accept(&mut self, path: DevicePath, input: DeviceInput) {
        if let Some(device) = self.devices.iter_mut().find(|device| device.path == path) {
            device.accept(input);
        }
    }

    /// Apply new bindings. Returns `true` when any declared keyboard changed
    /// its key layout (ADR-0067 §4.4 H16), so held typing keys are released.
    pub(super) fn bind(&mut self, bindings: &DeclaredBindings) -> bool {
        if self.bindings != *bindings {
            self.bindings.clone_from(bindings);
            for device in &mut self.devices {
                device.bind(&self.bindings, &self.older);
            }
            let layout_changed = self.keys.bind(&self.bindings);
            self.refresh_pickers();
            return layout_changed;
        }
        false
    }

    /// Follow the older binding table. Only a device whose defaults come from it
    /// is bound again.
    pub(super) fn follow(&mut self, older: &[Binding]) {
        if self.older == older {
            return;
        }
        let old = std::mem::replace(&mut self.older, older.to_vec());
        for device in &mut self.devices {
            if device.defaults(&old) != device.defaults(&self.older) {
                device.bind(&self.bindings, &self.older);
            }
        }
        self.keys.follow_older(&self.older, &self.bindings);
        self.refresh_pickers();
    }

    /// Whether a device has keys.
    pub(super) fn has_keys(&self) -> bool {
        !self.keys.is_empty()
    }

    /// Whether any declared device has a non-quick key (a keyboard).
    pub(super) fn has_keyboard(&self) -> bool {
        self.keys.has_keyboard()
    }

    /// Resolve a host typing target to a declared keyboard path on this seat.
    pub(super) fn typing_path(&self, requested: DevicePath) -> Option<DevicePath> {
        self.keys.typing_path(requested)
    }

    /// Apply bench-wide §4.3 quick-key columns (ADR-0067 §8 B3).
    pub(super) fn set_bench_key_columns(&mut self, overrides: BTreeMap<DevicePath, [bool; 2]>) {
        self.keys.set_columns_override(overrides, &self.bindings);
        self.refresh_pickers();
    }

    pub(super) fn route_released_port(&mut self, port: u8) {
        let target = u32::from(port);
        for device in &mut self.devices {
            if device.path.port == target && device.path.port != DevicePath::CONSOLE.port {
                device.stale = true;
                device.asked.clear();
                device.tapped.clear();
            }
        }
        self.keys.route_released_port(port);
    }

    pub(super) fn route_released_console(&mut self) {
        self.keys.route_released_console();
    }

    /// Host controller slots that currently hold a key-picker button open.
    pub(super) fn picking_controllers(
        &self,
        held: &BTreeSet<Control>,
        typing_active: bool,
    ) -> PickingSlots {
        self.keys.picking_slots(held, typing_active)
    }

    /// Open in-play key pickers for [`crate::Status`].
    pub(super) fn key_pickers(&self) -> KeyPickers {
        self.keys.key_pickers()
    }

    /// Update each keyed device's resolved picker button (ADR-0067 §5.3).
    fn refresh_pickers(&mut self) {
        let slots: Vec<(u8, bool)> = self
            .keys
            .device_players()
            .into_iter()
            .map(|(path, player)| {
                let slot = self
                    .controller(path)
                    .or_else(|| self.keys.controller(path))
                    .unwrap_or(player);
                let r3 = Control::Gamepad(slot, Button::R3);
                let r3_used = self
                    .devices
                    .iter()
                    .flat_map(|device| device.lines.iter().flatten())
                    .any(|line| line.source.uses(r3))
                    || self.keys.uses_control(r3)
                    || self.older.iter().any(|binding| binding.control == r3);
                (slot, r3_used)
            })
            .collect();
        self.keys.bind_pickers(&self.bindings, &slots);
    }

    /// The host controller of the device at `at`. A unit without controls has
    /// the one of the device that holds it. `None` when no device is there, or
    /// when its player has no controller.
    pub(super) fn controller(&self, at: DevicePath) -> Option<u8> {
        std::iter::successors(Some(at), |&path| parent(path))
            .find_map(|path| {
                self.devices
                    .iter()
                    .find(|device| device.path == path && !device.lines.is_empty())
            })
            .and_then(Device::controller)
    }

    /// The strength that the player chose for the motors of the unit at `at`,
    /// in percent.
    pub(super) fn vibration(&self, at: DevicePath) -> u8 {
        self.devices
            .iter()
            .find(|device| device.path == at)
            .map_or(FULL_VIBRATION, |device| {
                self.bindings.vibration(at, device.controls.key)
            })
    }

    /// The machine moved without the player: read its positions again.
    pub(super) fn loaded(&mut self) {
        for device in &mut self.devices {
            device.stale = true;
            device.asked.clear();
            device.tapped.clear();
        }
        self.keys.loaded();
    }

    pub(super) fn observe(&mut self, seen: &[Declared]) {
        let players = players(seen);
        let key_players = key_players(seen, &self.older);
        let key_ranks = key_column_ranks(seen, &self.older);
        self.keys
            .observe(seen, &key_players, &key_ranks, &self.bindings);
        let devices = seen;
        let seen: Vec<_> = seen
            .iter()
            .zip(players)
            .filter_map(|(seen, player)| Some((seen, seen.controls?, player)))
            .collect();
        let same = self.devices.len() == seen.len()
            && self
                .devices
                .iter()
                .zip(&seen)
                .all(|(device, &(seen, controls, player))| device.is(seen, controls, player));
        if !same {
            let mut old = std::mem::take(&mut self.devices);
            for &(seen, controls, player) in &seen {
                let known = old
                    .iter()
                    .position(|device| device.is(seen, controls, player))
                    .map(|index| old.swap_remove(index));
                self.devices.push(known.unwrap_or_else(|| {
                    let mut device =
                        Device::new(seen, controls, player, first_of_kind(devices, seen));
                    device.bind(&self.bindings, &self.older);
                    device
                }));
            }
        }
        for (device, (seen, ..)) in self.devices.iter_mut().zip(seen) {
            if seen.hints != device.hints {
                device.change_hints(seen.hints, &self.bindings, &self.older);
            }
            let first = first_of_kind(devices, seen);
            if first != device.first {
                let old = device.defaults(&self.older);
                device.first = first;
                if old != device.defaults(&self.older) {
                    device.bind(&self.bindings, &self.older);
                }
            }
            if device.stale {
                device.recall(seen.state);
            }
        }
        self.refresh_pickers();
    }
}

/// The controls that went down in these changes, released again or not.
pub(super) fn edges(mut held: BTreeSet<Control>, changes: &[ControlChange]) -> BTreeSet<Control> {
    let mut edges = BTreeSet::new();
    for &change in changes {
        if change.pressed && !held.contains(&change.control) {
            edges.insert(change.control);
        }
        apply_change(&mut held, change);
    }
    edges
}

/// Whether one of the devices measures the light of the picture.
pub(crate) fn sees_picture(seen: &[Declared]) -> bool {
    seen.iter()
        .any(|device| device.controls.is_some_and(has_light_probe))
}

/// Resting sample for a declared controller whose port is released by a route
/// change (ADR-0040 H3, ADR-0067 §8 B5). Non-latching actions release,
/// springing axes return to rest, relative axes stop, and latching switches or
/// staying axes keep the machine's current state. So does a springing axis with
/// a travel limit: the next samples of the port bring it back.
pub(crate) fn neutral_device_input(
    controls: &DeviceControls,
    state: Option<DeviceInput>,
) -> DeviceInput {
    let mut input = DeviceInput::default();
    for control in controls.controls {
        match control.kind {
            ControlKind::Action {
                bit,
                latching: true,
            } => {
                if let Some(state) = state {
                    input.actions |= state.actions & (1 << bit);
                }
            }
            ControlKind::Absolute {
                slot,
                rest: Rest::Springs(rest),
                travel,
                ..
            } => {
                let slot = usize::from(slot);
                input.axes[slot] = state
                    .filter(|_| travel.is_some())
                    .map_or(rest, |state| state.axes[slot]);
            }
            ControlKind::Absolute {
                slot,
                low,
                rest: Rest::Stays,
                ..
            } => {
                let slot = usize::from(slot);
                input.axes[slot] = state.map_or(low, |state| state.axes[slot]);
            }
            ControlKind::Action { .. }
            | ControlKind::Relative { .. }
            | ControlKind::Pointer { .. } => {}
        }
    }
    input
}

fn filter_host_controls(
    set: &BTreeSet<Control>,
    typing_active: bool,
    picking: PickingSlots,
) -> BTreeSet<Control> {
    set.iter()
        .copied()
        .filter(|control| {
            !(typing_active && control.is_key()
                || control.slot().is_some_and(|slot| picking.contains(slot)))
        })
        .collect()
}

impl Input {
    /// The session's declared devices before the next sample.
    pub(crate) fn observe_declared(&mut self, seen: &[Declared]) {
        self.declared.observe(seen);
    }

    /// Name the host controller behind each slot that a route fills. The other
    /// slots have the controller of their own number.
    pub(crate) fn route_controllers(&mut self, routes: impl IntoIterator<Item = (usize, u8)>) {
        let mut controllers = Controllers::default();
        for (controller, slot) in routes {
            if let (Some(place), Ok(controller)) = (
                controllers.0.get_mut(usize::from(slot)),
                u8::try_from(controller),
            ) {
                *place = controller;
            }
        }
        self.declared.controllers = controllers;
    }

    /// Measure the light at the host pointer for the next sample, when a device
    /// asks for it. `picture` is the last complete field. The level is part of
    /// the sample, so a movie holds it and a playback measures nothing.
    pub(crate) fn observe_light<'a>(&mut self, picture: impl FnOnce() -> Option<FrameRef<'a>>) {
        let mut devices = self.declared.devices.iter();
        if !devices.any(|device| has_light_probe(device.controls)) {
            return;
        }
        let aim = self.provider.gun().unwrap_or_default();
        let light = picture().map_or(0, |picture| top_gfx::light_at(picture, aim));
        self.declared.probe = Some(Probe { light, aim });
    }

    /// Put a control that stays at `value`, in the units of the machine, set a
    /// latching switch to on or off, or press a button for [`TAP_FIELDS`]
    /// fields when `value` is not 0. Another control, or a path without that
    /// control, does nothing.
    pub(crate) fn set_control(&mut self, path: DevicePath, key: &str, value: i32) {
        let mut devices = self.declared.devices.iter_mut();
        if let Some(device) = devices.find(|device| device.path == path)
            && let Some(place) = device.controls.controls.iter().position(|control| {
                control.key == key
                    && (stays(control.kind) || matches!(control.kind, ControlKind::Action { .. }))
            })
        {
            device.asked.insert(place, value);
        }
    }

    /// A field went by without a sample from the player: a movie plays.
    pub(crate) fn skipped(&mut self) {
        self.declared.loaded();
    }

    pub(super) fn poll_declared(&mut self, field: u64) -> BTreeSet<Control> {
        let held = self.pressed.clone();
        self.provider.poll(field, &mut |change| {
            apply_change(&mut self.pressed, change);
        });
        edges(held, &self.provider.changes)
    }

    /// One sample of every declared device, after the poll of the field.
    pub(super) fn sample_declared(
        &mut self,
        edges: &BTreeSet<Control>,
        cut: Time,
        mut push: impl FnMut(HostEvent) -> Result<(), EventError>,
        mut sample: impl FnMut(DevicePath, &mut DeviceInput, bool) -> bool,
    ) -> Result<(), EventError> {
        let probe = self.declared.probe.take();
        // While typing mode is active on any keyboard, pad bindings on the
        // host keyboard stay silent; controllers and mouse keep working (H5).
        // On a bench seat driven only by host player 2 (`keyboard_quick_only`),
        // host keyboard keys act only on quick keys and never on device
        // controls (ADR-0067 §8 B3).
        // While a controller holds its key picker open, that controller's
        // controls, sticks and triggers stay neutral for the guest (§5.3).
        let suppress_keys = self.provider.typing_target().is_some() || self.keyboard_quick_only;
        let picking = self
            .declared
            .picking_controllers(&self.pressed, suppress_keys);
        let (filtered_pressed, filtered_edges);
        let (pressed, edges) = if suppress_keys || !picking.is_empty() {
            filtered_pressed = filter_host_controls(&self.pressed, suppress_keys, picking);
            filtered_edges = filter_host_controls(edges, suppress_keys, picking);
            (&filtered_pressed, &filtered_edges)
        } else {
            (&self.pressed, edges)
        };
        let host = Host {
            pressed,
            edges,
            sticks: self.provider.sticks(),
            triggers: self.provider.triggers(),
            mouse: self.provider.mouse(),
            probe: probe.unwrap_or_default(),
            calibrations: &self.declared.bindings.calibrations,
            controllers: self.declared.controllers,
            picking,
        };
        let mut result = Ok(());
        for device in &mut self.declared.devices {
            // A pointer travels separately, with the buttons it samples.
            if device
                .controls
                .controls
                .iter()
                .all(|control| matches!(control.kind, ControlKind::Pointer { .. }))
            {
                continue;
            }
            let mut input = device.sample(&host);
            let changed = device.accepted != Some(input) || device.moves(&input);
            if !sample(device.path, &mut input, changed) {
                continue;
            }
            let sent = push(HostEvent {
                at: Some(cut),
                kind: HostEventKind::Device {
                    path: device.path,
                    input,
                },
            });
            if sent.is_ok() {
                device.accept(input);
            }
            result = result.and(sent);
        }
        // There is one host pointer. The first device that takes one says how it
        // is sampled, and a device of the same kind in another port gets it too.
        let pointer = |device: &Device| {
            (device.path != DevicePath::CONSOLE && device.path.sockets[0] == 0)
                .then(|| HostPointer::of(device.path.port, device.controls))
                .flatten()
        };
        if let Some(first) = self.declared.devices.iter().find_map(pointer) {
            // The host counts its samples, so it gives one per field.
            let aim = probe.map_or_else(
                || self.provider.gun().unwrap_or_default(),
                |probe| probe.aim,
            );
            for device in &mut self.declared.devices {
                let Some(taken) = pointer(device) else {
                    continue;
                };
                if (taken.role, taken.surface) != (first.role, first.surface) {
                    continue;
                }
                let mut input = aim;
                for (control, lines) in device.controls.controls.iter().zip(&mut device.lines) {
                    if matches!(control.kind, ControlKind::Pointer { index: 0, .. }) {
                        input.buttons |= u8::from(action(lines, &host).0);
                    }
                }
                result = result.and(push(HostEvent {
                    at: Some(cut),
                    kind: HostEventKind::Gun {
                        port: taken.port,
                        secondary: false,
                        input,
                    },
                }));
            }
        }
        result
    }
}

#[cfg(test)]
mod tests;
