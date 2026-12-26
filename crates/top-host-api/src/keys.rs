// SPDX-License-Identifier: MPL-2.0
//! The keys of a keypad or keyboard as data, and the check of a set of held
//! keys (ADR-0067).
//!
//! A family declares each device in a constant [`DeviceKeys`] and answers it
//! from [`PortSet::keys`]. The panel, the default host keys and the settings
//! come from that declaration.
//! [`HostEventKind::Keys`](crate::HostEventKind::Keys) carries every key that
//! is down on one device. The session calls [`admit_keys`] first, then hands
//! the set to its machine.
//!
//! # Rules
//!
//! 1. For one device id, a code and a key name never change meaning. Movies
//!    and settings files rely on it. A new key takes a new code.
//! 2. A code is one contact or one line, not one mark. Two marks on one
//!    contact are two caps with one code.
//! 3. The set is what the player holds. What the hardware makes of several
//!    keys at once is the machine's answer, never the host's.
//! 4. A family's tests call [`DeviceKeys::validate`] on each declaration.

use crate::controls::{Hint, admit_path, is_key};
use crate::{DevicePath, EventError, PortSet, Time};

/// The keys that are down on one device, by code.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct KeySet(
    /// Bit `code % 64` of word `code / 64`.
    pub [u64; 4],
);

impl KeySet {
    pub const EMPTY: Self = Self([0; 4]);

    #[must_use]
    pub const fn contains(self, code: u8) -> bool {
        self.0[(code >> 6) as usize] >> (code & 63) & 1 != 0
    }

    /// The same set with one key added.
    #[must_use]
    pub const fn with(mut self, code: u8) -> Self {
        self.0[(code >> 6) as usize] |= 1 << (code & 63);
        self
    }

    /// The same set with one key removed.
    #[must_use]
    pub const fn without(mut self, code: u8) -> Self {
        self.0[(code >> 6) as usize] &= !(1 << (code & 63));
        self
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceKeys {
    /// Stable name in settings. The same as the device's
    /// [`DeviceControls::key`](crate::DeviceControls) when it has both.
    pub key: &'static str,
    pub size: KeySize,
    /// The panel, row by row.
    pub rows: &'static [&'static [Cap]],
    /// Every key once. Modifiers come first, so that a serial device sends
    /// Shift before its letter.
    pub keys: &'static [KeySpec],
    /// Characters for layout by character. Empty: by position only.
    pub characters: &'static [Stroke],
    /// The hardware sends keys one after the other, not as levels.
    pub serial: bool,
    /// Fields that a short press lasts at least: 1 or more.
    pub tap: u8,
}

/// The size of the panel's keys.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeySize {
    /// A few large keys beside the picture.
    Pad,
    /// A keyboard under the picture.
    Wide,
}

/// One place in a row of the panel. A width is in quarters of a normal key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cap {
    Key {
        mark: &'static str,
        code: u8,
        width: u8,
    },
    Gap {
        width: u8,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KeySpec {
    pub code: u8,
    /// Stable name in settings, unique in the device: "digit-1", "star".
    pub key: &'static str,
    /// English name: "Y / YES". The mapping page looks for a translation
    /// first.
    pub label: &'static str,
    /// Default host keys by position, as USB keyboard usages; 0 is none. The
    /// second one plays a second keypad.
    pub usage: [u16; 2],
    /// A default pad button, if any, and whether this key starts a game.
    /// [`Hint::StartKey`] and [`Hint::Starts`] require a quick, momentary key.
    pub hint: Hint,
    /// Games ask for this key in play. It works while the host's keyboard
    /// also runs shortcuts and pad bindings.
    pub quick: bool,
    /// Shift, Control, Function: a click on the panel holds it for one key.
    pub modifier: bool,
}

/// The guest key, perhaps with one modifier, that types a character.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Stroke {
    pub character: char,
    pub code: u8,
    pub with: Option<u8>,
}

/// A fault in a declaration of keys.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeysError {
    /// A device or key name that is not a settings name.
    Name(&'static str),
    DuplicateName(&'static str),
    DuplicateCode(u8),
    /// A cap or a stroke with a code that no key has.
    Undeclared(u8),
    /// A key without a cap.
    NoCap(&'static str),
    /// A cap or a gap of width 0.
    Width,
    /// A host key that is a default of two keys.
    Usage(u16),
    /// An invalid key hint, pad id or start key.
    Hint(&'static str),
    /// A modifier after an ordinary key.
    ModifierOrder(&'static str),
    /// Two strokes for one character.
    DuplicateCharacter(char),
    /// A stroke held with a key that is not a modifier.
    NotModifier(char),
    /// A short press of 0 fields.
    Tap,
}

impl DeviceKeys {
    fn find(&self, code: u8) -> Result<&'static KeySpec, KeysError> {
        self.keys
            .iter()
            .find(|key| key.code == code)
            .ok_or(KeysError::Undeclared(code))
    }

    /// Whether the declaration itself is sound. It cannot see the desktop's
    /// default shortcuts; the desktop's tests compare those.
    ///
    /// # Errors
    /// Names the first fault.
    pub fn validate(&self) -> Result<(), KeysError> {
        if !is_key(self.key) {
            return Err(KeysError::Name(self.key));
        }
        if self.tap == 0 {
            return Err(KeysError::Tap);
        }
        self.validate_keys()?;
        for cap in self.rows.iter().copied().flatten() {
            let (Cap::Key { width, .. } | Cap::Gap { width }) = *cap;
            if width == 0 {
                return Err(KeysError::Width);
            }
            if let Cap::Key { code, .. } = *cap {
                self.find(code)?;
            }
        }
        for key in self.keys {
            let has_cap = self
                .rows
                .iter()
                .copied()
                .flatten()
                .any(|cap| matches!(cap, Cap::Key { code, .. } if *code == key.code));
            if !has_cap {
                return Err(KeysError::NoCap(key.key));
            }
        }
        for (place, stroke) in self.characters.iter().enumerate() {
            let character = stroke.character;
            if self.characters[..place]
                .iter()
                .any(|other| other.character == character)
            {
                return Err(KeysError::DuplicateCharacter(character));
            }
            self.find(stroke.code)?;
            if let Some(with) = stroke.with
                && !self.find(with)?.modifier
            {
                return Err(KeysError::NotModifier(character));
            }
        }
        Ok(())
    }

    fn validate_keys(&self) -> Result<(), KeysError> {
        for (place, key) in self.keys.iter().enumerate() {
            let earlier = &self.keys[..place];
            if !is_key(key.key) {
                return Err(KeysError::Name(key.key));
            }
            if earlier.iter().any(|other| other.key == key.key) {
                return Err(KeysError::DuplicateName(key.key));
            }
            if earlier.iter().any(|other| other.code == key.code) {
                return Err(KeysError::DuplicateCode(key.code));
            }
            if key.modifier && earlier.iter().any(|other| !other.modifier) {
                return Err(KeysError::ModifierOrder(key.key));
            }
            for usage in key.usage {
                if usage != 0 && earlier.iter().any(|other| other.usage.contains(&usage)) {
                    return Err(KeysError::Usage(usage));
                }
            }
            if !matches!(
                key.hint,
                Hint::Pad(0..=15) | Hint::Starts(0..=15) | Hint::StartKey | Hint::None
            ) || (key.hint.starts() && (!key.quick || key.modifier))
            {
                return Err(KeysError::Hint(key.key));
            }
        }
        Ok(())
    }

    /// Whether the device has every key of the set.
    ///
    /// # Errors
    /// `Refused` for a code that no key has.
    pub fn check(&self, down: &KeySet) -> Result<(), EventError> {
        let unknown = self
            .keys
            .iter()
            .fold(*down, |left, key| left.without(key.code));
        if unknown == KeySet::EMPTY {
            Ok(())
        } else {
            Err(EventError::Refused)
        }
    }
}

/// The checks every session makes on a `Keys` event before it changes
/// anything. Input acts at the cut: this contract has no timed queue.
///
/// # Errors
/// `Past` for a time before the cut and `Refused` for one after it or of
/// another domain; `Refused` for a path with a gap; `Unsupported` for a path
/// without keys; then as [`DeviceKeys::check`].
pub fn admit_keys(
    ports: &(impl PortSet + ?Sized),
    cut: Time,
    at: Option<Time>,
    path: DevicePath,
    down: &KeySet,
) -> Result<&'static DeviceKeys, EventError> {
    admit_path(cut, at, path)?;
    let keys = ports.keys(path).ok_or(EventError::Unsupported)?;
    keys.check(down)?;
    Ok(keys)
}

#[cfg(test)]
mod tests;
