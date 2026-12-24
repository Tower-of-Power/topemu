// SPDX-License-Identifier: MPL-2.0
//! The Copper: its instructions and its sequencer.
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
//! 6. The Copper advances only in slots that [`crate::slot::copper_turn`]
//!    opens to it, also when it does not need the bus. Below, a slot is one
//!    of those.
//!
//!    ```text
//!    MOVE            IR1  IR2                      2 slots
//!    WAIT, reached   IR1  IR2  settle  compare     4 slots, 2 on the bus
//!    SKIP            IR1  IR2  settle  -           4 slots, 2 on the bus
//!    MOVE to COPJMP  IR1  IR2  IR1 of the next instruction, dropped
//!                    dummy access that loads the address
//!    ```
//!
//!    The `IR1` of the next instruction is read in the slot after the last
//!    one shown. A `WAIT` repeats the comparison in every slot until it is
//!    true. (Consensus \[9] `custom.cpp:9382-9475` and \[10]
//!    `CopperEvents.cpp:25-300`, for all four rows. \[1] agrees on `MOVE`
//!    but counts only two slots for `SKIP` and three for `WAIT`, the third
//!    to wake up. \[10] leaves the bus free in the slot of the dummy
//!    access.)
//! 7. The comparator sees the beam counter itself, which is three clocks
//!    ahead of the slot being decided (quirk 5 of [`crate::beam`]). In the
//!    first two counts of a line it still sees the old line number.
//!    (Consensus \[9] `custom.cpp:4435-4463` and \[10]
//!    `Copper.cpp:244-252`.)
//! 8. `SKIP` compares in the slot in which the next `IR1` is read. Only the
//!    write of a skipped `MOVE` is dropped: both words are read, a skipped
//!    `WAIT` or `SKIP` still takes effect, and a skipped `MOVE` to a
//!    protected register still stops the Copper. (Consensus \[9]\[10];
//!    \[1] says that the next instruction is skipped, without a limit.)
//! 9. The strobes take effect three colour clocks after the slot of the
//!    write, and the restart at the start of a field one clock sooner, so
//!    that its dummy access can take slot 0 of line 0. The address is read
//!    from the location register in the dummy access, not at the strobe.
//!    With Copper DMA off the restart stays pending. (Consensus \[9]
//!    `custom.cpp:3110-3127, 9508-9540, 11445` and \[10]
//!    `CopperEvents.cpp:260-295` for the slots; single source \[9] for the
//!    three clocks and for the time the address is read.)
//!
//! Not modelled: a write to a location register in the clock before its
//! dummy access, two strobes less than three clocks apart (the later one
//! counts here), and Copper DMA switched off between the decision and the
//! access. \[9] has rules for them; `U-4909`.
//!
//! # Use
//!
//! In each colour clock: [`CopperState::tick`], then the slot allocator with
//! [`CopperState::wants_bus`] as the request, then [`CopperState::advance`]
//! with the turn the allocator gives, and [`CopperState::load`] with the
//! word read when `advance` returned an address.
//!
//! # Known unknowns
//!
//! - `U-4909`: no hardware measurement backs quirks 6 to 9.
//!
//! References are numbered in the crate header.

#[cfg(test)]
mod tests;

use crate::blit::ADDRESS_MASK;
use crate::regs::{Reg, Revision};
use crate::slot::CopperTurn;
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

/// `COPCON`: the danger bit.
pub const CDANG: u16 = 0x0002;

/// Colour clocks from the slot of a strobe to the first slot it can take
/// (quirk 9).
const STROBE_DELAY: u8 = 3;
/// The same for the start of a field.
const FIELD_DELAY: u8 = 2;

/// What the Copper does in its next slot (quirk 6).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    /// Read `IR1`.
    FetchFirst,
    /// Read `IR2` and execute.
    FetchSecond,
    /// The slot after a `WAIT` or `SKIP`, without the bus.
    Settling,
    /// Compare for a `WAIT`; the second slot without the bus of a `SKIP`.
    Waiting,
    /// Stopped by a protected `MOVE` until the next restart.
    Stopped,
    /// The dummy access that loads the address from a location register.
    Jump,
}

impl Phase {
    /// Number of phases; the serialized value is below it.
    pub const COUNT: u8 = 6;

    /// The serialized value.
    #[must_use]
    pub const fn to_bits(self) -> u8 {
        match self {
            Self::FetchFirst => 0,
            Self::FetchSecond => 1,
            Self::Settling => 2,
            Self::Waiting => 3,
            Self::Stopped => 4,
            Self::Jump => 5,
        }
    }

    /// The phase for a serialized value, or `None` when out of range.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Option<Self> {
        match bits {
            0 => Some(Self::FetchFirst),
            1 => Some(Self::FetchSecond),
            2 => Some(Self::Settling),
            3 => Some(Self::Waiting),
            4 => Some(Self::Stopped),
            5 => Some(Self::Jump),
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
    /// Set by a satisfied `SKIP`: the write of the next instruction is
    /// dropped.
    pub skip_next: bool,
    /// The location register the last restart names, 0 or 1.
    pub list: u8,
    /// Colour clocks until a pending restart takes effect, 0 for none.
    pub restart_in: u8,
}

pod_struct!(CopperState {
    1 => location: [u32; 2],
    2 => pc: u32,
    3 => ir: [u16; 2],
    4 => phase: u8 => 0..6,
    5 => danger: bool,
    6 => skip_next: bool,
    7 => list: u8 => 0..2,
    8 => restart_in: u8 => 0..4,
});

impl CopperState {
    /// State after reset: both locations zero and nothing to do until a
    /// strobe or the start of a field.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            location: [0; 2],
            pc: 0,
            ir: [0; 2],
            phase: Phase::Stopped.to_bits(),
            danger: false,
            skip_next: false,
            list: 0,
            restart_in: 0,
        }
    }

    /// The instruction held in the instruction registers.
    #[must_use]
    pub const fn instruction(&self) -> Instruction {
        Instruction::decode(self.ir[0], self.ir[1])
    }

    /// The current phase.
    #[must_use]
    pub const fn phase(&self) -> Phase {
        match Phase::from_bits(self.phase) {
            Some(phase) => phase,
            None => Phase::Stopped,
        }
    }

    const fn go(&mut self, phase: Phase) {
        self.phase = phase.to_bits();
    }

    /// A write to one of the Copper's own registers in the slot that has
    /// just been decided. Returns false for any other register. A strobe
    /// acts on a read as well: the caller passes that as a write.
    pub fn write(&mut self, reg: Reg, value: u16) -> bool {
        match reg {
            Reg::COPCON => self.danger = value & CDANG != 0,
            Reg::COP1LCH => self.set_location(0, true, value),
            Reg::COP1LCL => self.set_location(0, false, value),
            Reg::COP2LCH => self.set_location(1, true, value),
            Reg::COP2LCL => self.set_location(1, false, value),
            Reg::COPJMP1 => self.restart(0, STROBE_DELAY),
            Reg::COPJMP2 => self.restart(1, STROBE_DELAY),
            _ => return false,
        }
        true
    }

    fn set_location(&mut self, index: usize, high: bool, value: u16) {
        let value = u32::from(value);
        let old = self.location[index];
        let new = if high {
            (value << 16) | (old & 0xFFFF)
        } else {
            (old & 0xFFFF_0000) | value
        };
        self.location[index] = new & ADDRESS_MASK;
    }

    const fn restart(&mut self, list: u8, delay: u8) {
        self.list = list;
        self.restart_in = delay;
    }

    /// The line number has returned to 0: restart at `COP1LC` (quirk 5).
    /// Call it before [`Self::tick`] in the colour clock in which
    /// [`crate::counter::Edge::field`] is set.
    pub const fn start_field(&mut self) {
        self.restart(0, FIELD_DELAY);
    }

    /// Begins a colour clock: a restart may take effect now.
    pub const fn tick(&mut self) {
        if self.restart_in > 0 {
            self.restart_in -= 1;
            if self.restart_in == 0 {
                self.go(Phase::Jump);
                self.skip_next = false;
            }
        }
    }

    /// Whether the Copper asks for the bus in the slot being decided.
    #[must_use]
    pub const fn wants_bus(&self) -> bool {
        matches!(
            self.phase(),
            Phase::FetchFirst | Phase::FetchSecond | Phase::Jump
        )
    }

    /// Steps the sequencer in the slot being decided. `beam` is
    /// [`Compare::beam`] of the beam counter (quirk 7). Returns the address
    /// of the word to read, which goes to [`Self::load`] in the same colour
    /// clock.
    pub const fn advance(
        &mut self,
        turn: CopperTurn,
        beam: u16,
        blitter_busy: bool,
    ) -> Option<u32> {
        if !matches!(turn, CopperTurn::Open) {
            return None;
        }
        match (self.phase(), self.instruction()) {
            (Phase::FetchFirst, Instruction::Skip(compare)) => {
                self.skip_next = compare.satisfied(beam, blitter_busy);
            }
            (Phase::Settling, _) => self.go(Phase::Waiting),
            (Phase::Waiting, Instruction::Wait(compare)) => {
                if compare.satisfied(beam, blitter_busy) {
                    self.go(Phase::FetchFirst);
                }
                return None;
            }
            (Phase::Waiting, _) => {
                self.go(Phase::FetchFirst);
                return None;
            }
            _ => {}
        }
        if self.wants_bus() {
            Some(self.pc)
        } else {
            None
        }
    }

    /// Takes the word read at the address [`Self::advance`] returned.
    /// Returns the register write of a `MOVE`, which happens in the same
    /// colour clock. A write to one of the Copper's own registers is
    /// returned like the others and goes to [`Self::write`].
    pub fn load(&mut self, data: u16, revision: Revision) -> Option<(Reg, u16)> {
        let phase = self.phase();
        if phase == Phase::Jump {
            self.pc = self.location[usize::from(self.list & 1)];
            // The new list begins without an instruction before it.
            self.ir = [0; 2];
            self.go(Phase::FetchFirst);
            return None;
        }
        self.pc = self.pc.wrapping_add(2) & ADDRESS_MASK;
        if phase == Phase::FetchFirst {
            self.ir[0] = data;
            self.go(Phase::FetchSecond);
            return None;
        }
        self.ir[1] = data;
        let skipped = core::mem::take(&mut self.skip_next);
        match self.instruction() {
            Instruction::Move { reg, data } if move_allowed(reg, self.danger, revision) => {
                self.go(Phase::FetchFirst);
                (!skipped).then_some((reg, data))
            }
            Instruction::Move { .. } => {
                self.go(Phase::Stopped);
                None
            }
            Instruction::Wait(_) | Instruction::Skip(_) => {
                self.go(Phase::Settling);
                None
            }
        }
    }
}
