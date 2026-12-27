// SPDX-License-Identifier: MPL-2.0
//! Electrical contacts on the paired controller plug and fixed panel.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Player {
    One,
    Two,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Row {
    Pad(Player),
    Functions,
    Movement,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Button {
    Sl = 0x04,
    Sr = 0x08,
    Down = 0x10,
    Left = 0x20,
    Up = 0x40,
    Right = 0x80,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Key {
    Enter,
    Pallet,
    Mode,
    Monitor,
    One,
    Two,
    ColorLeft,
    ColorRight,
    CursorLeft,
    CursorUp,
    CursorDown,
    CursorRight,
}

/// Closed contacts read as ones. An unplugged pair has both pad rows clear.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Inputs {
    pads: [u8; 2],
    functions: u8,
    movement: u8,
}

impl Inputs {
    /// Contact levels in ascending port order, E800 through EE00.
    #[must_use]
    pub const fn rows(&self) -> [u8; 4] {
        [self.pads[0], self.functions, self.movement, self.pads[1]]
    }

    /// Restore the four electrical rows. Bits zero and one are undriven.
    #[must_use]
    pub const fn from_rows([one, functions, movement, two]: [u8; 4]) -> Option<Self> {
        if (one | functions | movement | two) & 3 != 0 {
            return None;
        }
        Some(Self {
            pads: [one, two],
            functions,
            movement,
        })
    }

    #[must_use]
    pub const fn read(&self, row: Row) -> u8 {
        match row {
            Row::Pad(player) => self.pads[player as usize],
            Row::Functions => self.functions,
            Row::Movement => self.movement,
        }
    }

    pub fn set_button(&mut self, player: Player, button: Button, closed: bool) {
        set_contact(&mut self.pads[player as usize], button as u8, closed);
    }

    /// Test a contact using the same wiring as a panel transition.
    #[must_use]
    pub fn key_down(mut self, key: Key) -> bool {
        let held = self;
        self.set_key(key, false);
        self != held
    }

    pub fn set_key(&mut self, key: Key, closed: bool) {
        let (row, mask) = match key {
            Key::Enter => (&mut self.functions, 0x04),
            Key::Pallet => (&mut self.functions, 0x08),
            Key::Mode => (&mut self.functions, 0x10),
            Key::Monitor => (&mut self.functions, 0x20),
            Key::One => (&mut self.functions, 0x40),
            Key::Two => (&mut self.functions, 0x80),
            Key::ColorLeft => (&mut self.movement, 0x04),
            Key::ColorRight => (&mut self.movement, 0x08),
            Key::CursorLeft => (&mut self.movement, 0x10),
            Key::CursorUp => (&mut self.movement, 0x20),
            Key::CursorDown => (&mut self.movement, 0x40),
            Key::CursorRight => (&mut self.movement, 0x80),
        };
        set_contact(row, mask, closed);
    }

    pub fn unplug(&mut self) {
        self.pads = [0; 2];
    }
}

fn set_contact(row: &mut u8, mask: u8, closed: bool) {
    if closed {
        *row |= mask;
    } else {
        *row &= !mask;
    }
}
