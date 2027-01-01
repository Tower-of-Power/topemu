// SPDX-License-Identifier: MPL-2.0
//! CAT702 security chip of the Sony ZN boards.
//!
//! # Used in
//! - Sony ZN-1 and ZN-2: one chip on the motherboard, with the key of the
//!   licensee, and one on the game board, with the key of the game.
//!
//! # Overview
//! A 20-pin chip with a select, a clock, a data input and a data output. The
//! boot ROM sends bytes to both chips and compares the answers. The chip has
//! eight bits of state, and every step is linear over single bits: the new
//! state is the exclusive or of the columns whose state bit is set. A chip
//! differs from another only in the eight bytes of its key \[1].
//!
//! # Register / port map
//! None. The four lines are [`SecurityChip::select`],
//! [`SecurityChip::fall`], [`SecurityChip::rise`] and
//! [`SecurityChip::output`].
//!
//! # Behaviour and quirks
//! Single-source \[1].
//! 1. Selecting the chip loads the state `FC` and goes to bit 0. Bytes that
//!    follow under the same selection continue from the state they find.
//! 2. On the falling edge of bit 0, a fixed map is applied to the state. Then
//!    bit n of the state goes to the output, lowest bit first.
//! 3. On the rising edge, a low data input applies the map of bit n. A high
//!    input leaves the state alone. Then n advances, and 7 is followed by 0.
//! 4. The key has the columns of the map of bit 0. The other seven maps
//!    follow from it, see [`Cipher::new`].
//! 5. The output is high while the chip is not selected, and until the first
//!    falling edge after it is selected.
//! 6. A chip that is deselected in the middle of a byte forgets the byte.
//!
//! # Known unknowns
//! U-6000 covers the selection on the ZN boards. How long the output takes to
//! follow the clock is not known, and here it takes no time.
//!
//! # References
//! - \[1] MAME 7713cf7196a5f412c206117ce2c0d01320e5379f,
//!   `src/devices/machine/cat702.cpp:25–90` (description of the chip) and
//!   `:145–254` (its behaviour).

use top_state::pod_struct;

const START: u8 = 0xfc;
/// Columns of the fixed map at the start of a byte (quirk 2).
const FIXED: [u8; 8] = [0xff, 0xfe, 0xfc, 0xf8, 0xf0, 0xe0, 0xc0, 0x7f];

/// Exclusive or of the columns whose state bit is set.
fn apply(columns: &[u8; 8], state: u8) -> u8 {
    columns
        .iter()
        .enumerate()
        .filter(|(bit, _)| (state >> bit) & 1 != 0)
        .fold(0, |sum, (_, column)| sum ^ column)
}

/// One step of the shift register that joins the map of a bit to the next.
const fn advance(column: u8) -> u8 {
    (column << 1) | (((column >> 7) ^ (column >> 6)) & 1)
}

/// The eight maps of a chip, worked out from its key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cipher([[u8; 8]; 8]);

impl Cipher {
    /// Takes the eight bytes that tell this chip from the others.
    ///
    /// The columns of a bit are the columns of the bit before, one place up
    /// and one step of the shift register further. The last column also takes
    /// the first one in.
    #[must_use]
    pub fn new(key: [u8; 8]) -> Self {
        let mut maps = [key; 8];
        let mut columns = key;
        for map in &mut maps[1..] {
            columns.rotate_right(1);
            columns = columns.map(advance);
            columns[7] ^= columns[0];
            *map = columns;
        }
        Self(maps)
    }
}

/// The state of a chip. Its [`Cipher`] stays outside, with the ROMs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SecurityChip {
    state: u8,
    bit: u8,
    selected: bool,
    output: bool,
}

pod_struct!(SecurityChip {
    1 => state: u8,
    2 => bit: u8 => 0..8,
    3 => selected: bool,
    4 => output: bool,
});

impl Default for SecurityChip {
    fn default() -> Self {
        Self::new()
    }
}

impl SecurityChip {
    /// A chip that is not selected.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: START,
            bit: 0,
            selected: false,
            output: true,
        }
    }

    /// Moves the select line. Only a change counts (quirks 1 and 5).
    pub const fn select(&mut self, selected: bool) {
        if self.selected != selected {
            *self = Self {
                selected,
                ..Self::new()
            };
        }
    }

    /// The clock falls.
    pub fn fall(&mut self) {
        if self.selected {
            if self.bit == 0 {
                self.state = apply(&FIXED, self.state);
            }
            self.output = (self.state >> self.bit) & 1 != 0;
        }
    }

    /// The clock rises with this level on the data input.
    pub fn rise(&mut self, cipher: &Cipher, data: bool) {
        if self.selected {
            if !data {
                self.state = apply(&cipher.0[usize::from(self.bit)], self.state);
            }
            self.bit = (self.bit + 1) % 8;
        }
    }

    /// Level of the data output.
    #[must_use]
    pub const fn output(&self) -> bool {
        self.output
    }
}
