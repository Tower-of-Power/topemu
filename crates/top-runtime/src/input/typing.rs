// SPDX-License-Identifier: MPL-2.0
//! One rule for the host keyboard in typing mode (ADR-0067 §4.2, H4–H10).
//!
//! Every guest keyboard — declared by [`DeviceKeys`] or legacy — supplies the
//! set of USB HID usages bound to its keys ([`TypingKeys`]). The platform uses
//! this one table to decide, for every physical key press:
//!
//! - **H7 (never given):** system keys (`0xe3`, `0xe7`), any chord with a
//!   system key, OS media keys, and the exit chord (`Alt+F4`, `Cmd+Q`).
//! - **H8 (taking it back):** `Ctrl+Alt+Escape` (`Control+Option+Escape` on
//!   macOS) always leaves typing mode. Plain `Escape` (`0x29`) also leaves when
//!   `0x29` is not bound to any key of the device.
//! - **H6 (what goes to the guest):** a chord with `Ctrl` or `Alt` stays with
//!   the desktop unless that modifier itself is bound to the device. Otherwise,
//!   a key goes to the guest if and only if its usage is bound to the device.

use top_host_api::{DeviceKeys, DevicePath, keys::Stroke};

use super::{
    Control, DeclaredBindings, HostSource, Profile, ProfileBindings, SC_KEYS, SC_RESET, a8, atari,
    declared, odyssey2,
};
use crate::family::DeviceDecl;

/// USB HID usage of Escape.
pub const ESCAPE_USAGE: u16 = 0x29;
/// USB HID usage of F4 (for the `Alt+F4` exit chord).
const F4_USAGE: u16 = 0x3d;
/// USB HID usages of Left and Right Control.
const CTRL_USAGES: [u16; 2] = [0xe0, 0xe4];
/// USB HID usages of Left and Right Alt / Option.
const ALT_USAGES: [u16; 2] = [0xe2, 0xe6];

/// Whether a USB HID usage is a host system key (Left or Right Command /
/// Windows / Super, H7). These are never given to a guest keyboard.
#[must_use]
pub const fn is_system_key(usage: u16) -> bool {
    matches!(usage, 0xe3 | 0xe7)
}

/// The USB HID usages (`0..=255`) bound to one guest keyboard in typing mode.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TypingKeys {
    bound: [u64; 4],
}

impl TypingKeys {
    /// An empty key table (nothing goes to the guest).
    pub const EMPTY: Self = Self { bound: [0; 4] };

    /// Add a host key usage. Zero, usages outside `0..=255`, and system keys
    /// (H7) are ignored.
    pub fn insert(&mut self, usage: u16) {
        if usage == 0 || usage >= 256 || is_system_key(usage) {
            return;
        }
        let word = usize::from(usage >> 6);
        let bit = usage & 63;
        self.bound[word] |= 1_u64 << bit;
    }

    /// Whether `usage` is bound to a key of this device.
    #[must_use]
    pub const fn contains(&self, usage: u16) -> bool {
        if usage >= 256 {
            return false;
        }
        let word = (usage >> 6) as usize;
        let bit = usage & 63;
        (self.bound[word] >> bit) & 1 != 0
    }

    /// Whether Escape (`0x29`) is bound to a guest key. When false, plain
    /// Escape leaves typing mode (H8).
    #[must_use]
    pub const fn has_escape(&self) -> bool {
        self.contains(ESCAPE_USAGE)
    }

    /// Whether either Control key is bound to a guest key (H6).
    #[must_use]
    pub const fn has_ctrl(&self) -> bool {
        self.contains(CTRL_USAGES[0]) || self.contains(CTRL_USAGES[1])
    }

    /// Whether either Alt / Option key is bound to a guest key (H6).
    #[must_use]
    pub const fn has_alt(&self) -> bool {
        self.contains(ALT_USAGES[0]) || self.contains(ALT_USAGES[1])
    }

    /// Whether this physical key press leaves typing mode (H8).
    ///
    /// `Ctrl+Alt+Escape` (`Control+Option+Escape` on macOS) always leaves.
    /// Plain `Escape` leaves when the device has no key bound to Escape.
    /// A chord with the system key (`gui`) never triggers this (H7, H8).
    #[must_use]
    pub const fn exits(&self, usage: u16, ctrl: bool, alt: bool, gui: bool) -> bool {
        usage == ESCAPE_USAGE && !gui && ((ctrl && alt) || (!ctrl && !alt && !self.has_escape()))
    }

    /// Whether this physical key goes to the guest rather than staying with
    /// the desktop (H6, H7).
    #[must_use]
    pub const fn takes(&self, usage: u16, ctrl: bool, alt: bool, gui: bool) -> bool {
        if gui || is_system_key(usage) {
            return false;
        }
        if alt && usage == F4_USAGE {
            return false;
        }
        if ctrl && !self.has_ctrl() {
            return false;
        }
        if alt && !self.has_alt() {
            return false;
        }
        self.contains(usage)
    }

    /// Build the key table for a declared device from its current bindings.
    #[must_use]
    pub fn for_declared(
        plugged: &[(DevicePath, &DeviceDecl)],
        path: DevicePath,
        keys: &'static DeviceKeys,
        bindings: &DeclaredBindings,
    ) -> Self {
        let defaults = declared::edit::default_key_sources(plugged, path);
        let mut table = Self::EMPTY;
        for (spec, fallback) in keys.keys.iter().zip(defaults) {
            let sources = bindings
                .row(path, keys.key, spec.key)
                .unwrap_or(fallback.as_slice());
            for source in sources {
                if let HostSource::Control(Control::Key(usage)) = *source {
                    table.insert(usage);
                }
            }
        }
        table
    }

    /// Build the key table for the legacy SC-3000 keyboard (until step 11).
    #[must_use]
    pub fn for_sc_keyboard(profiles: &ProfileBindings) -> Self {
        let custom = profiles.devices.get(&(0, Profile::ScKeyboard));
        let mut table = Self::EMPTY;
        for (row, keys) in SC_KEYS.iter().enumerate() {
            for (bit, &usage) in keys.iter().enumerate() {
                if usage == 0 {
                    continue;
                }
                let contact = u16::try_from(row * 16 + bit).unwrap_or(0);
                if let Some(bound) = custom.and_then(|rows| rows.get(&contact)) {
                    if let Some(Control::Key(u)) = *bound {
                        table.insert(u);
                    }
                } else {
                    table.insert(usage);
                    // Right Shift shares Left Shift's default contact.
                    if usage == 0xe1 {
                        table.insert(0xe5);
                    }
                }
            }
        }
        let reset = u16::from(SC_RESET);
        if let Some(bound) = custom.and_then(|rows| rows.get(&reset)) {
            if let Some(Control::Key(u)) = *bound {
                table.insert(u);
            }
        } else {
            table.insert(0x4c);
        }
        table
    }

    /// Build the key table for the legacy Odyssey² keyboard (until step 10).
    #[must_use]
    pub fn for_odyssey2(profiles: &ProfileBindings) -> Self {
        let custom = profiles.devices.get(&(0, Profile::Odyssey2Keyboard));
        let mut table = Self::EMPTY;
        for (action, _, usage) in odyssey2::actions() {
            let control = custom
                .and_then(|rows| rows.get(&action).copied())
                .unwrap_or(usage.map(Control::Key));
            if let Some(Control::Key(u)) = control {
                table.insert(u);
            }
        }
        table
    }

    /// Build the key table for a legacy Mega Drive / SNES keyboard on `port`
    /// (`SaturnKeyboard`, `Ps2Keyboard`, or `XbandKeyboard`).
    #[must_use]
    pub fn for_md_keyboard(port: usize, profile: Profile, profiles: &ProfileBindings) -> Self {
        let custom = profiles.devices.get(&(port, profile));
        let mut table = Self::EMPTY;
        for &(usage, _, code) in top_host_api::keyboard::SATURN_KEYS {
            let action = u16::from(code);
            let control = custom
                .and_then(|rows| rows.get(&action).copied())
                .unwrap_or((usage != 0).then_some(Control::Key(usage)));
            if let Some(Control::Key(u)) = control {
                table.insert(u);
            }
        }
        table
    }

    /// Build the key table for the Atari 2600 `CompuMate` keyboard.
    #[must_use]
    pub fn for_compumate() -> Self {
        let mut table = Self::EMPTY;
        for usage in atari::compumate_usages() {
            table.insert(usage);
        }
        table
    }

    /// Build the key table for the Atari XEGS detachable keyboard.
    #[must_use]
    pub fn for_a8_keyboard() -> Self {
        let mut table = Self::EMPTY;
        for usage in a8::keyboard_usages() {
            table.insert(usage);
        }
        table
    }
}

/// Which device currently holds the host keyboard in typing mode, together
/// with the bound host keys that go to it (ADR-0067 §4.2, H5–H8) and its
/// active character strokes when layout by character is selected (§4.4, H13).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TypingTarget {
    pub path: DevicePath,
    pub keys: TypingKeys,
    /// Character table when `KeyLayout::Character` is active; empty for
    /// `KeyLayout::Position`.
    pub characters: &'static [Stroke],
}

impl TypingTarget {
    /// Whether this physical key press goes to the guest rather than staying
    /// with the desktop (H6, H7, H13, H15).
    #[must_use]
    pub fn takes(
        &self,
        usage: u16,
        ctrl: bool,
        alt: bool,
        gui: bool,
        character: Option<char>,
    ) -> bool {
        if gui || is_system_key(usage) || (alt && usage == F4_USAGE) {
            return false;
        }
        if !(ctrl && !alt && !self.keys.has_ctrl())
            && let Some(ch) = character
            && self.characters.iter().any(|stroke| stroke.character == ch)
        {
            return true;
        }
        self.keys.takes(usage, ctrl, alt, gui)
    }
}

/// Whether a declared key table needs typing mode at all (H2, H4): true when
/// at least one key is not a quick key.
#[must_use]
pub fn has_non_quick_keys(keys: &DeviceKeys) -> bool {
    keys.keys.iter().any(|key| !key.quick)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Desktop keys tested against every keyboard device (ADR-0067 §11 step 6).
    const PROBES: &[(&str, u16, bool, bool, bool)] = &[
        ("A", 0x04, false, false, false),
        ("P (Pause)", 0x13, false, false, false),
        ("Space (Fast-forward)", 0x2c, false, false, false),
        ("1", 0x1e, false, false, false),
        ("Escape", 0x29, false, false, false),
        ("Ctrl+Alt+Escape", 0x29, true, true, false),
        ("Cmd+Alt+Escape", 0x29, false, true, true),
        ("F1 (Load slot)", 0x3a, false, false, false),
        ("F2 (Save slot)", 0x3b, false, false, false),
        ("F5 (Continue)", 0x3e, false, false, false),
        ("F11 (Fullscreen)", 0x44, false, false, false),
        ("F12 (Screenshot)", 0x45, false, false, false),
        ("Ctrl+K (Palette)", 0x0e, true, false, false),
        ("Alt+F4 (Exit)", 0x3d, false, true, false),
        ("Cmd+Q (Exit)", 0x14, false, false, true),
        ("Left GUI", 0xe3, false, false, true),
        ("Right GUI", 0xe7, false, false, true),
        ("LCtrl", 0xe0, true, false, false),
        ("LAlt", 0xe2, false, true, false),
    ];

    fn desktop_keys(table: &TypingKeys) -> Vec<&'static str> {
        PROBES
            .iter()
            .filter(|&&(_, usage, ctrl, alt, gui)| {
                !table.exits(usage, ctrl, alt, gui) && !table.takes(usage, ctrl, alt, gui)
            })
            .map(|&(name, ..)| name)
            .collect()
    }

    #[test]
    fn desktop_keys_match_each_device_declaration() {
        let profiles = ProfileBindings::default();

        // SC-3000: no Escape, no Ctrl/Alt, no F1-F12.
        let sc = TypingKeys::for_sc_keyboard(&profiles);
        assert!(!sc.has_escape());
        assert!(sc.exits(0x29, false, false, false));
        assert!(sc.exits(0x29, true, true, false));
        assert!(!sc.exits(0x29, false, true, true));
        assert_eq!(
            desktop_keys(&sc),
            [
                "Cmd+Alt+Escape",
                "F1 (Load slot)",
                "F2 (Save slot)",
                "F5 (Continue)",
                "F11 (Fullscreen)",
                "F12 (Screenshot)",
                "Ctrl+K (Palette)",
                "Alt+F4 (Exit)",
                "Cmd+Q (Exit)",
                "Left GUI",
                "Right GUI",
                "LCtrl",
                "LAlt",
            ]
        );

        // Odyssey²: no Escape, no Ctrl/Alt, no F1-F12.
        let o2 = TypingKeys::for_odyssey2(&profiles);
        assert!(!o2.has_escape());
        assert_eq!(desktop_keys(&o2), desktop_keys(&sc));

        // CompuMate: has Ctrl (Function), no Escape, no Alt, no F1-F12.
        // Unlike before step 6, F1-F12 stay with the desktop!
        let mate = TypingKeys::for_compumate();
        assert!(!mate.has_escape());
        assert!(mate.has_ctrl());
        assert!(!mate.has_alt());
        assert_eq!(
            desktop_keys(&mate),
            [
                "Cmd+Alt+Escape",
                "F1 (Load slot)",
                "F2 (Save slot)",
                "F5 (Continue)",
                "F11 (Fullscreen)",
                "F12 (Screenshot)",
                "Alt+F4 (Exit)",
                "Cmd+Q (Exit)",
                "Left GUI",
                "Right GUI",
                "LAlt",
            ]
        );

        // Atari XEGS: has Escape, Ctrl, F2-F8; no Alt, no F1/F11/F12.
        let a8 = TypingKeys::for_a8_keyboard();
        assert!(a8.has_escape());
        assert!(!a8.exits(0x29, false, false, false));
        assert!(a8.exits(0x29, true, true, false));
        assert_eq!(
            desktop_keys(&a8),
            [
                "Cmd+Alt+Escape",
                "F1 (Load slot)",
                "F11 (Fullscreen)",
                "F12 (Screenshot)",
                "Alt+F4 (Exit)",
                "Cmd+Q (Exit)",
                "Left GUI",
                "Right GUI",
                "LAlt",
            ]
        );

        // Saturn / PS/2 / XBAND: has Escape, Ctrl, Alt, F1-F12; system keys
        // (GUI), Cmd+Q and Alt+F4 stay with the desktop (H7, Q4).
        let saturn = TypingKeys::for_md_keyboard(0, Profile::SaturnKeyboard, &profiles);
        assert!(saturn.has_escape());
        assert!(!saturn.exits(0x29, false, false, false));
        assert!(saturn.exits(0x29, true, true, false));
        assert_eq!(
            desktop_keys(&saturn),
            [
                "Cmd+Alt+Escape",
                "Alt+F4 (Exit)",
                "Cmd+Q (Exit)",
                "Left GUI",
                "Right GUI",
            ]
        );
    }

    #[test]
    fn rebinding_a_guest_key_updates_the_desktop_boundary_and_blocks_system_keys() {
        let mut profiles = ProfileBindings::default();
        // Bind SC-3000 Escape (custom) -> plain Escape now goes to guest, only Ctrl+Alt+Esc exits.
        profiles
            .devices
            .entry((0, Profile::ScKeyboard))
            .or_default()
            .insert(0x00, Some(Control::Key(0x29)));
        // Attempting to bind a system key (0xe3) is refused by H7.
        profiles
            .devices
            .entry((0, Profile::ScKeyboard))
            .or_default()
            .insert(0x01, Some(Control::Key(0xe3)));
        let sc = TypingKeys::for_sc_keyboard(&profiles);
        assert!(sc.has_escape());
        assert!(!sc.exits(0x29, false, false, false));
        assert!(sc.takes(0x29, false, false, false));
        assert!(sc.exits(0x29, true, true, false));
        assert!(!sc.contains(0xe3));
        assert!(!sc.takes(0xe3, false, false, false));
    }

    #[test]
    fn typing_target_character_layout_admits_iso_chars_and_keeps_desktop_rules() {
        const STROKES: &[Stroke] = &[Stroke {
            character: '<',
            code: 6,
            with: Some(0),
        }];
        let mut keys = TypingKeys::EMPTY;
        keys.insert(0x04); // A
        let target = TypingTarget {
            path: DevicePath::CONSOLE,
            keys,
            characters: STROKES,
        };
        // ISO key 0x64 is not in `keys`, but its character '<' is in `characters`.
        assert!(target.takes(0x64, false, false, false, Some('<')));
        // Unmapped character falls back to positional `keys.takes`.
        assert!(target.takes(0x04, false, false, false, Some('é')));
        assert!(!target.takes(0x64, false, false, false, Some('é')));
        // Desktop rules (H6, H7) still win even with a matching character.
        assert!(!target.takes(0x64, false, false, true, Some('<')));
        assert!(!target.takes(0x3d, false, true, false, Some('<')));
        assert!(!target.takes(0x64, true, false, false, Some('<')));
    }
}
