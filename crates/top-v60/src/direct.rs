// SPDX-License-Identifier: MPL-2.0
//! Whole transfers while the board promises that nothing interrupts them,
//! and the length of a loop in which the program only waits.
//!
//! ## Fast path (docs/process/FAST-PATHS.md)
//! - **Replaces:** [`V60::step`] for each strobe of a transfer, and the
//!   decoding of its address by the board.
//! - **Class:** Proved. The state of the CPU and the memory are the same
//!   after the same number of strobes.
//! - **Off switch:** `V60::step`.
//! - **Check:** `tests/direct.rs`, random programs on both paths.
//!
//! ## Guard
//! 1. The decoder is the one of the model. Only the grouping of strobes into
//!    a transfer changes, and the same rule of crate note 1 counts them.
//! 2. The board answers only for memory that nothing but this CPU can read
//!    or change during the run. It refuses every other address, and that
//!    transfer then takes its strobes one by one.
//! 3. A transfer that does not fit in the run, or that has begun before it,
//!    also takes its strobes one by one. So do I/O and acknowledges.
//! 4. [`V60::period`] follows a copy of the CPU from one instruction to the
//!    same one. It gives a turn only if every register, flag and input came
//!    back and the copy wrote only what the memory held already. The same
//!    memory then gives the same turn again, so whole turns change nothing
//!    but the time.
//! 5. One register may count the turns of guard 4 down. Only one
//!    decrement-and-branch may name it, and the turn may have only
//!    instructions whose descriptors name every register that they use
//!    (`plain`). Nothing but that branch then depends on the count, and it
//!    decides the same way until the count reaches zero, where the turns end.

use crate::{Kind, Phase, State, V60, state::Flight};

/// The memory of a board that a run may use without strobes. A read has no
/// effect, so a run may repeat it or leave it out.
pub trait Direct {
    /// Bytes of an external address, the lowest address in the low byte.
    /// The count is 1, 2, 4 or 8. `None` refuses the whole transfer.
    fn read(&mut self, address: u32, bytes: u8) -> Option<u64>;

    /// Write the low `bytes` bytes of `data`, or refuse the whole transfer
    /// with `false`.
    fn write(&mut self, address: u32, bytes: u8, data: u64) -> bool;
}

/// How often the program came back to one instruction. This only tells when
/// to ask for a period. The result of the CPU does not depend on it.
pub(super) struct Turns {
    /// The board wants to know. Off until [`V60::find_turns`].
    on: bool,
    pc: u32,
    count: u8,
    need: u8,
}

impl Default for Turns {
    fn default() -> Self {
        Self {
            on: false,
            pc: 0,
            count: 0,
            need: Self::FIRST,
        }
    }
}

/// A turn of a loop in which the program only waits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Turn {
    /// Strobes of one turn.
    pub strobes: u64,
    /// How many such turns follow if nothing changes from outside.
    pub most: u64,
    /// Register that counts them down.
    counter: Option<u8>,
}

impl Turns {
    /// Short loops that do work end before this many turns.
    const FIRST: u8 = 8;
    /// Each refusal doubles the turns before the next question up to this
    /// count, whichever loop comes next. A program that only works then
    /// spends at most one turn in so many on questions.
    const LAST: u8 = 64;

    /// Note an instruction that led from one address to another. Returns
    /// whether the program has now come back often enough.
    pub(super) fn retired(&mut self, from: u32, to: u32) -> bool {
        if !self.on || to > from {
            return false;
        }
        if to != self.pc {
            self.pc = to;
            self.count = 0;
        }
        self.count = self.count.saturating_add(1);
        self.count >= self.need
    }

    pub(super) fn asked(&mut self, waits: bool) {
        if waits {
            self.need = Self::FIRST;
            self.count = self.need - 1;
        } else {
            self.count = 0;
            self.need = self.need.saturating_mul(2).min(Self::LAST);
        }
    }
}

impl V60 {
    /// Run up to `strobes` strobes and return how many passed. The levels of
    /// the input pins hold for the whole run. If the count is short, either
    /// [`V60::looping`] is true or the next strobe needs [`V60::step`] with
    /// the same levels. A step is right in both cases.
    pub fn run(&mut self, memory: &mut impl Direct, strobes: u64) -> u64 {
        let Self { state, turns, .. } = self;
        let pins = state.pins(Kind::Read);
        let mut left = strobes;
        while left > 0 {
            state.begin();
            let phase = state.flight.phase;
            if matches!(phase, Phase::Idle | Phase::Stopped) {
                // Halted or stopped. Only an input or a reset ends that.
                return strobes;
            }
            let Some(cost) = state.transfer(memory, phase, pins, left) else {
                break;
            };
            left -= cost;
            let from = state.regs.pc;
            state.advance(phase);
            if state.flight.phase == Phase::Idle {
                state.flight = Flight::IDLE;
                if turns.retired(from, state.regs.pc) {
                    break;
                }
            }
        }
        strobes - left
    }

    /// Look for waiting loops in [`V60::run`], or stop that. It is off at
    /// first. This is a choice of the board and no part of the state.
    pub fn find_turns(&mut self, on: bool) {
        self.turns = Turns {
            on,
            ..Turns::default()
        };
    }

    #[must_use]
    pub const fn finds_turns(&self) -> bool {
        self.turns.on
    }

    /// Whether [`V60::period`] is worth a call: the CPU is halted or stopped,
    /// or the program has just come back to the same instruction again.
    /// Always false while [`V60::find_turns`] is off.
    #[must_use]
    pub fn looping(&self) -> bool {
        if !self.turns.on {
            return false;
        }
        let state = &self.state;
        match state.flight.phase {
            Phase::Idle => {
                state.halted
                    || (self.turns.count >= self.turns.need && state.regs.pc == self.turns.pc)
            }
            phase => phase == Phase::Stopped,
        }
    }

    /// The turn that brings the CPU back to its present state, if there is
    /// one of at most `strobes` strobes with the present input levels. A
    /// count of the turns may differ. See guards 4 and 5. The CPU does not
    /// move.
    pub fn period(&mut self, memory: &mut impl Direct, strobes: u64) -> Option<Turn> {
        let turn = self.state.period(memory, strobes);
        self.turns.asked(turn.is_some());
        turn
    }

    /// Let `count` turns pass, at most [`Turn::most`]. Only the register
    /// that counts them changes.
    pub fn pass(&mut self, turn: Turn, count: u64) {
        debug_assert!(count <= turn.most);
        if let Some(id) = turn.counter {
            let register = &mut self.state.regs.r[usize::from(id)];
            *register = register.wrapping_sub(u32::try_from(count).unwrap_or_default());
        }
    }
}

/// Opcodes that use no register outside their descriptors: branches, bit
/// operations, compare, decrement-and-branch, no operation and test.
const fn plain(op: u8) -> bool {
    matches!(
        op,
        0x60..=0x7f | 0x87 | 0x97 | 0xa7 | 0xb7 | 0xb8..=0xbd | 0xc6 | 0xc7 | 0xcd | 0xf0..=0xf5
    )
}

impl State {
    fn period(&self, memory: &mut impl Direct, most: u64) -> Option<Turn> {
        let mut state = *self;
        let pins = state.pins(Kind::Read);
        let mut strobes = 0;
        let (mut named, mut simple, mut counter) = (0_u32, true, None);
        loop {
            state.begin();
            let phase = state.flight.phase;
            if matches!(phase, Phase::Idle | Phase::Stopped) {
                break;
            }
            if phase.kind() == Some(Kind::Write) && !state.repeats(memory)? {
                return None;
            }
            strobes += state.transfer(memory, phase, pins, most - strobes)?;
            let [byte, ..] = state.flight.bus.data.to_le_bytes();
            let id = byte & 31;
            match phase {
                Phase::Opcode => simple &= plain(byte),
                Phase::Format | Phase::Mode | Phase::Indexed => named |= 1 << id,
                // The test of a register for zero does not count it.
                Phase::LoopReg if state.flight.op & 1 != 0 && byte >> 5 == 5 => named |= 1 << id,
                Phase::LoopReg if counter.is_some() => return None,
                Phase::LoopReg => counter = Some(id),
                _ => {}
            }
            state.advance(phase);
            if state.flight.phase == Phase::Idle {
                state.flight = Flight::IDLE;
                if state.regs.pc == self.regs.pc {
                    break;
                }
            }
        }
        let mut turns = u64::MAX;
        if let Some(id) = counter {
            if !simple || named >> id & 1 != 0 {
                return None;
            }
            let id = usize::from(id);
            state.regs.r[id] = state.regs.r[id].wrapping_add(1);
            turns = u64::from(self.regs.r[id].wrapping_sub(1));
        }
        // A halted or stopped CPU repeats at every strobe.
        (state == *self).then_some(Turn {
            strobes: strobes.max(1),
            most: turns,
            counter,
        })
    }

    /// Whether the memory already holds what the open write brings.
    fn repeats(&self, memory: &mut impl Direct) -> Option<bool> {
        let bus = &self.flight.bus;
        let (_, mask) = self.pins(Kind::Write);
        let held = memory.read(bus.address & mask, bus.bytes)?;
        Some((held ^ bus.data) << (64 - 8 * u32::from(bus.bytes)) == 0)
    }

    /// Complete the open transfer within `left` strobes and count them. The
    /// pins are those of memory. Every other kind is refused.
    fn transfer(
        &mut self,
        memory: &mut impl Direct,
        phase: Phase,
        (width, mask): (u32, u32),
        left: u64,
    ) -> Option<u64> {
        let kind = phase.kind()?;
        let bus = &mut self.flight.bus;
        let address = bus.address & mask;
        // The width is a power of two.
        let last = (address & (width - 1)) + u32::from(bus.bytes) + width - 1;
        let cost = u64::from(last >> width.trailing_zeros());
        if bus.done != 0 || cost > left {
            return None;
        }
        match kind {
            Kind::Fetch | Kind::Read => bus.data = memory.read(address, bus.bytes)?,
            Kind::Write if memory.write(address, bus.bytes, bus.data) => {}
            _ => return None,
        }
        Some(cost)
    }
}
