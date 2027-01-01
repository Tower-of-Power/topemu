// SPDX-License-Identifier: MPL-2.0
//! The controls of a device as data, and the check of a sample (ADR-0065).
//!
//! A family declares each device in a constant [`DeviceControls`] and answers
//! it from [`PortSet::controls`]. The runtime maps the host's sticks, keys and
//! pointers to that declaration and sends
//! [`HostEventKind::Device`](crate::HostEventKind::Device), with integers in
//! the guest's own range. The session calls [`admit_device`] first, then hands
//! the values to its machine.
//!
//! # Rules
//!
//! 1. For one device id, a key, a bit and a slot never change meaning. Movies
//!    and settings files rely on it. A new control takes a new one.
//! 2. Action bits 0 to 15 are the libretro joypad ids that
//!    [`HostEventKind::Pad`](crate::HostEventKind::Pad) uses. A control with no
//!    such place takes a bit from 16.
//! 3. A declaration says nothing about host devices. [`Hint`] changes the
//!    default mapping only.
//! 4. A family's tests call [`DeviceControls::validate`] on each declaration.

use crate::{DevicePath, EventError, PortSet, RumbleMotor, Time};

pub const ACTIONS: u8 = 32;
pub const AXES: usize = 8;

/// The sample of one whole device at one cut.
///
/// Actions and absolute axes are levels: the same sample twice changes
/// nothing. A relative axis is added once for each accepted event.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DeviceInput {
    pub actions: u32,
    /// By slot. An absolute slot is a value inside its range; a relative slot
    /// is the motion since the last sample; the others are 0.
    pub axes: [i32; AXES],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceControls {
    /// Stable name in settings: "odyssey-control".
    pub key: &'static str,
    pub controls: &'static [ControlSpec],
    /// The motors in the device itself, not in a unit plugged into it.
    pub motors: &'static [RumbleMotor],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ControlSpec {
    /// Stable name in settings, unique in the device.
    pub key: &'static str,
    /// English name. The mapping page looks for a translation first.
    pub label: &'static str,
    pub kind: ControlKind,
    /// What the default mapping should resemble. Never shown.
    pub hint: Hint,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControlKind {
    /// On or off. `bit` indexes [`DeviceInput::actions`]. A latching switch
    /// keeps its position; the others are on while they are held.
    Action { bit: u8, latching: bool },
    /// A position. `low` is the value at the left, up or released end and
    /// `high` the value at the other end. `low` may be the larger number.
    Absolute {
        slot: u8,
        low: i32,
        high: i32,
        rest: Rest,
        /// The most guest counts that the control can move in one field, for
        /// one that a hand cannot throw from end to end, such as a wheel. The
        /// host sampler keeps to it. `None` is no limit. It does not restrict
        /// a sample that reaches the session another way.
        travel: Option<u16>,
    },
    /// Motion since the last sample, positive right, down or clockwise.
    /// `per_turn` is the counts of one turn or, for a mouse, of one inch.
    Relative { slot: u8, per_turn: u16 },
    /// The position of a pointer. It travels in
    /// [`HostEventKind::Gun`](crate::HostEventKind::Gun), whose `secondary` is
    /// one bit, so `index` is 0 or 1.
    Pointer {
        index: u8,
        role: PointerRole,
        surface: Surface,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Rest {
    /// A spring returns it to this value.
    Springs(i32),
    /// It stays where the player leaves it: a knob, a throttle.
    Stays,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PointerRole {
    /// A gun. Button bit 0 is the trigger; the aim moves without it.
    Aim,
    /// A stylus or a finger. Button bit 0 is the contact; lifted is offscreen.
    Contact,
    /// A tablet or a screen device that reports a position with or without a
    /// press. Button bit 0 is the first button.
    Position,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Surface {
    /// The active picture, in the units of the session's gun geometry.
    Picture,
    /// The device's own surface, laid over the picture, in its counts.
    Own { width: u16, height: u16 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Hint {
    /// A libretro joypad id, 0 to 15. Independent of the action's bit.
    Pad(u8),
    /// As [`Hint::Pad`], for a momentary button or key used to choose or
    /// start a game. The host names it and offers its panel to the mouse.
    Starts(u8),
    /// A [`KeySpec`](crate::keys::KeySpec) that starts a game and has no
    /// default pad button. It keeps its usual host keyboard bindings.
    StartKey,
    SecondPad(Direction),
    /// The two axes of one index are a pair with one dead zone.
    Stick {
        index: u8,
        axis: Axis,
    },
    Trigger(Side),
    Knob,
    Spin,
    /// The light the device sees at the host pointer.
    Light,
    None,
}

impl Hint {
    /// Whether the player may need this button or key to start a game.
    #[must_use]
    pub const fn starts(self) -> bool {
        matches!(self, Self::Starts(_) | Self::StartKey)
    }

    /// The libretro joypad id of a pad button.
    #[must_use]
    pub const fn pad(self) -> Option<u8> {
        match self {
            Self::Pad(id) | Self::Starts(id) => Some(id),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Axis {
    X,
    Y,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Side {
    Left,
    Right,
}

/// A fault in a declaration, with the key of the control that has it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeclarationError {
    /// A reserved word, without a letter, or with a character other than `a`
    /// to `z`, `0` to `9` and `-`.
    Key(&'static str),
    DuplicateKey(&'static str),
    /// A bit, slot or pointer index past its limit.
    Limit(&'static str),
    /// A bit, slot or pointer index that an earlier control has.
    Taken(&'static str),
    /// Two equal ends, a rest outside them, a travel or a turn of 0 counts, or
    /// a surface with no area.
    Range(&'static str),
    /// A pad hint past id 15.
    Hint(&'static str),
    DuplicateMotor(RumbleMotor),
}

/// The settings of a device that are not its controls or keys (ADR-0067 §7).
const RESERVED: [&str; 4] = ["layout", "picker", "typing", "vibration"];

/// A key is one part of a settings name that uses dots. An all-digit part is
/// an action number of the older settings.
pub(crate) fn is_key(key: &str) -> bool {
    !RESERVED.contains(&key)
        && key.bytes().any(|byte| byte.is_ascii_lowercase())
        && key
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// Take place `index` of `limit`, or say why it cannot be taken.
fn take(
    used: &mut u32,
    index: u8,
    limit: usize,
    key: &'static str,
) -> Result<(), DeclarationError> {
    if usize::from(index) >= limit {
        return Err(DeclarationError::Limit(key));
    }
    let bit = 1 << index;
    if *used & bit != 0 {
        return Err(DeclarationError::Taken(key));
    }
    *used |= bit;
    Ok(())
}

const fn within(value: i32, low: i32, high: i32) -> bool {
    if low <= high {
        low <= value && value <= high
    } else {
        high <= value && value <= low
    }
}

impl DeviceControls {
    /// Whether the declaration itself is sound.
    ///
    /// # Errors
    /// Names the first control with a fault.
    pub fn validate(&self) -> Result<(), DeclarationError> {
        if !is_key(self.key) {
            return Err(DeclarationError::Key(self.key));
        }
        let (mut bits, mut slots, mut pointers) = (0, 0, 0);
        for (place, control) in self.controls.iter().enumerate() {
            let key = control.key;
            if !is_key(key) {
                return Err(DeclarationError::Key(key));
            }
            if self.controls[..place].iter().any(|other| other.key == key) {
                return Err(DeclarationError::DuplicateKey(key));
            }
            let sound = match control.kind {
                ControlKind::Action { bit, .. } => {
                    take(&mut bits, bit, usize::from(ACTIONS), key)?;
                    true
                }
                ControlKind::Absolute {
                    slot,
                    low,
                    high,
                    rest,
                    travel,
                } => {
                    take(&mut slots, slot, AXES, key)?;
                    low != high
                        && travel != Some(0)
                        && match rest {
                            Rest::Springs(rest) => within(rest, low, high),
                            Rest::Stays => true,
                        }
                }
                ControlKind::Relative { slot, per_turn } => {
                    take(&mut slots, slot, AXES, key)?;
                    per_turn != 0
                }
                ControlKind::Pointer { index, surface, .. } => {
                    take(&mut pointers, index, 2, key)?;
                    !matches!(
                        surface,
                        Surface::Own { width: 0, .. } | Surface::Own { height: 0, .. }
                    )
                }
            };
            if !sound {
                return Err(DeclarationError::Range(key));
            }
            let momentary = matches!(
                control.kind,
                ControlKind::Action {
                    latching: false,
                    ..
                }
            );
            if control.hint.pad().is_some_and(|id| id > 15)
                || control.hint == Hint::StartKey
                || (control.hint.starts() && !momentary)
            {
                return Err(DeclarationError::Hint(key));
            }
        }
        for (place, motor) in self.motors.iter().enumerate() {
            if self.motors[..place].contains(motor) {
                return Err(DeclarationError::DuplicateMotor(*motor));
            }
        }
        Ok(())
    }

    /// Whether the device can be in the state the sample names.
    ///
    /// # Errors
    /// `Refused` for a bit or a nonzero slot that no control has, or an
    /// absolute value outside its range.
    pub fn check(&self, input: &DeviceInput) -> Result<(), EventError> {
        let mut actions = input.actions;
        let mut axes = input.axes;
        for control in self.controls {
            match control.kind {
                ControlKind::Action { bit, .. } => {
                    actions &= !1_u32.checked_shl(bit.into()).ok_or(EventError::Refused)?;
                }
                ControlKind::Absolute {
                    slot, low, high, ..
                } => {
                    let value = axes.get_mut(usize::from(slot)).ok_or(EventError::Refused)?;
                    if !within(core::mem::take(value), low, high) {
                        return Err(EventError::Refused);
                    }
                }
                ControlKind::Relative { slot, .. } => {
                    *axes.get_mut(usize::from(slot)).ok_or(EventError::Refused)? = 0;
                }
                ControlKind::Pointer { .. } => {}
            }
        }
        if actions == 0 && axes == [0; AXES] {
            Ok(())
        } else {
            Err(EventError::Refused)
        }
    }
}

/// The checks of an input event that do not need the declaration: `Past` for a
/// time before the cut, and `Refused` for one after it or of another domain or
/// for a path with a gap.
///
/// # Errors
/// As above.
pub fn admit_path(cut: Time, at: Option<Time>, path: DevicePath) -> Result<(), EventError> {
    if let Some(at) = at.filter(|at| *at != cut) {
        return Err(if at.domain == cut.domain && at.edge < cut.edge {
            EventError::Past
        } else {
            EventError::Refused
        });
    }
    if path.is_valid() {
        Ok(())
    } else {
        Err(EventError::Refused)
    }
}

/// The checks every session makes on a `Device` event before it changes
/// anything. Input acts at the cut: this contract has no timed queue.
///
/// # Errors
/// `Past` for a time before the cut and `Refused` for one after it or of
/// another domain; `Refused` for a path with a gap; `Unsupported` for a path
/// without a declaration; then as [`DeviceControls::check`].
pub fn admit_device(
    ports: &(impl PortSet + ?Sized),
    cut: Time,
    at: Option<Time>,
    path: DevicePath,
    input: &DeviceInput,
) -> Result<&'static DeviceControls, EventError> {
    admit_path(cut, at, path)?;
    let controls = ports.controls(path).ok_or(EventError::Unsupported)?;
    controls.check(input)?;
    Ok(controls)
}

#[cfg(test)]
mod tests;
