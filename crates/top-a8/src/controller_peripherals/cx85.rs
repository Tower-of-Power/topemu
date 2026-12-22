// SPDX-License-Identifier: MPL-2.0
//! Atari CX85 five-bit key encoder and hold behavior (controller peripherals §4).

use top_state::pod_struct;

use super::button_pot;
use crate::controller::PotDrive;

/// CX85 keys with their five-bit encoder values.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Cx85Key {
    Zero = 0x1C,
    One = 0x19,
    Two = 0x1A,
    Three = 0x1B,
    Four = 0x11,
    Five = 0x12,
    Six = 0x13,
    Seven = 0x15,
    Eight = 0x16,
    Nine = 0x17,
    Decimal = 0x1D,
    Minus = 0x1F,
    Enter = 0x1E,
    Escape = 0x0C,
    No = 0x14,
    Delete = 0x10,
    Yes = 0x18,
}

/// Last code and ready contact, including the open power-on data state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Cx85State {
    code: Option<u8>,
    ready: bool,
}

pod_struct!(Cx85State {
    1 => code: Option<u8>,
    2 => ready: bool,
});

/// CX85 keypad connected to one controller jack.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Cx85(Cx85State);

impl Cx85 {
    /// Pressing any key replaces the data. Releasing any key clears ready.
    pub fn set_key(&mut self, key: Cx85Key, pressed: bool) {
        if pressed {
            self.0.code = Some(key as u8);
        }
        self.0.ready = pressed;
    }

    #[must_use]
    pub const fn direction_levels(self) -> u8 {
        match self.0.code {
            Some(code) => code & 15,
            None => 15,
        }
    }

    #[must_use]
    pub const fn trigger_level(self) -> bool {
        !self.0.ready
    }

    #[must_use]
    pub const fn pot_drives(self) -> [PotDrive; 2] {
        let b = match self.0.code {
            Some(code) => button_pot(code & 16 != 0),
            None => PotDrive::Open,
        };
        [PotDrive::Open, b]
    }

    #[must_use]
    pub const fn state(self) -> Cx85State {
        self.0
    }

    #[must_use]
    pub const fn from_state(state: Cx85State) -> Self {
        Self(state)
    }
}
