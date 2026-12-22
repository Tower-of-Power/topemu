// SPDX-License-Identifier: MPL-2.0
//! Atari 8-bit console panel switches.
//!
//! Start, Select and Option drive active-low connector bits 0, 1 and 2.
//! GTIA owns CONSOL readback and the speaker output. Reset has a separate
//! contact and the board owns its model-specific delivery.
//!
//! 1. The console panel remains usable when the detachable keyboard is absent.
//! 2. A new Reset closure supplies one accepted press. Physical qualification
//!    of the 400/800 RNMI line is unresolved (U-3302).
//!
//! References: ADR-0039 §3 and the reset and keyboard panel notes in
//! `top-machine-a8/src/lib.rs`.

/// Switches on the console panel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum ConsoleKey {
    Start = 0,
    Select = 1,
    Option = 2,
    Reset = 3,
}

top_state::pod_enum!(ConsoleKey: u8 { Start = 0, Select = 1, Option = 2, Reset = 3 });

/// Held console panel contacts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConsolePanel {
    closed: u8,
}

top_state::pod_struct!(ConsolePanel {
    1 => closed: u8 => 0..16,
});

impl Default for ConsolePanel {
    fn default() -> Self {
        Self::RELEASED
    }
}

impl ConsolePanel {
    const RELEASED: Self = Self { closed: 0 };

    /// Change a switch and return true on a new Reset closure.
    pub fn set_key(&mut self, key: ConsoleKey, pressed: bool) -> bool {
        let mask = 1 << (key as u8);
        let newly_closed = pressed && self.closed & mask == 0;
        self.closed = (self.closed & !mask) | (u8::from(pressed) * mask);
        key == ConsoleKey::Reset && newly_closed
    }

    /// Active-low Start, Select and Option levels in bits 0 through 2.
    #[must_use]
    pub const fn consol_levels(self) -> u8 {
        !self.closed & 0b111
    }

    /// Whether the separate Reset contact is closed.
    #[must_use]
    pub const fn reset_pressed(self) -> bool {
        self.closed & (1 << (ConsoleKey::Reset as u8)) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn console_keys_drive_their_own_active_low_bits() {
        let mut panel = ConsolePanel::default();
        assert_eq!(panel.consol_levels(), 0b111);
        for (key, levels) in [
            (ConsoleKey::Start, 0b110),
            (ConsoleKey::Select, 0b100),
            (ConsoleKey::Option, 0b000),
        ] {
            assert!(!panel.set_key(key, true));
            assert_eq!(panel.consol_levels(), levels);
        }
        panel.set_key(ConsoleKey::Select, false);
        assert_eq!(panel.consol_levels(), 0b010);
    }

    #[test]
    fn reset_press_is_separate_and_fires_once_per_closure() {
        let mut panel = ConsolePanel::default();
        panel.set_key(ConsoleKey::Option, true);
        assert!(panel.set_key(ConsoleKey::Reset, true));
        assert!(panel.reset_pressed());
        assert!(!panel.set_key(ConsoleKey::Reset, true));
        assert!(!panel.set_key(ConsoleKey::Reset, false));
        assert!(!panel.reset_pressed());
        assert!(panel.set_key(ConsoleKey::Reset, true));
        assert_eq!(panel.consol_levels(), 0b011);
    }
}
