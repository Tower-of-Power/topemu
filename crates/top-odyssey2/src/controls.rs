// SPDX-License-Identifier: MPL-2.0
//! Keyboard matrix, joysticks and external RAM. Note numbers refer to
//! the crate header.

use top_state::Pod;

use crate::{
    EXTERNAL_RAM_LEN,
    ports::{p2, scan_enabled},
};

/// Keyboard rows.
pub const ROWS: usize = 6;
/// Keys per row.
pub const COLUMNS: u8 = 8;

/// The 46 keys of the matrix on the membrane keyboard. The value is the key code,
/// `row × 8 + column` (note 2). Positions 10 and 11 have no key. RESET
/// is not in the matrix.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Key {
    Digit0 = 0,
    Digit1 = 1,
    Digit2 = 2,
    Digit3 = 3,
    Digit4 = 4,
    Digit5 = 5,
    Digit6 = 6,
    Digit7 = 7,
    Digit8 = 8,
    Digit9 = 9,
    Space = 12,
    Question = 13,
    L = 14,
    P = 15,
    Plus = 16,
    W = 17,
    E = 18,
    R = 19,
    T = 20,
    U = 21,
    I = 22,
    O = 23,
    Q = 24,
    S = 25,
    D = 26,
    F = 27,
    G = 28,
    H = 29,
    J = 30,
    K = 31,
    A = 32,
    Z = 33,
    X = 34,
    C = 35,
    V = 36,
    B = 37,
    M = 38,
    Period = 39,
    Minus = 40,
    Multiply = 41,
    Divide = 42,
    Equals = 43,
    Yes = 44,
    No = 45,
    Clear = 46,
    Enter = 47,
}

impl Key {
    /// Every key, in the order of the codes.
    pub const ALL: [Self; 46] = [
        Self::Digit0,
        Self::Digit1,
        Self::Digit2,
        Self::Digit3,
        Self::Digit4,
        Self::Digit5,
        Self::Digit6,
        Self::Digit7,
        Self::Digit8,
        Self::Digit9,
        Self::Space,
        Self::Question,
        Self::L,
        Self::P,
        Self::Plus,
        Self::W,
        Self::E,
        Self::R,
        Self::T,
        Self::U,
        Self::I,
        Self::O,
        Self::Q,
        Self::S,
        Self::D,
        Self::F,
        Self::G,
        Self::H,
        Self::J,
        Self::K,
        Self::A,
        Self::Z,
        Self::X,
        Self::C,
        Self::V,
        Self::B,
        Self::M,
        Self::Period,
        Self::Minus,
        Self::Multiply,
        Self::Divide,
        Self::Equals,
        Self::Yes,
        Self::No,
        Self::Clear,
        Self::Enter,
    ];

    /// The key code.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// The matrix row, 0 to 5.
    #[must_use]
    pub const fn row(self) -> u8 {
        self.code() / COLUMNS
    }

    /// The matrix column, 0 to 7.
    #[must_use]
    pub const fn column(self) -> u8 {
        self.code() % COLUMNS
    }
}

/// Keys held down, one bit per column in each row.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Keyboard {
    #[id(1)]
    rows: [u8; ROWS],
}

impl Default for Keyboard {
    fn default() -> Self {
        Self::new()
    }
}

impl Keyboard {
    /// A keyboard with no key held.
    #[must_use]
    pub const fn new() -> Self {
        Self { rows: [0; ROWS] }
    }

    /// Presses or releases a key.
    pub fn set_key(&mut self, key: Key, pressed: bool) {
        let row = &mut self.rows[usize::from(key.row())];
        let bit = 1 << key.column();
        if pressed {
            *row |= bit;
        } else {
            *row &= !bit;
        }
    }

    /// Whether a key is held.
    #[must_use]
    pub const fn pressed(&self, key: Key) -> bool {
        self.rows[key.row() as usize] & (1 << key.column()) != 0
    }

    /// Whether every held position has a key (note 2).
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.rows[1] & 0x0c == 0
    }

    /// The level the keyboard encoder puts on the port 2 pins, given the
    /// two port latches. Lines it does not drive read 1.
    ///
    /// With the scanner enabled and a key of the selected row down, b4
    /// is 0 and b5–b7 carry 7 minus the column number. With several keys
    /// down the highest column is reported (note 2).
    #[must_use]
    pub fn port2_pins(&self, port1: u8, port2: u8) -> u8 {
        if !scan_enabled(port1) {
            return 0xff;
        }
        let row = usize::from(port2 & p2::ROW_MASK);
        let Some(&keys) = self.rows.as_slice().get(row) else {
            return 0xff;
        };
        Self::encode(keys)
    }

    pub(crate) fn encode(keys: u8) -> u8 {
        if keys == 0 {
            return 0xff;
        }
        // The leading zeros of the row byte are 7 minus its top column.
        let code = keys.leading_zeros().to_le_bytes()[0];
        !(p2::KEY_N | p2::COLUMN_MASK) | (code << p2::COLUMN_SHIFT)
    }
}

/// Joystick contacts (note 3).
pub mod stick {
    pub const UP: u8 = 0x01;
    pub const RIGHT: u8 = 0x02;
    pub const DOWN: u8 = 0x04;
    pub const LEFT: u8 = 0x08;
    pub const BUTTON: u8 = 0x10;
    /// All five contacts.
    pub const MASK: u8 = 0x1f;
}

/// Both joysticks: one byte of closed contacts each, bits as in
/// [`stick`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Joysticks {
    #[id(1)]
    closed: [u8; 2],
}

impl Default for Joysticks {
    fn default() -> Self {
        Self::new()
    }
}

impl Joysticks {
    /// Both joysticks at rest.
    #[must_use]
    pub const fn new() -> Self {
        Self { closed: [0; 2] }
    }

    /// Sets the closed contacts of joystick 0 (left) or 1 (right).
    pub fn set(&mut self, joystick: usize, closed: u8) {
        if let Some(entry) = self.closed.as_mut_slice().get_mut(joystick) {
            *entry = closed & stick::MASK;
        }
    }

    /// Whether only existing contacts are closed.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        (self.closed[0] | self.closed[1]) & !stick::MASK == 0
    }

    /// The byte a joystick buffer puts on the data bus for `INS A,BUS`,
    /// or `None` when no buffer is enabled.
    ///
    /// The board calls this only when neither the video chip nor the RAM
    /// is selected. Row select 0 enables the left joystick and 1 the
    /// right one (note 3). Contacts read 0 when closed; the three
    /// upper bits are not driven and read 1.
    #[must_use]
    pub const fn bus(&self, port1: u8, port2: u8) -> Option<u8> {
        if !scan_enabled(port1) {
            return None;
        }
        match port2 & p2::ROW_MASK {
            0 => Some(!self.closed[0]),
            1 => Some(!self.closed[1]),
            _ => None,
        }
    }
}

/// The 128 bytes of external RAM (note 5).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct ExternalRam {
    #[id(1)]
    bytes: [u8; EXTERNAL_RAM_LEN],
}

impl ExternalRam {
    /// RAM filled with zeros, so that a run is reproducible.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            bytes: [0; EXTERNAL_RAM_LEN],
        }
    }

    /// Reads a byte, or `None` for `$80–$FF`, which the RAM does not
    /// drive (U-4192).
    #[must_use]
    pub fn read(&self, address: u8) -> Option<u8> {
        self.bytes.as_slice().get(usize::from(address)).copied()
    }

    /// Writes a byte. Returns `false` for `$80–$FF`: the write belongs to
    /// an add-on or a cartridge latch.
    pub fn write(&mut self, address: u8, data: u8) -> bool {
        match self.bytes.as_mut_slice().get_mut(usize::from(address)) {
            Some(byte) => {
                *byte = data;
                true
            }
            None => false,
        }
    }
}

impl Default for ExternalRam {
    fn default() -> Self {
        Self::new()
    }
}
