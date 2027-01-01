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
//!    same one. It gives a length only if every register, flag and input
//!    came back and the copy wrote nothing. The same memory then gives the
//!    same turn again, so whole turns change nothing but the time.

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
    pc: u32,
    count: u8,
    need: u8,
}

impl Default for Turns {
    fn default() -> Self {
        Self {
            pc: 0,
            count: 0,
            need: Self::FIRST,
        }
    }
}

impl Turns {
    /// Short loops that do work end before this many turns.
    const FIRST: u8 = 8;
    /// A loop that does work is asked again after this many turns.
    const LAST: u8 = 128;

    /// Note an instruction that led from one address to another. Returns
    /// whether the program has now come back often enough.
    fn retired(&mut self, from: u32, to: u32) -> bool {
        if to > from {
            return false;
        }
        if to != self.pc {
            *self = Self {
                pc: to,
                ..Self::default()
            };
        }
        self.count = self.count.saturating_add(1);
        self.count >= self.need
    }

    fn asked(&mut self, waits: bool) {
        if waits {
            self.count = self.need - 1;
        } else {
            self.count = 0;
            self.need = (self.need * 2).min(Self::LAST);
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
        let mut left = strobes;
        while left > 0 {
            state.begin();
            let phase = state.flight.phase;
            if matches!(phase, Phase::Idle | Phase::Stopped) {
                // Halted or stopped. Only an input or a reset ends that.
                return strobes;
            }
            let Some(cost) = state.transfer(memory, phase, left) else {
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

    /// Whether [`V60::period`] is worth a call: the CPU is halted or stopped,
    /// or the program has just come back to the same instruction again.
    #[must_use]
    pub fn looping(&self) -> bool {
        let state = &self.state;
        match state.flight.phase {
            Phase::Idle => {
                state.halted
                    || (self.turns.count >= self.turns.need && state.regs.pc == self.turns.pc)
            }
            phase => phase == Phase::Stopped,
        }
    }

    /// Strobes after which the CPU is again in its present state, if it gets
    /// there within `most` strobes with the present input levels and without
    /// a write. The CPU does not move.
    pub fn period(&mut self, memory: &mut impl Direct, most: u64) -> Option<u64> {
        let period = self.state.period(memory, most);
        self.turns.asked(period.is_some());
        period
    }
}

impl State {
    fn period(&self, memory: &mut impl Direct, most: u64) -> Option<u64> {
        let mut state = *self;
        let mut passed = 0;
        loop {
            state.begin();
            let phase = state.flight.phase;
            if matches!(phase, Phase::Idle | Phase::Stopped) {
                break;
            }
            if phase.kind() == Some(Kind::Write) {
                return None;
            }
            passed += state.transfer(memory, phase, most - passed)?;
            state.advance(phase);
            if state.flight.phase == Phase::Idle {
                state.flight = Flight::IDLE;
                if state.regs.pc == self.regs.pc {
                    break;
                }
            }
        }
        // A halted or stopped CPU repeats at every strobe.
        (state == *self).then_some(passed.max(1))
    }

    /// Complete the open transfer within `left` strobes and count them.
    fn transfer(&mut self, memory: &mut impl Direct, phase: Phase, left: u64) -> Option<u64> {
        let kind = phase.kind()?;
        let (width, mask) = self.pins(kind);
        let bus = &mut self.flight.bus;
        let address = bus.address & mask;
        let cost = u64::from((address % width + u32::from(bus.bytes)).div_ceil(width));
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
