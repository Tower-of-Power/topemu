// SPDX-License-Identifier: MPL-2.0
//! The hand controller: contacts and the port value (lib.rs note 6).

use top_state::Pod;

/// Keypad keys, in pattern-table order.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
#[repr(u8)]
pub enum Key {
    One = 0,
    Two = 1,
    Three = 2,
    Four = 3,
    Five = 4,
    Six = 5,
    Seven = 6,
    Eight = 7,
    Nine = 8,
    Clear = 9,
    Zero = 10,
    Enter = 11,
}

/// The three distinct action contacts. Both top buttons close the same one.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
#[repr(u8)]
pub enum Action {
    Top = 0,
    BottomLeft = 1,
    BottomRight = 2,
}

/// Port pattern of each keypad key, one bit set per closed line.
pub const KEY_PATTERNS: [u8; 12] = [
    0x81, 0x41, 0x21, 0x82, 0x42, 0x22, 0x84, 0x44, 0x24, 0x88, 0x48, 0x28,
];

/// Port pattern of each action contact. Which bottom button owns which of
/// the last two patterns is single-sourced (U-4307).
pub const ACTION_PATTERNS: [u8; 3] = [0xa0, 0x60, 0xc0];

/// Port pattern of the sixteen disc directions, clockwise from north in
/// steps of 22.5 degrees (the starting direction is single-sourced, U-4307).
pub const DISC_PATTERNS: [u8; 16] = [
    0x04, 0x14, 0x16, 0x06, 0x02, 0x12, 0x13, 0x03, 0x01, 0x11, 0x19, 0x09, 0x08, 0x18, 0x1c, 0x0c,
];

/// Number of disc directions.
pub const DISC_DIRECTIONS: u8 = 16;

/// The two controller sockets in AY port order, A then B.
#[must_use]
pub fn pins([left, right]: [Contacts; 2]) -> [u8; 2] {
    [right.port(), left.port()]
}

/// The closed contacts of one hand controller.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct Contacts {
    /// One bit per [`Key`], by discriminant.
    #[id(1)]
    pub keys: u16,
    /// One bit per [`Action`], by discriminant.
    #[id(2)]
    pub actions: u8,
    /// Disc direction plus one, or zero when the disc is released.
    #[id(3)]
    pub disc: u8,
}

impl Contacts {
    /// Nothing pressed.
    pub const RELEASED: Self = Self {
        keys: 0,
        actions: 0,
        disc: 0,
    };

    /// Presses or releases a keypad key.
    pub fn set_key(&mut self, key: Key, pressed: bool) {
        let bit = 1u16 << (key as u8);
        if pressed {
            self.keys |= bit;
        } else {
            self.keys &= !bit;
        }
    }

    /// Presses or releases an action contact.
    pub fn set_action(&mut self, action: Action, pressed: bool) {
        let bit = 1u8 << (action as u8);
        if pressed {
            self.actions |= bit;
        } else {
            self.actions &= !bit;
        }
    }

    /// Points the disc at `direction` (0..=15, clockwise from north), or
    /// releases it.
    pub fn set_disc(&mut self, direction: Option<u8>) {
        self.disc = direction.map_or(0, |index| (index % DISC_DIRECTIONS) + 1);
    }

    /// Whether every set contact exists.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.keys < 1 << KEY_PATTERNS.len()
            && self.actions < 1 << ACTION_PATTERNS.len()
            && self.disc <= DISC_DIRECTIONS
    }

    /// The byte the sound chip port reads: the inverted OR of the patterns
    /// of every closed contact.
    #[must_use]
    pub fn port(&self) -> u8 {
        let mut closed = 0u8;
        for (index, pattern) in KEY_PATTERNS.iter().enumerate() {
            if self.keys & (1u16 << index) != 0 {
                closed |= pattern;
            }
        }
        for (index, pattern) in ACTION_PATTERNS.iter().enumerate() {
            if self.actions & (1u8 << index) != 0 {
                closed |= pattern;
            }
        }
        if let Some(pattern) = self
            .disc
            .checked_sub(1)
            .and_then(|index| DISC_PATTERNS.as_slice().get(usize::from(index)))
        {
            closed |= pattern;
        }
        !closed
    }
}
