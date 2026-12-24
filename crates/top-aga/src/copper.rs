// SPDX-License-Identifier: MPL-2.0
//! The Copper instruction model.
//!
//! The Copper is Alice's display-synchronised coprocessor. It reads pairs
//! of 16-bit words (`IR1`, `IR2`) from Chip RAM, starting at `COP1LC` at
//! the top of every field, and executes one of three instructions.
//! (Official \[1] chapter 2.)
//!
//! ```text
//!        IR1                               IR2
//! MOVE   0000000 r8..r1 0                  d15..d0
//! WAIT   v7..v0 h8..h2 1                   b ve6..ve0 he8..he2 0
//! SKIP   v7..v0 h8..h2 1                   b ve6..ve0 he8..he2 1
//! ```
//!
//! - `MOVE` writes `IR2` to the register at offset `IR1 & $1FE`. Bits 15
//!   to 9 of `IR1` are not decoded.
//! - `WAIT` holds the Copper until the beam position is greater than or
//!   equal to the position in `IR1`, comparing only the bits enabled in
//!   `IR2`.
//! - `SKIP` makes the same comparison once and skips the next instruction
//!   when it is true.
//!
//! # Behaviour and quirks
//!
//! 1. The comparison uses eight vertical bits (`V7..V0`) and seven
//!    horizontal bits (`H8..H2`): its horizontal resolution is two colour
//!    clocks, four low-resolution pixels. (Official \[1].)
//! 2. Bit 15 of `IR2` is the blitter-finished-disable bit, not a mask bit
//!    for `V7`: `V7` is always compared. With the bit clear, the
//!    instruction additionally waits for (or tests) the Blitter being
//!    idle. (Official \[1].)
//! 3. The vertical counter has more than eight bits, and the Copper does
//!    not see the upper ones: a `WAIT` for line 0 of the second 256 lines
//!    needs a first `WAIT` for the end of line 255. The customary last
//!    instruction `$FFFF, $FFFE` waits for a position no line reaches.
//!    (Official \[1].)
//! 4. A `MOVE` to a protected register stops the Copper until the next
//!    field (consensus \[8]). Which registers are protected depends on the
//!    danger bit of `COPCON` and on the chipset revision; see
//!    [`move_allowed`]. The bit is clear after reset. (Official \[1]\[2].)
//!    \[1] contradicts itself: its page on `MOVE` gives the limits as `$20`
//!    and `$10`, and its page on `COPCON` as `$80` and `$40`. The second is
//!    used; \[2] agrees with it.
//! 5. The Copper restarts at `COP1LC` at the start of every vertical blank,
//!    whatever it is doing, and at either location when software writes its
//!    strobe. (Official \[1].)
//! 6. The position the comparator sees is not the value a processor reads
//!    from `VHPOSR` in the same colour clock; the offset, the slot cost of
//!    waking up and the slots at the end of a line in which the Copper
//!    cannot fetch belong to the engine and are recorded as `U-4909`.
//!
//! # Known unknowns
//!
//! - `U-4909`: comparator offset, wake-up cost and blocked slots.
//!
//! References are numbered in the crate header.

use crate::regs::{Reg, Revision};
use top_state::pod_struct;

/// The beam position and enable mask of a `WAIT` or `SKIP`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Compare {
    /// `IR1` with bit 0 cleared: `V7..V0` in bits 15 to 8, `H8..H2` in
    /// bits 7 to 1.
    pub position: u16,
    /// Enable mask in the same layout. Bit 15 is always set (quirk 2).
    pub mask: u16,
    /// Blitter-finished-disable: when false the instruction also depends
    /// on the Blitter being idle.
    pub ignore_blitter: bool,
}

impl Compare {
    /// The comparator input for a beam position: the low eight bits of
    /// the line number and the colour clock within the line (`H8..H1`,
    /// the low byte of `VHPOSR`).
    #[must_use]
    pub const fn beam(line_low: u8, color_clock: u8) -> u16 {
        u16::from_be_bytes([line_low, color_clock & 0xFE])
    }

    /// The pure comparison of quirk 1: true when the masked beam position
    /// has reached the masked instruction position. The engine supplies
    /// the beam value the comparator sees (quirk 6).
    #[must_use]
    pub const fn reached(self, beam: u16) -> bool {
        (beam & self.mask) >= (self.position & self.mask)
    }

    /// The whole condition: the position has been reached and, unless
    /// disabled, the Blitter is idle.
    #[must_use]
    pub const fn satisfied(self, beam: u16, blitter_busy: bool) -> bool {
        self.reached(beam) && (self.ignore_blitter || !blitter_busy)
    }
}

/// One decoded Copper instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Instruction {
    /// Write `data` to `reg`.
    Move {
        /// Destination register.
        reg: Reg,
        /// The value written.
        data: u16,
    },
    /// Hold until the comparison is satisfied.
    Wait(Compare),
    /// Skip the next instruction when the comparison is satisfied.
    Skip(Compare),
}

impl Instruction {
    /// The customary end-of-list instruction, `$FFFF, $FFFE`.
    pub const END: (u16, u16) = (0xFFFF, 0xFFFE);

    /// Decodes the two instruction words.
    #[must_use]
    pub const fn decode(ir1: u16, ir2: u16) -> Self {
        if ir1 & 1 == 0 {
            return Self::Move {
                reg: Reg::new(ir1),
                data: ir2,
            };
        }
        let compare = Compare {
            position: ir1 & 0xFFFE,
            mask: (ir2 & 0x7FFE) | 0x8000,
            ignore_blitter: ir2 & 0x8000 != 0,
        };
        if ir2 & 1 == 0 {
            Self::Wait(compare)
        } else {
            Self::Skip(compare)
        }
    }

    /// The canonical encoding. Undecoded bits of a `MOVE` are zero.
    #[must_use]
    pub const fn encode(self) -> (u16, u16) {
        match self {
            Self::Move { reg, data } => (reg.offset(), data),
            Self::Wait(compare) => (compare.position | 1, Self::second_word(compare)),
            Self::Skip(compare) => (compare.position | 1, Self::second_word(compare) | 1),
        }
    }

    const fn second_word(compare: Compare) -> u16 {
        let disable = if compare.ignore_blitter { 0x8000 } else { 0 };
        (compare.mask & 0x7FFE) | disable
    }
}

/// Whether the Copper may `MOVE` to `reg` (quirk 4).
///
/// On the original chipset offsets below `$040` are never writable and
/// `$040..=$07E` need the danger bit. From the enhanced chipset on, the
/// danger bit opens every register. Offsets from `$080` up are always
/// writable. (Official \[1] for the first rule and \[2] for both.)
#[must_use]
pub fn move_allowed(reg: Reg, danger: bool, revision: Revision) -> bool {
    match reg.offset() {
        0x080.. => true,
        0x040..=0x07E => danger,
        _ => danger && revision >= Revision::Ecs,
    }
}

/// What the Copper does in its next slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    /// Fetch `IR1`.
    FetchFirst,
    /// Fetch `IR2` and execute.
    FetchSecond,
    /// Held by a `WAIT`.
    Waiting,
    /// A `WAIT` was satisfied; the wake-up slot is pending.
    Waking,
    /// Stopped by a protected `MOVE` until the next field.
    Stopped,
}

impl Phase {
    /// Number of phases; the serialized value is below it.
    pub const COUNT: u8 = 5;

    /// The serialized value.
    #[must_use]
    pub const fn to_bits(self) -> u8 {
        match self {
            Self::FetchFirst => 0,
            Self::FetchSecond => 1,
            Self::Waiting => 2,
            Self::Waking => 3,
            Self::Stopped => 4,
        }
    }

    /// The phase for a serialized value, or `None` when out of range.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Option<Self> {
        match bits {
            0 => Some(Self::FetchFirst),
            1 => Some(Self::FetchSecond),
            2 => Some(Self::Waiting),
            3 => Some(Self::Waking),
            4 => Some(Self::Stopped),
            _ => None,
        }
    }
}

/// Copper registers and sequencer state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CopperState {
    /// `COP1LC` and `COP2LC`.
    pub location: [u32; 2],
    /// Address of the next word to fetch.
    pub pc: u32,
    /// `IR1` and `IR2` as last fetched.
    pub ir: [u16; 2],
    /// [`Phase::to_bits`] of the sequencer.
    pub phase: u8,
    /// The danger bit of `COPCON`.
    pub danger: bool,
    /// Set by a satisfied `SKIP`: the next instruction is fetched and
    /// discarded.
    pub skip_next: bool,
}

pod_struct!(CopperState {
    1 => location: [u32; 2],
    2 => pc: u32,
    3 => ir: [u16; 2],
    4 => phase: u8 => 0..5,
    5 => danger: bool,
    6 => skip_next: bool,
});

impl CopperState {
    /// State after reset: both locations zero, sequencer at the first
    /// fetch. The Copper does not run until its DMA is enabled.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            location: [0; 2],
            pc: 0,
            ir: [0; 2],
            phase: 0,
            danger: false,
            skip_next: false,
        }
    }

    /// The instruction held in the instruction registers.
    #[must_use]
    pub const fn instruction(&self) -> Instruction {
        Instruction::decode(self.ir[0], self.ir[1])
    }

    /// Restart at location `index` (0 for `COPJMP1`, 1 for `COPJMP2`), as
    /// a strobe or the start of a field does.
    pub fn jump(&mut self, index: usize) {
        self.pc = self.location[index & 1];
        self.phase = Phase::FetchFirst.to_bits();
        self.skip_next = false;
    }
}
