// SPDX-License-Identifier: MPL-2.0
//! The Blitter data path and colour-clock sequencer.
//!
//! [`Blitter::request`] supplies the next slot request to
//! [`crate::slot::Allocator::grant_with_blitter`]. Then [`Blitter::clock`]
//! advances at most one colour clock. [`Blitter::step`] runs the same data
//! path by whole words or pixels when there is no competing bus user.
//!
//! # Register map
//!
//! ```text
//! $002  DMACONR  14 BBUSY, 13 BZERO, 10–0 DMA control
//! $058  BLTSIZE  15–6 rows, 5–0 words per row; starts a blit
//! $05C  BLTSIZV  14–0 rows; stores height without starting
//! $05E  BLTSIZH  10–0 words per row; starts with the stored height
//! ```
//!
//! The enhanced size registers treat zero as 32768 rows or 2048 words.
//! The original size register treats zero as 1024 rows or 64 words.
//! (Official \[1]\[2] for the fields and start writes, consensus
//! \[9]\[10] for zero in the enhanced pair and the height stored by
//! `BLTSIZE` for a later `BLTSIZH`.)
//!
//! # Behaviour and quirks
//!
//! 1. A is masked before it is shifted: the first word of a row with
//!    `BLTAFWM`, the last with `BLTALWM`, a single-word row with both.
//!    Zeros enter the first word of the blit; every later word, also the
//!    first of the next row, takes the bits the previous word shifted out.
//!    (Official \[1] "Shifts and Masks".)
//! 2. A channel that is off makes no fetches, but its data register
//!    still takes part in the operation. (Official \[1].)
//! 3. The sources of a second word are fetched before the first result is
//!    written. (Official \[1] "Pipeline Register", table 6-2.)
//! 4. Descending mode subtracts two and the modulo, shifts to the left
//!    and applies `BLTAFWM` to the word fetched first. (Official \[1]
//!    "Descending Mode".)
//! 5. The zero flag looks at the result even when D is off. (Official
//!    \[1] "Zero Flag".)
//! 6. `BLTBDAT` is shifted when it is written, with the shift that
//!    `BLTCON1` holds at that moment. (Official \[1], the warning under
//!    "Shifts and Masks".)
//! 7. Line mode draws one pixel for each row of the size register. The
//!    low word of the A pointer is the error term: when it is negative
//!    only the major axis advances and the B modulo is added, otherwise
//!    both axes advance and the A modulo is added. `SUD` selects a
//!    horizontal major axis, `AUL` moves it up or left, `SUL` moves the
//!    minor axis up or left. (Register setup and octant codes official \[1]
//!    "Line Mode"; the split into steps follows from them.)
//! 8. With `SING` set only the first pixel in each row of the picture is
//!    drawn. (Official \[1].) The remaining pixels leave their write slot
//!    open (single source \[9], `blitter.cpp:1227-1241`).
//! 9. On Alice, a size write that starts a blit sets `BBUSY` even if DMA
//!    is disabled or its first slot is delayed. (Official \[1] for the
//!    change from original to Fat Agnus, single source \[9] on AGA.)
//!    `BZERO` is set on the first startup cycle that advances, then
//!    clears on the first nonzero computed word. (Single source \[9]
//!    for the reset cycle, official \[1] for nonzero results.)
//! 10. A line blit and an area blit with D disabled clear `BBUSY` and
//!     raise the Blitter interrupt at the end of their last group. For an
//!     area blit with D enabled, Alice adds two elapsed colour clocks.
//!     Higher-priority DMA can postpone the final write past that edge.
//!     (Single source \[9], `blitter.cpp:455-464, 1276-1295, 1882-1893`.)
//!
//! # Colour-clock sequences
//!
//! Area mode begins with two internal clocks. Each subsequent group
//! reads one word of each enabled source. D writes the previous result,
//! so its place in the first group is idle. After the last group with D
//! enabled, one colour clock elapses before the last D write can request
//! the bus. The manual's table starts at the first access, leaving out
//! leading internal clocks. Table 6-2 and the speed section agree with
//! the steady area patterns of \[9]. `WinUAE` and vAmiga agree on the two
//! startup cycles and the masks that gain a fill clock. The drain's
//! countdown runs through occupied slots in `WinUAE` (single source \[9]).
//!
//! ```text
//!   USE in BLTCON0    area      area fill
//!   0                 ..        ..
//!   1                 .D        .D.
//!   2                 .C        .C
//!   3                 .CD       .CD
//!   4                 .B.       .B.
//!   5                 .BD       .BD.
//!   6                 .BC       .BC
//!   7                 .BCD      .BCD
//!   8                 A.        A.
//!   9                 AD        AD.
//!   A                 AC        AC
//!   B                 ACD       ACD
//!   C                 AB.       AB.
//!   D                 ABD       ABD.
//!   E                 ABC       ABC
//!   F                 ABCD      ABCD
//! ```
//!
//! A dot leaves the bus open to the processor even with `BLTPRI` set,
//! but the internal cycle waits behind another DMA user or a processor
//! grant forced by the wait limit. A denied transfer retries on the next
//! clock. See [`crate::slot`] for arbitration. (Official \[1] for `BLTPRI`;
//! single source \[9], `blitter.cpp:145-152, 1752-1786` for internal slots.)
//! The documented line setup (width 2, B disabled) uses `.C.D`, four
//! clocks per pixel (official \[1] for the count, consensus \[9]\[10] for
//! the slots). C enables both transfers and the D-enable bit has no
//! effect in this mode (consensus \[9]\[10]).
//!
//! # Known unknowns
//!
//! - `U-4962`: bits that enter `BLTBDAT` from the left when the processor
//!   writes it, the direction in which the line texture is read, both fill
//!   bits set together, and `DOFF`.
//! - `U-4901`: the final area write's priority on CD32, handled in
//!   [`crate::slot`].
//!
//! # References
//!
//! - \[1] Commodore-Amiga, *Amiga Hardware Reference Manual*, 3rd ed.,
//!   chapter 6, [Table 6-2](https://www.amigadev.elowar.com/read/ADCD_2.1/Hardware_Manual_guide/node0127.html),
//!   "Blitter Done Flag", "Zero Flag", "Blitter Speed" and "Blitter
//!   Operations and System DMA", and chapter 7, "DMA Control".
//! - \[2] Commodore,
//!   [*Amiga AA Chipset Specification*](https://shanson.com/spencer/Amiga-AA-Chipset.pdf),
//!   "Blitter Control Registers and Size Registers".
//! - \[9] Toni Wilen, `WinUAE`, hardware-derived DMA study and implementation
//!   at `07491870b61a20a4b6febf977dacbc2bec25437e`,
//!   [`blitter.cpp`](https://github.com/tonioni/WinUAE/blob/07491870b61a20a4b6febf977dacbc2bec25437e/blitter.cpp),
//!   lines 139-236, 411-464, 911-925, 1156-1165, 1191-1296 and 1752-1893;
//!   [`custom.cpp`](https://github.com/tonioni/WinUAE/blob/07491870b61a20a4b6febf977dacbc2bec25437e/custom.cpp),
//!   lines 2362-2396, 3153 and 4042-4094.
//! - \[10] vAmiga at `6691bdd8687f3762bad7cab25feca662964dfb01`,
//!   [`BlitterEvents.cpp`](https://github.com/dirkwhoffmann/vAmiga/blob/6691bdd8687f3762bad7cab25feca662964dfb01/Core/Components/Agnus/Blitter/BlitterEvents.cpp#L27-L58),
//!   lines 27-58, and
//!   [`SlowBlitter.cpp`](https://github.com/dirkwhoffmann/vAmiga/blob/6691bdd8687f3762bad7cab25feca662964dfb01/Core/Components/Agnus/Blitter/SlowBlitter.cpp),
//!   lines 105-115, 517-536 and 837-888;
//!   [`BlitterRegs.cpp`](https://github.com/dirkwhoffmann/vAmiga/blob/6691bdd8687f3762bad7cab25feca662964dfb01/Core/Components/Agnus/Blitter/BlitterRegs.cpp),
//!   lines 294-373.

mod timing;

use crate::blitter::{
    AUL, DESC, DOFF, EFE, FCI, IFE, LINE, SIGN, SING, SUD, SUL, USEA, USEB, USEC, USED, fill,
    function, logic, shift,
};
use crate::regs::Reg;
use top_state::pod_struct;

/// Address bits of a word in the 2 MiB of Chip RAM.
pub(crate) const ADDRESS_MASK: u32 = 0x001F_FFFE;

/// Chip RAM as the Blitter sees it. Addresses are even.
pub trait ChipRam {
    /// Reads a word.
    fn read(&mut self, address: u32) -> u16;
    /// Writes a word.
    fn write(&mut self, address: u32, value: u16);
}

/// A result on its way to memory (quirk 3).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pending {
    /// Where the word goes.
    pub address: u32,
    /// The word.
    pub data: u16,
    /// A word is waiting.
    pub valid: bool,
}

pod_struct!(Pending {
    1 => address: u32 => 0..0x0020_0000,
    2 => data: u16,
    3 => valid: bool,
});

impl Pending {
    /// The state after reset.
    pub const RESET: Self = Self {
        address: 0,
        data: 0,
        valid: false,
    };
}

impl Default for Pending {
    fn default() -> Self {
        Self::RESET
    }
}

/// Registers and progress of the Blitter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Blitter {
    /// `BLTCON0`. Line mode changes the A shift.
    pub control0: u16,
    /// `BLTCON1`. Line mode changes the B shift and `SIGN`.
    pub control1: u16,
    /// `BLTAFWM`.
    pub first_mask: u16,
    /// `BLTALWM`.
    pub last_mask: u16,
    /// Pointers of A, B, C and D.
    pub pointer: [u32; 4],
    /// Modulos of A, B, C and D.
    pub modulo: [u16; 4],
    /// `BLTADAT`.
    pub data_a: u16,
    /// `BLTBDAT`.
    pub data_b: u16,
    /// `BLTCDAT`.
    pub data_c: u16,
    /// The masked A word before the current one.
    pub previous_a: u16,
    /// B after its shifter (quirk 6).
    pub shifted_b: u16,
    /// Words in a row.
    pub width: u16,
    /// Words left in the current row.
    pub words: u16,
    /// Rows left, the current one included; 0 when idle.
    pub rows: u16,
    /// Fill carry between the words of a row.
    pub carry: bool,
    /// Every result so far was zero (quirk 5).
    pub zero: bool,
    /// Line mode has drawn a pixel in this row of the picture (quirk 8).
    pub dot: bool,
    /// The result not yet written.
    pub pending: Pending,
    /// Next clock of startup, the repeating group or the drain.
    pub slot_phase: u8,
    /// Channel mask and mode used to sequence the current blit.
    pub slot_control: u8,
    /// Height latched by `BLTSIZV` or `BLTSIZE`.
    pub vertical_size: u16,
}

pod_struct!(Blitter {
    1 => control0: u16,
    2 => control1: u16,
    3 => first_mask: u16,
    4 => last_mask: u16,
    5 => pointer: [u32; 4],
    6 => modulo: [u16; 4],
    7 => data_a: u16,
    8 => data_b: u16,
    9 => data_c: u16,
    10 => previous_a: u16,
    11 => shifted_b: u16,
    12 => width: u16 => 0..0x0801,
    13 => words: u16 => 0..0x0801,
    14 => rows: u16 => 0..0x8001,
    15 => carry: bool,
    16 => zero: bool,
    17 => dot: bool,
    18 => pending: Pending,
    19 => slot_phase: u8 => 0..9,
    20 => slot_control: u8 => 0..64,
    21 => vertical_size: u16 => 0..0x8000,
});

impl Blitter {
    /// The state after reset.
    pub const RESET: Self = Self {
        control0: 0,
        control1: 0,
        first_mask: 0,
        last_mask: 0,
        pointer: [0; 4],
        modulo: [0; 4],
        data_a: 0,
        data_b: 0,
        data_c: 0,
        previous_a: 0,
        shifted_b: 0,
        width: 0,
        words: 0,
        rows: 0,
        carry: false,
        zero: false,
        dot: false,
        pending: Pending::RESET,
        slot_phase: 0,
        slot_control: 0,
        vertical_size: 0,
    };
}

impl Default for Blitter {
    fn default() -> Self {
        Self::RESET
    }
}

/// Index of source A in the pointer and modulo arrays.
pub const A: usize = 0;
/// Index of source B.
pub const B: usize = 1;
/// Index of source C.
pub const C: usize = 2;
/// Index of the destination.
pub const D: usize = 3;

/// `DMACONR`: operation busy.
pub const BBUSY: u16 = 0x4000;
/// `DMACONR`: every computed result has been zero.
pub const BZERO: u16 = 0x2000;

/// A size field in which zero stands for the largest value.
const fn size_field(value: u16, bits: u32) -> u16 {
    let limit = 1 << bits;
    let field = value & (limit - 1);
    if field == 0 { limit } else { field }
}

/// The word that leaves a barrel shifter.
fn barrel(word: u16, previous: u16, count: u32, descending: bool) -> u16 {
    let (high, low) = if descending {
        (word, previous)
    } else {
        (previous, word)
    };
    let pair = (u32::from(high) << 16) | u32::from(low);
    let [_, _, upper, lower] = if descending {
        ((pair << count) >> 16).to_be_bytes()
    } else {
        (pair >> count).to_be_bytes()
    };
    u16::from_be_bytes([upper, lower])
}

impl Blitter {
    /// Alice's `BBUSY` status. A stalled last D write can still be active
    /// after this flag clears.
    #[must_use]
    pub const fn busy(&self) -> bool {
        self.rows != 0 || timing::finishing(self.slot_phase)
    }

    /// True while the sequencer has work, including a stalled final write.
    #[must_use]
    pub const fn active(&self) -> bool {
        self.busy() || self.pending.valid
    }

    /// Combines the DMA control bits with the two Blitter status flags.
    #[must_use]
    pub const fn dmaconr(&self, dmacon: u16) -> u16 {
        let busy = if self.busy() { BBUSY } else { 0 };
        let zero = if self.zero { BZERO } else { 0 };
        (dmacon & 0x07FF) | busy | zero
    }

    /// Handles the three size registers on Alice. Returns true if the
    /// address selected one of them.
    pub fn write_size_register(&mut self, reg: Reg, value: u16) -> bool {
        match reg {
            Reg::BLTSIZE => self.write_size(value),
            Reg::BLTSIZV => self.vertical_size = value & 0x7FFF,
            Reg::BLTSIZH => self.start_large(value),
            _ => return false,
        }
        true
    }

    /// A write to `BLTBDAT` (quirk 6).
    pub fn write_data_b(&mut self, value: u16) {
        self.shifted_b = barrel(
            value,
            self.data_b,
            shift(self.control1),
            self.control1 & DESC != 0,
        );
        self.data_b = value;
    }

    /// A write to `BLTSIZE`, which starts the blit: height in bits 15 to
    /// 6, width in words in bits 5 to 0.
    pub fn write_size(&mut self, value: u16) {
        self.vertical_size = size_field(value >> 6, 10);
        self.start(size_field(value, 6), self.vertical_size);
    }

    /// A write to `BLTSIZH` with the last value of `BLTSIZV`, which starts
    /// the blit (enhanced chipset): 11 bits of width, 15 of height.
    pub fn write_large_size(&mut self, vertical: u16, horizontal: u16) {
        self.vertical_size = vertical & 0x7FFF;
        self.start_large(horizontal);
    }

    fn start_large(&mut self, horizontal: u16) {
        self.start(
            size_field(horizontal, 11),
            size_field(self.vertical_size, 15),
        );
    }

    fn start(&mut self, width: u16, rows: u16) {
        self.width = width;
        self.words = width;
        self.rows = rows;
        self.dot = false;
        self.previous_a = 0;
        if self.control0 & USEB != 0 {
            self.data_b = 0;
        }
        self.carry = self.control1 & FCI != 0;
        self.pending.valid = false;
        self.start_slots();
    }

    /// Does the work of one word or, in line mode, of one pixel. Returns
    /// whether the sequencer still has work.
    pub fn step(&mut self, ram: &mut impl ChipRam) -> bool {
        let position = (self.rows, self.words);
        while self.active() && (self.rows, self.words) == position {
            self.clock(true, ram);
        }
        self.active()
    }

    fn flush(&mut self, ram: &mut impl ChipRam) {
        if self.pending.valid {
            ram.write(self.pending.address, self.pending.data);
            self.pending.valid = false;
        }
    }

    /// Moves a pointer to the next word, or to the next row after the last
    /// one (quirk 4).
    fn advance(&mut self, channel: usize) {
        let mut offset = 2_i32;
        if self.words == 1 {
            offset += self.signed_modulo(channel);
        }
        if self.control1 & DESC != 0 {
            offset = -offset;
        }
        self.pointer[channel] = self.pointer[channel].wrapping_add_signed(offset) & ADDRESS_MASK;
    }

    /// The modulo as a signed byte count; bit 0 is not decoded.
    fn signed_modulo(&self, channel: usize) -> i32 {
        i32::from(i16::from_ne_bytes(
            (self.modulo[channel] & !1).to_ne_bytes(),
        ))
    }

    fn fetch(&mut self, channel: usize, ram: &mut impl ChipRam) -> u16 {
        let word = ram.read(self.pointer[channel] & ADDRESS_MASK);
        self.advance(channel);
        word
    }

    fn finish_area_word(&mut self, destination: bool) {
        let descending = self.control1 & DESC != 0;

        let mut a = self.data_a;
        if self.words == self.width {
            a &= self.first_mask;
        }
        if self.words == 1 {
            a &= self.last_mask;
        }
        let shifted_a = barrel(a, self.previous_a, shift(self.control0), descending);
        self.previous_a = a;

        let mut result = logic(
            function(self.control0),
            shifted_a,
            self.shifted_b,
            self.data_c,
        );
        if self.control1 & (EFE | IFE) != 0 {
            (result, self.carry) = fill(result, self.carry, self.control1 & EFE != 0);
        }
        self.zero &= result == 0;
        if destination {
            self.pending = Pending {
                address: self.pointer[D] & ADDRESS_MASK,
                data: result,
                valid: self.control1 & DOFF == 0,
            };
            self.advance(D);
        }

        self.words -= 1;
        if self.words == 0 {
            self.words = self.width;
            self.rows -= 1;
            self.carry = self.control1 & FCI != 0;
        }
    }

    fn finish_line_pixel(&mut self, write: bool, ram: &mut impl ChipRam) {
        let position = shift(self.control0);
        let texture = shift(self.control1);
        let hidden = self.control1 & SING != 0 && self.dot;
        let a = if hidden {
            0
        } else {
            (self.data_a & self.first_mask) >> position
        };
        let b = if (self.data_b >> texture) & 1 == 0 {
            0
        } else {
            0xFFFF
        };
        let result = logic(function(self.control0), a, b, self.data_c);
        self.zero &= result == 0;
        self.dot = true;
        if write {
            ram.write(self.pointer[D] & ADDRESS_MASK, result);
        }

        self.set_texture_position(texture.wrapping_sub(1));
        self.advance_line();
        // The destination follows the source from the second pixel on.
        self.pointer[D] = self.pointer[C];
        self.rows -= 1;
    }

    fn set_texture_position(&mut self, position: u32) {
        let [.., low] = position.to_be_bytes();
        self.control1 = (self.control1 & 0x0FFF) | (u16::from(low & 15) << 12);
    }

    /// Moves to the next pixel of a line (quirk 7).
    fn advance_line(&mut self) {
        let horizontal_major = self.control1 & SUD != 0;
        let major_back = self.control1 & AUL != 0;
        let minor_back = self.control1 & SUL != 0;
        let both = self.control1 & SIGN == 0;

        let [_, _, high, low] = self.pointer[A].to_be_bytes();
        let step = self.modulo[if both { A } else { B }];
        let error = u16::from_be_bytes([high, low]).wrapping_add(step);
        self.pointer[A] = (self.pointer[A] & 0xFFFF_0000) | u32::from(error);
        self.control1 = if error & 0x8000 == 0 {
            self.control1 & !SIGN
        } else {
            self.control1 | SIGN
        };

        if horizontal_major {
            self.move_horizontally(major_back);
            if both {
                self.move_vertically(minor_back);
            }
        } else {
            self.move_vertically(major_back);
            if both {
                self.move_horizontally(minor_back);
            }
        }
    }

    fn move_horizontally(&mut self, left: bool) {
        let position = self.control0 >> 12;
        let (next, wraps, offset) = if left {
            (position.wrapping_sub(1) & 15, position == 0, -2)
        } else {
            ((position + 1) & 15, position == 15, 2)
        };
        self.control0 = (self.control0 & 0x0FFF) | (next << 12);
        if wraps {
            self.pointer[C] = self.pointer[C].wrapping_add_signed(offset) & ADDRESS_MASK;
        }
    }

    fn move_vertically(&mut self, up: bool) {
        let row = self.signed_modulo(C);
        let offset = if up { -row } else { row };
        self.pointer[C] = self.pointer[C].wrapping_add_signed(offset) & ADDRESS_MASK;
        self.dot = false;
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod timing_tests;

#[cfg(test)]
mod status_tests;
