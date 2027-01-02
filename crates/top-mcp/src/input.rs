// SPDX-License-Identifier: MPL-2.0
//! Translate MCP names into the samples each session admits. The first
//! sixteen mask bits keep their `RetroPad` positions across all host layouts.
//! Additional contacts travel with the pad through comparison and checkpoints.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use top_host_api::{
    DeviceControls, DeviceInput, DevicePath, DomainId, GunInput, HostEvent, HostEventKind, KeySet,
    a5200, controls::ControlKind, keys::KeySpec,
};
use top_session::{A5200_KEYPAD, arcade::devices::MAHJONG_PANEL, coleco, intv, odyssey2};

use crate::{
    MovieMode, Result, Server, ToolError,
    args::Args,
    run::Outcome,
    server::{Backend, Output, Session},
};

/// The contract's joypad bits, in order.
const PAD: [&str; 16] = [
    "b", "y", "select", "start", "up", "down", "left", "right", "a", "x", "l", "r", "l2", "r2",
    "l3", "r3",
];

pub(crate) fn pad_button_index(name: &str) -> Option<usize> {
    PAD.iter()
        .position(|known| known.eq_ignore_ascii_case(name))
}

/// The same bits as a Mega Drive pad prints them. The session maps by
/// position (frontend plan 3.1).
const MD_PAD: [&str; 12] = [
    "b", "a", "mode", "start", "up", "down", "left", "right", "c", "y", "x", "z",
];

/// Neo Geo pad names mapped directly to the `RetroPad` bit positions that
/// `NeoGeoSession::pad_bits` reads (`A=bit8, B=bit0, C=bit1, D=bit9`).
const NEOGEO_PAD: [&str; 10] = [
    "b", "c", "select", "start", "up", "down", "left", "right", "a", "d",
];

fn pad_mask(value: &Value, names: &[impl AsRef<str>]) -> Result<u64> {
    let bit = |name: &str| {
        names
            .iter()
            .position(|known| known.as_ref().eq_ignore_ascii_case(name))
            .map(|bit| 1u64 << bit)
            .ok_or_else(|| {
                ToolError(format!(
                    "No button is named `{name}`. Buttons: {}.",
                    names
                        .iter()
                        .map(AsRef::as_ref)
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            })
    };
    if let Value::Number(number) = value {
        return number
            .as_u64()
            .filter(|&n| names.len() == 64 || n < (1u64 << names.len()))
            .ok_or_else(|| ToolError(format!("The button mask must fit {} bits.", names.len())));
    }
    named_mask(value, bit)
}

fn named_mask(value: &Value, bit: impl Fn(&str) -> Result<u64>) -> Result<u64> {
    match value {
        Value::Array(items) => items.iter().try_fold(0, |mask, item| {
            let name = item
                .as_str()
                .ok_or_else(|| ToolError::new("Name each button as text."))?;
            Ok(mask | bit(name)?)
        }),
        Value::Object(items) => items.iter().try_fold(0, |mask, (name, down)| {
            let bit = bit(name)?;
            match down {
                Value::Bool(true) => Ok(mask | bit),
                Value::Bool(false) => Ok(mask),
                _ => Err(ToolError(format!("`{name}` must be true or false."))),
            }
        }),
        _ => Err(ToolError::new(
            "Give the buttons as an array of names, an object of name to true or false, or a mask.",
        )),
    }
}

pub(crate) fn pressed(names: &[impl AsRef<str>], mask: u64) -> Vec<&str> {
    names
        .iter()
        .enumerate()
        .filter(|(bit, _)| mask & (1u64 << bit) != 0)
        .map(|(_, name)| name.as_ref())
        .collect()
}

const START: u64 = 1 << 3;
const UP: u64 = 1 << 4;
const DOWN: u64 = 1 << 5;
const LEFT: u64 = 1 << 6;
const RIGHT: u64 = 1 << 7;
const DIRECTIONS: u64 = 0xf0;
const FIRE: u64 = 1;
const SECOND: u64 = 1 << 8;
const DISC: [&str; 16] = [
    "n", "nne", "ne", "ene", "e", "ese", "se", "sse", "s", "ssw", "sw", "wsw", "w", "wnw", "nw",
    "nnw",
];
const DISC_SHIFT: u32 = 32;
/// The places of the two knobs of a paddle jack, 16 bits each, and the bit
/// that says they were given. No button of the 2600 is up there, so they
/// travel with the held pad. Without that bit both knobs are in the middle.
const KNOB_SHIFT: [u32; 2] = [16, 32];
const KNOBS_GIVEN: u64 = 1 << 48;
const KNOBS: u64 = KNOBS_GIVEN | (0xffff_ffff << KNOB_SHIFT[0]);
const KNOB_MIDDLE: i32 = 32_768;
/// Columns of an XG-1. A screenshot has one pixel for each while the gun is there.
const XG1_COLUMNS: u16 = 160;
/// The keys of an Atari 2600 keypad, row by row, above the knobs.
const KEYPAD: [&str; 12] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "*", "0", "#"];
const KEYPAD_SHIFT: u32 = 49;
const KEYPAD_KEYS: u64 = 0xfff << KEYPAD_SHIFT;
const XEGS_KEYS: u64 = (1 << 2) | (1 << 3) | (1 << 9) | (1 << 16);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layout {
    Arcade,
    Atari2600,
    Atari5200,
    Xegs,
    Coleco,
    Dreamcast,
    Intv,
    Odyssey2,
    PlayStation,
    Pad,
}

impl Layout {
    // The host supplies the resolved family label, including for auto-detected
    // cartridges. Never infer the layout from a game name or a file extension.
    pub(crate) fn for_system(system: &str) -> Self {
        match system {
            "Arcade" => Self::Arcade,
            "Atari 2600" | "a26" => Self::Atari2600,
            "Atari 5200" | "a52" => Self::Atari5200,
            "Atari XEGS" | "a8" => Self::Xegs,
            "ColecoVision" | "coleco" => Self::Coleco,
            "Dreamcast" | "dc" => Self::Dreamcast,
            "Intellivision" | "intv" => Self::Intv,
            "Odyssey² / Videopac" | "odyssey2" => Self::Odyssey2,
            "PlayStation" | "psx" => Self::PlayStation,
            _ => Self::Pad,
        }
    }

    /// The controls of a pad that takes only device input. Each one names its
    /// `RetroPad` position.
    fn declared(self) -> Option<&'static DeviceControls> {
        match self {
            Self::Dreamcast => Some(&top_session::dc::CONTROLS),
            Self::PlayStation => Some(&top_session::psx::PAD_CONTROLS),
            _ => None,
        }
    }

    fn keys(self) -> &'static [KeySpec] {
        match self {
            Self::Arcade => MAHJONG_PANEL.keys,
            Self::Atari5200 => A5200_KEYPAD.keys,
            Self::Coleco => coleco::HAND_KEYS.keys,
            Self::Intv => intv::KEYS.keys,
            Self::Odyssey2 => odyssey2::KEYBOARD.keys,
            _ => &[],
        }
    }

    // Use the device's declared contact codes, including sparse keyboards.
    // The CX52 assigns Start and Pause to RetroPad Start and Select.
    fn contacts(self) -> impl Iterator<Item = (u64, &'static KeySpec)> {
        self.keys().iter().enumerate().map(move |(i, key)| {
            let bit = if self == Self::Atari5200 {
                key.hint.pad().map_or(16 + i, usize::from)
            } else {
                16 + i
            };
            (1_u64 << bit, key)
        })
    }

    fn key(self, name: &str) -> Option<u64> {
        if self == Self::Atari2600 {
            return keypad_key(name);
        }
        self.contacts().find_map(|(bit, key)| {
            (key.key.eq_ignore_ascii_case(name)
                || key
                    .label
                    .split(" / ")
                    .any(|label| label.eq_ignore_ascii_case(name)))
            .then_some(bit)
        })
    }

    fn down(self, mask: u64) -> KeySet {
        self.contacts()
            .filter(|(bit, _)| mask & bit != 0)
            .fold(KeySet::EMPTY, |keys, (_, key)| keys.with(key.code))
    }

    fn button(self, name: &str) -> Result<u64> {
        let name = name.to_ascii_lowercase().replace('_', "-");
        let alias = match (self, name.as_str()) {
            (_, "fire" | "fire1" | "trigger")
            | (Self::Atari5200, "lower-fire")
            | (Self::Coleco, "left-button" | "left-fire")
            | (Self::Intv, "bottom-left") => Some(FIRE),
            (Self::Atari5200, "upper-fire" | "fire2")
            | (Self::Coleco, "right-button" | "right-fire" | "fire2")
            | (Self::Intv, "bottom-right") => Some(SECOND),
            (Self::Intv, "top") => Some(2),
            (Self::Xegs, "option") => Some(1 << 9),
            (Self::Xegs, "reset") => Some(1 << 16),
            (Self::Intv, "up-right") => Some(0x90),
            (Self::Intv, "down-right") => Some(0xa0),
            (Self::Intv, "down-left") => Some(0x60),
            (Self::Intv, "up-left") => Some(0x50),
            (Self::Odyssey2, key) if !matches!(key, "a" | "b") => self.key(key),
            (Self::Intv, direction) => DISC
                .iter()
                .position(|&point| point == direction.strip_prefix("disc-").unwrap_or(direction))
                .map(|index| 1 << (DISC_SHIFT as usize + index)),
            _ => None,
        };
        alias
            .or_else(|| PAD.iter().position(|&pad| pad == name).map(|i| 1 << i))
            .or_else(|| self.key(name.strip_prefix("key-").unwrap_or(&name)))
            .ok_or_else(|| ToolError(format!("Unknown controller button or key `{name}`.")))
    }

    fn mask(self, value: &Value) -> Result<u64> {
        let mask = if value.is_number() {
            value
                .as_u64()
                .ok_or_else(|| ToolError::new("Invalid button mask."))?
        } else {
            named_mask(value, |name| self.button(name))?
        };
        let buttons = DIRECTIONS | FIRE | SECOND;
        let allowed = match self {
            Self::Atari5200 | Self::Coleco | Self::Odyssey2 => buttons,
            Self::Intv => buttons | 2 | (0xffff << DISC_SHIFT),
            Self::Xegs => buttons | XEGS_KEYS,
            _ => u64::from(u16::MAX),
        };
        let allowed = self.contacts().fold(allowed, |bits, (bit, _)| bits | bit);
        if mask & !allowed != 0 {
            return Err(ToolError::new("Unsupported button on this controller."));
        }
        Ok(mask)
    }

    fn controller(self, port: u32, mask: u64) -> Result<HostEventKind> {
        if matches!(
            self,
            Self::Xegs | Self::Coleco | Self::Intv | Self::Odyssey2
        ) && port > 1
        {
            return Err(ToolError::new("This controller requires port 0 or 1."));
        }
        let path = DevicePath::port(port);
        if let Some(controls) = self.declared() {
            let input = declared_input(controls, mask)?;
            return Ok(HostEventKind::Device { path, input });
        }
        let on = |bit: u32| mask & (1_u64 << bit) != 0;
        let buttons = u16::try_from(mask & u64::from(u16::MAX)).unwrap_or_default();
        Ok(match self {
            Self::Atari5200 => {
                let port = u8::try_from(port)
                    .ok()
                    .filter(|&p| p < 4)
                    .ok_or_else(|| ToolError::new("CX52 port must be 0 through 3."))?;
                HostEventKind::Atari5200(a5200::ControllerInput {
                    port,
                    axes: [
                        a5200::digital_axis(on(6), on(7)),
                        a5200::digital_axis(on(4), on(5)),
                    ],
                    keys: u16::try_from(self.down(mask).0[0])
                        .map_err(|_| ToolError::new("Invalid CX52 keys."))?,
                    lower_fire: on(0),
                    upper_fire: on(8),
                })
            }
            Self::Xegs => device(path, u32::from(buttons & 0xf1) | u32::from(on(8))),
            Self::Intv => HostEventKind::Device {
                path,
                input: disc(mask)?,
            },
            Self::Coleco => device(path, u32::from(buttons)),
            _ => HostEventKind::Pad { port, buttons },
        })
    }

    fn names(self, mask: u64) -> Vec<&'static str> {
        let mut pad = PAD;
        match self {
            Self::Atari5200 => {
                pad[0] = "lower-fire";
                pad[2] = "pause";
                pad[8] = "upper-fire";
            }
            Self::Xegs => pad[9] = "option",
            Self::Intv => {
                pad[0] = "bottom-left";
                pad[1] = "top";
                pad[8] = "bottom-right";
            }
            _ => {}
        }
        let mut names: Vec<_> = pad
            .into_iter()
            .enumerate()
            .filter_map(|(i, name)| (mask & (1 << i) != 0).then_some(name))
            .collect();
        if self == Self::Intv {
            names.extend(pressed(&DISC, mask >> DISC_SHIFT));
        }
        if self == Self::Xegs && mask & (1 << 16) != 0 {
            names.push("reset");
        }
        for (bit, key) in self.contacts() {
            if mask & bit != 0 && bit >= 1 << 16 {
                names.push(match key.key {
                    "a" => "key-a",
                    "b" => "key-b",
                    "l" if self == Self::Arcade => "key-l",
                    "y-yes" | "n-no" => key.key,
                    _ => key.label,
                });
            }
        }
        if self == Self::Atari2600 {
            names.extend(pressed(&KEYPAD, (mask & KEYPAD_KEYS) >> KEYPAD_SHIFT));
        }
        names
    }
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

/// Use the same positions and spring values as the desktop. A digital
/// shoulder press pulls its trigger all the way. The D-pad is independent
/// of the stick, whose zero position would be the upper left corner. Without
/// a D-pad, the directions push the stick to its stops.
fn declared_input(controls: &DeviceControls, mut mask: u64) -> Result<DeviceInput> {
    use top_host_api::controls::{Axis, Hint, Rest, Side};

    let mut input = DeviceInput::default();
    for control in controls.controls {
        let button = match control.hint {
            Hint::Pad(id) => 1 << id,
            Hint::Trigger(Side::Left) => 1 << 10,
            Hint::Trigger(Side::Right) => 1 << 11,
            _ => 0,
        };
        let pressed = mask & button != 0;
        mask &= !button;
        match control.kind {
            ControlKind::Action { bit, .. } if pressed => input.actions |= 1 << bit,
            ControlKind::Absolute {
                slot,
                high,
                rest: Rest::Springs(rest),
                ..
            } => input.axes[usize::from(slot)] = if pressed { high } else { rest },
            _ => {}
        }
    }
    for control in controls.controls {
        if let (
            Hint::Stick { index: 0, axis },
            ControlKind::Absolute {
                slot, low, high, ..
            },
        ) = (control.hint, control.kind)
        {
            let (to_low, to_high) = match axis {
                Axis::X => (LEFT, RIGHT),
                Axis::Y => (UP, DOWN),
            };
            let way = mask & (to_low | to_high);
            if way == to_low {
                input.axes[usize::from(slot)] = low;
            } else if way == to_high {
                input.axes[usize::from(slot)] = high;
            }
            mask &= !(to_low | to_high);
        }
    }
    if mask != 0 {
        return Err(ToolError::new("Unsupported button on this controller."));
    }
    Ok(input)
}

/// Where `axes` holds the absolute controls of a port, by control key, in the
/// range that the device declares.
pub(crate) type Places = BTreeMap<&'static str, i32>;

fn places(controls: &DeviceControls, value: &Value) -> Result<Places> {
    let axes = || {
        controls
            .controls
            .iter()
            .filter_map(|control| match control.kind {
                ControlKind::Absolute { low, high, .. } => {
                    Some((control.key, low.min(high)..=low.max(high)))
                }
                _ => None,
            })
    };
    let refuse = |what: &str| {
        let known: Vec<String> = axes()
            .map(|(key, range)| format!("{key} ({} through {})", range.start(), range.end()))
            .collect();
        ToolError(format!("{what} This port has: {}.", known.join(", ")))
    };
    let items = value
        .as_object()
        .ok_or_else(|| refuse("Give `axes` as an object of name to place."))?;
    items
        .iter()
        .map(|(name, place)| {
            let (key, range) = axes()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .ok_or_else(|| refuse(&format!("No axis is named `{name}`.")))?;
            place
                .as_i64()
                .and_then(|place| i32::try_from(place).ok())
                .filter(|place| range.contains(place))
                .map(|place| (key, place))
                .ok_or_else(|| refuse(&format!("`{name}` cannot be at {place}.")))
        })
        .collect()
}

/// Bring every control with a travel time at most `fields` fields from `now`
/// towards the position in `input`.
fn travel(
    controls: &DeviceControls,
    now: &DeviceInput,
    mut input: DeviceInput,
    fields: i32,
) -> DeviceInput {
    for control in controls.controls {
        if let ControlKind::Absolute {
            slot,
            travel: Some(most),
            ..
        } = control.kind
        {
            let slot = usize::from(slot);
            let most = i32::from(most) * fields;
            let way = (input.axes[slot] - now.axes[slot]).clamp(-most, most);
            input.axes[slot] = now.axes[slot] + way;
        }
    }
    input
}

/// The point of a picture of this size that `axes` names for a light gun. The
/// gun needs both places: one alone does not say where it points.
fn aim(value: &Value, [width, height]: [u32; 2]) -> Result<Places> {
    let place = |name: &str, end: u32| {
        let place = value.get(name)?.as_u64()?;
        i32::try_from(place).ok().filter(|_| place < u64::from(end))
    };
    match (
        value.as_object().map(serde_json::Map::len),
        place("x", width),
        place("y", height),
    ) {
        (Some(2), Some(x), Some(y)) => Ok(Places::from([("x", x), ("y", y)])),
        _ => Err(ToolError(format!(
            "The light gun on this port needs both x (0 through {}) and y (0 through {}), a pixel of the picture.",
            width.saturating_sub(1),
            height.saturating_sub(1)
        ))),
    }
}

/// A light gun that aims at `aim`, or away from the screen without one.
fn gun(port: u32, aim: Option<[u16; 2]>, mask: u64) -> HostEventKind {
    let [x, y] = aim.unwrap_or_default();
    HostEventKind::Gun {
        port,
        secondary: false,
        input: GunInput {
            x,
            y,
            offscreen: aim.is_none(),
            buttons: u8::from(mask & FIRE != 0),
        },
    }
}

/// The pixel at `place` of `shown` pixels, among the `nominal` ones by which the
/// libretro host scales a gun. A core can show more or fewer than it declares.
fn nominal_pixel(place: u16, shown: u32, nominal: u32) -> u16 {
    let last = u64::from(shown.max(2) - 1);
    let scaled = (u64::from(place) * u64::from(nominal.max(1) - 1) + last / 2) / last;
    u16::try_from(scaled).unwrap_or(u16::MAX)
}

/// A pair of paddles. A held direction keeps its knob at that end.
fn paddles(port: u32, mask: u64) -> HostEventKind {
    let mut input = DeviceInput {
        actions: u32::try_from(mask & (FIRE | SECOND)).unwrap_or_default(),
        ..DeviceInput::default()
    };
    for (knob, left) in [6, 4].into_iter().enumerate() {
        input.axes[knob] = match (mask >> left) & 3 {
            1 => i32::from(u16::MAX),
            2 => 0,
            _ if mask & KNOBS_GIVEN != 0 => {
                i32::try_from((mask >> KNOB_SHIFT[knob]) & 0xffff).unwrap_or_default()
            }
            _ => KNOB_MIDDLE,
        };
    }
    HostEventKind::Device {
        path: DevicePath::port(port),
        input,
    }
}

fn keypad_key(name: &str) -> Option<u64> {
    let name = match name {
        "star" => "*",
        "hash" | "pound" => "#",
        name => name.strip_prefix("key-").unwrap_or(name),
    };
    let key = KEYPAD.iter().position(|&key| key == name)?;
    Some(1 << (KEYPAD_SHIFT as usize + key))
}

/// The names of an Atari 2600 pad, and those of the keys of a keypad.
fn atari_2600_mask(value: &Value) -> Result<u64> {
    if value.is_number() {
        return pad_mask(value, &PAD);
    }
    named_mask(value, |name| {
        pad_button_index(name)
            .map(|bit| 1 << bit)
            .or_else(|| keypad_key(name))
            .ok_or_else(|| {
                ToolError(format!(
                    "No button is named `{name}`. Buttons: {}. Keys of a keypad: {}.",
                    PAD.join(", "),
                    KEYPAD.join(", ")
                ))
            })
    })
}

fn keypad(port: u32, mask: u64) -> HostEventKind {
    let keys = (mask & KEYPAD_KEYS) >> KEYPAD_SHIFT;
    HostEventKind::AtariKeypad {
        port,
        rows: [0, 3, 6, 9].map(|row| u8::try_from((keys >> row) & 7).unwrap_or_default()),
    }
}

/// The direction held on a driving controller: 1 to the right, -1 to the left.
fn wheel_direction(mask: u64) -> i16 {
    i16::from(mask & RIGHT != 0) - i16::from(mask & LEFT != 0)
}

fn driving(port: u32, mask: u64, steps: i16) -> HostEventKind {
    HostEventKind::AtariDriving {
        port,
        steps,
        fire: mask & FIRE != 0,
    }
}

fn knob_places(value: &Value) -> Result<u64> {
    let places = value.as_array().filter(|places| places.len() == 2);
    places
        .and_then(|places| {
            places
                .iter()
                .zip(KNOB_SHIFT)
                .try_fold(KNOBS_GIVEN, |mask, (place, shift)| {
                    let place = place.as_u64().filter(|&place| place <= 0xffff)?;
                    Some(mask | (place << shift))
                })
        })
        .ok_or_else(|| ToolError::new("Give `knobs` as two places from 0 through 65535."))
}

fn disc(mask: u64) -> Result<DeviceInput> {
    let points = mask >> DISC_SHIFT;
    let axes = if points == 0 {
        let tilt = |bit: u32| if mask & (1_u64 << bit) != 0 { 127 } else { 0 };
        [tilt(7) - tilt(6), tilt(5) - tilt(4)]
    } else {
        if points.count_ones() != 1 || mask & DIRECTIONS != 0 {
            return Err(ToolError::new(
                "Choose one disc position or use the direction buttons.",
            ));
        }
        intv::DISC_POSITIONS[points.trailing_zeros() as usize]
    };
    let mut input = DeviceInput {
        actions: u32::try_from(mask & (FIRE | 2 | SECOND)).unwrap_or_default(),
        ..DeviceInput::default()
    };
    input.axes[..2].copy_from_slice(&axes);
    Ok(input)
}

impl Session {
    fn layout(&self) -> Layout {
        Layout::for_system(&self.info.system)
    }

    fn push(&mut self, kind: HostEventKind) -> Result<()> {
        self.machine.input(HostEvent { at: None, kind })
    }

    pub fn parse_pad(
        &self,
        buttons: Option<&Value>,
        md: Option<&Value>,
        neo: Option<&Value>,
    ) -> Result<u64> {
        let (value, names): (&Value, &[&str]) = match (buttons, md, neo) {
            (Some(value), None, None) => (value, &PAD),
            (None, Some(value), None) => (value, &MD_PAD),
            (None, None, Some(value)) => (value, &NEOGEO_PAD),
            _ => {
                return Err(ToolError::new(
                    "Give exactly one of `buttons`, `md_buttons` and `neogeo_buttons`.",
                ));
            }
        };
        if let Backend::Native(port) = &self.machine {
            if buttons.is_some() {
                return pad_mask(value, port.buttons());
            }
            // Named console layouts differ by bit position. Translate by label.
            let mask = pad_mask(value, names)?;
            return pad_mask(&json!(pressed(names, mask)), port.buttons());
        }
        let layout = self.layout();
        if buttons.is_some()
            && !matches!(layout, Layout::Pad | Layout::Atari2600)
            && layout.declared().is_none()
        {
            return layout.mask(value);
        }
        if buttons.is_some() && layout == Layout::Atari2600 {
            return atari_2600_mask(value);
        }
        if value.is_number() {
            return pad_mask(value, &PAD);
        }
        pad_mask(value, names)
    }

    /// The device of a port that takes device samples and has no layout of its
    /// own. The switches of an arcade player arrive as a pad.
    fn sampled(&self, port: u32) -> Option<(&'static DeviceControls, DeviceInput)> {
        let domain = self.machine.cut().domain;
        if !matches!(self.machine, Backend::Host(_))
            || !matches!(
                domain,
                DomainId::Arcade | DomainId::Saturn | DomainId::N64 | DomainId::Cdi
            )
        {
            return None;
        }
        let (controls, now) = self.machine.device(DevicePath::port(port))?;
        let analog = || {
            controls
                .controls
                .iter()
                .any(|control| matches!(control.kind, ControlKind::Absolute { .. }))
        };
        (domain != DomainId::Arcade || analog()).then_some((controls, now))
    }

    /// The sample that `mask` and the places of the port ask for. A button that
    /// moves an axis wins over its place. Start is a switch of the cabinet, not
    /// of the panel of an arcade game.
    fn sample(&self, port: u32, controls: &DeviceControls, mask: u64) -> Result<DeviceInput> {
        let arcade = self.machine.cut().domain == DomainId::Arcade;
        let mut input = declared_input(controls, if arcade { mask & !START } else { mask })?;
        if let Some(places) = self.axes.get(&port) {
            let rest = declared_input(controls, 0)?;
            for control in controls.controls {
                if let ControlKind::Absolute { slot, .. } = control.kind
                    && let Some(&place) = places.get(control.key)
                {
                    let slot = usize::from(slot);
                    if input.axes[slot] == rest.axes[slot] {
                        input.axes[slot] = place;
                    }
                }
            }
        }
        Ok(input)
    }

    /// Hold the axes of a port at `places` from the next sample on. Returns
    /// where they were held.
    fn place(&mut self, port: u32, places: Places) -> Places {
        let before = if places.is_empty() {
            self.axes.remove(&port)
        } else {
            self.axes.insert(port, places)
        };
        before.unwrap_or_default()
    }

    /// After a completed field, move the controls that have a travel time one
    /// step. Games reject a wheel that jumps, and the desktop limits it too.
    /// The driving controller of an Atari 2600 turns in the rhythm of
    /// [`top_session::HeldWheel`].
    pub(crate) fn turn(&mut self) -> Result<()> {
        if self.turning.is_empty()
            || self
                .machine
                .movie()
                .is_some_and(|movie| movie.mode != MovieMode::Live)
        {
            return Ok(());
        }
        let atari_2600 = self.layout() == Layout::Atari2600;
        for port in std::mem::take(&mut self.turning) {
            if atari_2600 {
                let held = self.held(port);
                let direction = wheel_direction(held);
                let step = self.wheels.entry(port).or_default().field(direction);
                if direction == 0 {
                    continue;
                }
                // Another device took the place of the wheel when the jack
                // refuses it. That one does not turn.
                if step == 0 || self.push(driving(port, held, step)).is_ok() {
                    self.turning.insert(port);
                } else {
                    self.wheels.remove(&port);
                }
                continue;
            }
            let Some((controls, now)) = self.sampled(port) else {
                continue;
            };
            let target = self.sample(port, controls, self.held(port))?;
            let input = travel(controls, &now, target, 1);
            if input != now {
                let path = DevicePath::port(port);
                self.push(HostEventKind::Device { path, input })?;
            }
            if input != target {
                self.turning.insert(port);
            }
        }
        Ok(())
    }

    fn held(&self, port: u32) -> u64 {
        self.pads.get(&port).copied().unwrap_or_default()
    }

    /// The sample of an XG-1. Without a place it points away from the screen.
    fn light_gun(&self, port: u32, top: u16, mask: u64) -> Result<HostEventKind> {
        if mask & !FIRE != 0 {
            return Err(ToolError::new(
                "A light gun has only its trigger, `b`. `axes` aims it.",
            ));
        }
        let aim = self.aimed(port).map(|[x, y]| [x, top + y]);
        Ok(gun(port, aim, mask))
    }

    /// The pixel that `axes` holds for the light gun of a port.
    fn aimed(&self, port: u32) -> Option<[u16; 2]> {
        let places = self.axes.get(&port)?;
        let at = |name: &str| u16::try_from(*places.get(name)?).ok();
        Some([at("x")?, at("y")?])
    }

    /// The size of the picture that a libretro core shows, and the size that it
    /// declares. They are the same before the first picture.
    fn libretro_picture(&mut self) -> Option<[[u32; 2]; 2]> {
        if !matches!(self.machine, Backend::Host(_)) || self.info.system != "libretro" {
            return None;
        }
        let av = self.machine.av_info()?;
        let nominal = [av.width, av.height];
        let shown = self.current_picture();
        Some([shown.map_or(nominal, |it| [it.width, it.height]), nominal])
    }

    /// A libretro core reads its light gun apart from its pad, and the host does
    /// not know which one a game wants. So `b` is the trigger, and the other
    /// buttons stay on the pad.
    fn send_libretro_gun(&mut self, port: u32, mask: u64) -> Result<()> {
        let [shown, nominal] = self
            .libretro_picture()
            .ok_or_else(|| ToolError::new("The core has no picture to aim at."))?;
        let aim = self.aimed(port).map(|[x, y]| {
            [
                nominal_pixel(x, shown[0], nominal[0]),
                nominal_pixel(y, shown[1], nominal[1]),
            ]
        });
        self.push(self.layout().controller(port, mask & !FIRE)?)?;
        self.push(gun(port, aim, mask))?;
        self.guns.insert(port);
        Ok(())
    }

    /// A jack of the 2600 refuses what its device does not take, so the device
    /// is the one that takes the sample.
    fn send_atari_2600(&mut self, port: u32, mask: u64) -> Result<()> {
        if mask & KEYPAD_KEYS != 0 {
            if mask & u64::from(u16::MAX) != 0 {
                return Err(ToolError::new(
                    "A keypad has only the keys 0 through 9, * and #.",
                ));
            }
            return self.push(keypad(port, mask)).map_err(|error| {
                ToolError(format!(
                    "No keypad takes these keys on port {port}: {error}"
                ))
            });
        }
        let sent = self.push(Layout::Atari2600.controller(port, mask)?);
        if sent.is_ok() || self.push(paddles(port, mask)).is_ok() {
            return Ok(());
        }
        // Two calls at one cut must not make two steps, so a release counts
        // only when `turn` sees it after a field.
        let mut wheel = self.wheels.get(&port).copied().unwrap_or_default();
        let step = wheel.press(wheel_direction(mask));
        if self.push(driving(port, mask, step)).is_ok() {
            self.wheels.insert(port, wheel);
            self.turning.insert(port);
            return Ok(());
        }
        if mask & u64::from(u16::MAX) == 0 && self.push(keypad(port, 0)).is_ok() {
            return Ok(());
        }
        sent
    }

    pub fn send_pad(&mut self, port: u32, mask: u64) -> Result<()> {
        if let Backend::Native(bridge) = &mut self.machine {
            return bridge.set_pad(port, mask);
        }
        if let Some([top, _]) = self.machine.xg1_window(port) {
            let sample = self.light_gun(port, top, mask)?;
            return self.push(sample);
        }
        if self.info.system == "libretro"
            && (self.axes.contains_key(&port) || self.guns.contains(&port))
        {
            return self.send_libretro_gun(port, mask);
        }
        if let Some((controls, now)) = self.sampled(port) {
            let target = self.sample(port, controls, mask)?;
            // Two calls at one cut must not make two steps. `turn` moves it.
            let input = travel(controls, &now, target, 0);
            if self.machine.cut().domain == DomainId::Arcade {
                let buttons = u16::try_from(mask & START).unwrap_or_default();
                self.push(HostEventKind::Pad { port, buttons })?;
            }
            let path = DevicePath::port(port);
            self.push(HostEventKind::Device { path, input })?;
            if input != target {
                self.turning.insert(port);
            }
            return Ok(());
        }
        let layout = self.layout();
        if layout == Layout::Atari2600 {
            return self.send_atari_2600(port, mask);
        }
        let held = self.held(port);
        let secondary = match layout {
            Layout::Xegs if (mask | held) & XEGS_KEYS != 0 => {
                let keys = (mask | self.held(port ^ 1)) & XEGS_KEYS;
                Some(device(
                    DevicePath::CONSOLE,
                    u32::try_from(keys).unwrap_or_default(),
                ))
            }
            // The ColecoVision driving module has a pedal but no keypad, and few
            // arcade cabinets have a Mahjong panel. Only submit keys when
            // pressing or releasing their contacts.
            Layout::Arcade | Layout::Coleco if (mask | held) >> 16 == 0 => None,
            Layout::Arcade | Layout::Intv | Layout::Coleco => Some(HostEventKind::Keys {
                path: DevicePath::port(port),
                down: layout.down(mask),
            }),
            Layout::Odyssey2 if port == 0 => Some(HostEventKind::Keys {
                path: DevicePath::CONSOLE,
                down: layout.down(mask),
            }),
            Layout::Odyssey2 if mask > u64::from(u16::MAX) => {
                return Err(ToolError::new("Use port 0 for the Odyssey² keyboard."));
            }
            _ => None,
        };
        self.push(layout.controller(port, mask)?)?;
        if let Some(keys) = secondary
            && let Err(error) = self.push(keys)
        {
            // A device can admit the stick but lack the requested keypad.
            // Restore the stick before returning the refusal to the caller.
            self.push(layout.controller(port, held)?)?;
            return Err(error);
        }
        Ok(())
    }

    pub fn set_pad(&mut self, port: u32, mut mask: u64) -> Result<()> {
        if self.layout() == Layout::Atari2600 && mask & KNOBS_GIVEN == 0 {
            mask |= self.held(port) & KNOBS;
        }
        self.send_pad(port, mask)?;
        self.pads.insert(port, mask);
        Ok(())
    }

    fn pad(&self, port: u32, mask: u64) -> Value {
        let names = match &self.machine {
            Backend::Native(bridge) => pressed(bridge.buttons(), mask),
            Backend::Host(_) | Backend::Mame(_) => self.layout().names(mask),
        };
        if self.layout() == Layout::Atari2600 && mask & KNOBS_GIVEN != 0 {
            let knobs = KNOB_SHIFT.map(|shift| (mask >> shift) & 0xffff);
            return json!({"port":port,"buttons":names,"mask":mask & !KNOBS,"knobs":knobs});
        }
        // The mask has the sixteen pad bits. The keys of a keypad have names only.
        let mask = if self.layout() == Layout::Atari2600 {
            mask & !KEYPAD_KEYS
        } else {
            mask
        };
        let mut value = json!({"port":port,"buttons":names,"mask":mask});
        if let Some(places) = self.axes.get(&port) {
            value["axes"] = json!(places);
        }
        value
    }
}

pub(crate) fn set_input(server: &mut Server, args: &Args) -> Result<Output> {
    let port = u32::try_from(args.int("port").unwrap_or(0))
        .map_err(|_| ToolError::new("`port` is too large."))?;
    let session = server.session()?;
    let axes = args.any("axes");
    let named = ["buttons", "md_buttons", "neogeo_buttons"].map(|name| args.any(name));
    let buttons = if axes.is_some() && named.iter().all(Option::is_none) {
        0
    } else {
        session.parse_pad(named[0], named[1], named[2])?
    };
    let places = match (axes, session.sampled(port)) {
        (None, _) => Places::new(),
        (Some(axes), Some((controls, _))) => places(controls, axes)?,
        (Some(axes), None) => {
            let size = match session.machine.xg1_window(port) {
                Some([_, height]) => Some([XG1_COLUMNS, height].map(u32::from)),
                None => session.libretro_picture().map(|[shown, _]| shown),
            };
            let size =
                size.ok_or_else(|| ToolError::new("This port has no axis that takes a place."))?;
            aim(axes, size)?
        }
    };
    if let Some(knobs) = args.any("knobs") {
        if session.layout() != Layout::Atari2600 {
            return Err(ToolError::new(
                "`knobs` needs the paddles of an Atari 2600.",
            ));
        }
        let mask = buttons | knob_places(knobs)?;
        session.push(paddles(port, mask))?;
        session.pads.insert(port, mask);
    } else {
        let before = session.place(port, places);
        if let Err(error) = session.set_pad(port, buttons) {
            session.place(port, before);
            return Err(error);
        }
    }
    Ok(session.pad(port, session.held(port)).into())
}

pub(crate) fn tap_input(server: &mut Server, args: &Args) -> Result<Output> {
    let port = u32::try_from(args.int("port").unwrap_or(0))
        .map_err(|_| ToolError::new("`port` is too large."))?;
    let buttons = server.session()?.parse_pad(
        args.any("buttons"),
        args.any("md_buttons"),
        args.any("neogeo_buttons"),
    )?;
    let hold_frames = args.count("hold_frames", 4, 600)?;
    let wait_frames = args.int("wait_frames").unwrap_or(0);
    if wait_frames > 10_000 {
        return Err(ToolError::new("`wait_frames` must be at most 10000."));
    }
    let session = server.session()?;
    let start_frame = session.frame;
    session.set_pad(port, buttons)?;
    let hold_out = session.run(hold_frames, None)?;
    let mut frames = hold_out.frames;
    let mut halt = hold_out.halt;
    if halt.is_none() {
        session.set_pad(port, 0)?;
        if wait_frames > 0 {
            let wait_out = session.run(wait_frames, None)?;
            frames += wait_out.frames;
            halt = wait_out.halt;
        }
    }
    Ok(json!({
        "port": port,
        "tapped": session.pad(port, buttons),
        "hold_frames": hold_frames,
        "wait_frames": wait_frames,
        "frames": frames,
        "start_frame": start_frame,
        "breakpoint_hit": halt,
        "status": session.status(),
    })
    .into())
}

pub(crate) fn key_input(server: &mut Server, args: &Args) -> Result<Output> {
    let session = server.session()?;
    let name = args.text("key").unwrap_or_default();
    let explicit_port = args
        .int("port")
        .map(|port| u32::try_from(port).map_err(|_| ToolError::new("`port` is too large.")))
        .transpose()?;
    let (port, bit) = if let Backend::Mame(reference) = &session.machine {
        reference.key(name, explicit_port)?
    } else {
        let port = explicit_port.unwrap_or(0);
        let bit = session
            .layout()
            .key(name)
            .ok_or_else(|| ToolError(format!("No key named `{name}` on this system.")))?;
        (port, bit)
    };
    if args.has("hold_frames") {
        if args.any("pressed").and_then(Value::as_bool) == Some(false) {
            return Err(ToolError::new(
                "`hold_frames` cannot be combined with `pressed: false`.",
            ));
        }
        let hold_frames = args.count("hold_frames", 1, 600)?;
        let wait_frames = args.int("wait_frames").unwrap_or(0);
        if wait_frames > 10_000 {
            return Err(ToolError::new("`wait_frames` must be at most 10000."));
        }
        let start_frame = session.frame;
        let held = session.held(port);
        session.set_pad(port, held | bit)?;
        let hold_out = finish_pulse(
            session.run(hold_frames, None),
            session.set_pad(port, held & !bit),
        )?;
        let mut frames = hold_out.frames;
        let mut halt = hold_out.halt;
        if halt.is_none() && wait_frames > 0 {
            let wait_out = session.run(wait_frames, None)?;
            frames += wait_out.frames;
            halt = wait_out.halt;
        }
        return Ok(json!({
            "accepted": true,
            "port": port,
            "key": name,
            "pressed": false,
            "hold_frames": hold_frames,
            "wait_frames": wait_frames,
            "frames": frames,
            "start_frame": start_frame,
            "breakpoint_hit": halt,
            "status": session.status(),
        })
        .into());
    }
    if args.has("wait_frames") {
        return Err(ToolError::new("`wait_frames` requires `hold_frames`."));
    }
    let held = session.held(port);
    let pressed = args.flag("pressed", true);
    let mask = if pressed { held | bit } else { held & !bit };
    session.set_pad(port, mask)?;
    Ok(json!({"accepted":true, "port":port, "key":name, "pressed":pressed}).into())
}

// Always attempt the release, retaining both errors if the peer disconnected.
fn finish_pulse(run: Result<Outcome>, release: Result<()>) -> Result<Outcome> {
    match (run, release) {
        (Err(run), Err(release)) => Err(ToolError(format!(
            "{run} Releasing the switch also failed: {release}"
        ))),
        (result, Ok(())) => result,
        (Ok(_), Err(error)) => Err(error),
    }
}

impl Session {
    /// A desktop switch command can be accepted without an input provider.
    /// Submit levels directly, at the same cuts as the emulated fields.
    fn pulse(
        &mut self,
        press: HostEventKind,
        release: HostEventKind,
        frames: u64,
    ) -> Result<Outcome> {
        self.push(press)?;
        let result = self.run(frames, None);
        // Release even on a breakpoint or a failed run.
        finish_pulse(result, self.push(release))
    }

    fn pad_pulse(&mut self, port: u32, mask: u64, frames: u64) -> Result<Outcome> {
        let held = self.held(port);
        self.set_pad(port, held | mask)?;
        let result = self.run(1, None);
        let mut out = finish_pulse(result, self.set_pad(port, held))?;
        if frames > 1 && out.halt.is_none() {
            let rest = self.run(frames - 1, None)?;
            out.frames += rest.frames;
            out.halt = rest.halt;
        }
        Ok(out)
    }

    fn cabinet_action(&self, action: &str) -> bool {
        if !matches!(self.machine, Backend::Host(_)) {
            return false;
        }
        let domain = self.machine.cut().domain;
        if domain == DomainId::Arcade {
            return true;
        }
        (domain == DomainId::NgMvs || self.info.system == "Neo Geo")
            && matches!(
                action,
                "coin"
                    | "coin1"
                    | "coin2"
                    | "coin3"
                    | "coin4"
                    | "service"
                    | "test"
                    | "next_game"
                    | "prev_game"
            )
    }

    /// The host releases an arcade switch after one field, and a program that
    /// debounces its coin input ignores a press that short. Press again before
    /// every field: both edges fall on the same cut, so the level never drops.
    fn hold_arcade(&mut self, action: &str, frames: u64) -> Result<Outcome> {
        self.machine.console_action(action)?;
        let mut out = Outcome::default();
        while out.frames < frames && out.halt.is_none() {
            if out.frames > 0 {
                self.machine.console_action(action)?;
            }
            let field = self.run(1, None)?;
            out.frames += field.frames;
            out.halt = field.halt;
        }
        Ok(out)
    }

    fn console(&mut self, action: &str, frames: u64) -> Result<Outcome> {
        // The cabinet accepts a switch now and can step later. Other buttons
        // need at least one field between the press and the release.
        if self.cabinet_action(action) {
            if self.machine.cut().domain == DomainId::Arcade {
                return self.hold_arcade(action, frames);
            }
            self.machine.console_action(action)?;
            return if frames == 0 {
                Ok(Outcome::default())
            } else {
                self.run(frames, None)
            };
        }
        if frames == 0 {
            return Err(ToolError::new("A console pulse needs at least one frame."));
        }
        match &self.machine {
            Backend::Native(bridge) => {
                let name = if action == "coin1"
                    && !bridge
                        .buttons()
                        .iter()
                        .any(|b| b.eq_ignore_ascii_case("coin1"))
                {
                    "coin"
                } else {
                    action
                };
                let mask = pad_mask(&json!([name]), bridge.buttons())?;
                return self.pad_pulse(0, mask, frames);
            }
            Backend::Mame(reference) => {
                let (port, mask) = reference.pulse(action)?;
                return self.pad_pulse(port, mask, frames);
            }
            Backend::Host(_) => {}
        }

        let layout = self.layout();
        if layout == Layout::Atari2600 || self.machine.cut().domain == DomainId::A7800 {
            return self.atari_switch(action, frames);
        }
        match (layout, action) {
            (Layout::Atari5200, "start" | "pause" | "reset" | "game_reset") => {
                let key = match action {
                    "start" => a5200::Key::Start,
                    "pause" => a5200::Key::Pause,
                    _ => a5200::Key::Reset,
                };
                let held = layout.down(self.held(0));
                let keys = |down| HostEventKind::Keys {
                    path: DevicePath::port(0),
                    down,
                };
                self.pulse(keys(held.with(key as u8)), keys(held), frames)
            }
            (Layout::Xegs, "start" | "select" | "option" | "reset" | "game_reset") => {
                let key = if action == "game_reset" {
                    "reset"
                } else {
                    action
                };
                let held = (self.held(0) | self.held(1)) & XEGS_KEYS;
                let level =
                    |mask| device(DevicePath::CONSOLE, u32::try_from(mask).unwrap_or_default());
                self.pulse(level(held | layout.button(key)?), level(held), frames)
            }
            _ => Err(self.unsupported_action(action)),
        }
    }

    fn unsupported_action(&self, action: &str) -> ToolError {
        ToolError(format!(
            "Unsupported console action `{action}` on {}.",
            self.info.system
        ))
    }

    /// A switch of the console of an Atari 2600 or 7800.
    fn atari_switch(&mut self, action: &str, frames: u64) -> Result<Outcome> {
        // Switches are queued. A previous pulse's release may still await the
        // first tick of this field. Carry only the latches.
        let (color, mut difficulty_a) = if self.machine.cut().domain == DomainId::A7800 {
            if action == "pause" {
                return self.pulse(
                    HostEventKind::AtariPause { pressed: true },
                    HostEventKind::AtariPause { pressed: false },
                    frames,
                );
            }
            let difficulty_a = self
                .machine
                .a7800_difficulty()
                .ok_or_else(|| ToolError::new("This Atari 7800 does not show its switches."))?;
            // This console has no colour switch.
            (true, difficulty_a)
        } else {
            let switches = self.probe(|probe| Ok(probe.a2600_view()?.riot.switches()))?;
            (switches.colour, [switches.left_a, switches.right_a])
        };
        match action {
            "reset" | "game_reset" | "select" => {
                let levels = |pressed: bool| HostEventKind::AtariSwitches {
                    reset: pressed && action != "select",
                    select: pressed && action == "select",
                    color,
                    difficulty_a,
                };
                self.pulse(levels(true), levels(false), frames)
            }
            "left_difficulty_a" | "left_difficulty_b" | "right_difficulty_a"
            | "right_difficulty_b" => {
                difficulty_a[usize::from(action.starts_with("right"))] = action.ends_with("_a");
                // This switch stays where it is put. The buttons are up: the
                // release of the last pulse may still be on its way.
                self.push(HostEventKind::AtariSwitches {
                    reset: false,
                    select: false,
                    color,
                    difficulty_a,
                })?;
                self.run(frames, None)
            }
            _ => Err(self.unsupported_action(action)),
        }
    }
}

pub(crate) fn console_input(server: &mut Server, args: &Args) -> Result<Output> {
    let action = args
        .text("action")
        .ok_or_else(|| ToolError::new("`action` is required."))?
        .to_owned();
    let step_frames = args.int("step_frames").unwrap_or(1);
    if step_frames > 600 {
        return Err(ToolError::new("`step_frames` must be at most 600."));
    }
    let session = server.session()?;
    let out = session.console(&action.trim().to_ascii_lowercase(), step_frames)?;
    Ok(json!({
        "accepted": true,
        "action": action,
        "frames": out.frames,
        "breakpoint_hit": out.halt,
        "status": session.status(),
    })
    .into())
}

pub(crate) fn get_input(server: &mut Server, _: &Args) -> Result<Output> {
    let session = server.session()?;
    let pads: Vec<Value> = session
        .pads
        .iter()
        .map(|(&port, &mask)| session.pad(port, mask))
        .collect();
    Ok(json!({"pads": pads}).into())
}
