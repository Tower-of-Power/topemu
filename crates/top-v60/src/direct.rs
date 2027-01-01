// SPDX-License-Identifier: MPL-2.0
//! Whole transfers while the board promises that nothing interrupts them.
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

use crate::{Kind, Phase, State, V60, state::Flight};

/// The memory of a board that a run may use without strobes.
pub trait Direct {
    /// Bytes of an external address, the lowest address in the low byte.
    /// The count is 1, 2, 4 or 8. `None` refuses the whole transfer.
    fn read(&mut self, address: u32, bytes: u8) -> Option<u64>;

    /// Write the low `bytes` bytes of `data`, or refuse the whole transfer
    /// with `false`.
    fn write(&mut self, address: u32, bytes: u8, data: u64) -> bool;
}

impl V60 {
    /// Run up to `strobes` strobes and return how many passed. The levels of
    /// the input pins hold for the whole run. If the count is short, the
    /// next strobe needs [`V60::step`] with the same levels.
    pub fn run(&mut self, memory: &mut impl Direct, strobes: u64) -> u64 {
        let state = &mut self.state;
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
            state.advance(phase);
            if state.flight.phase == Phase::Idle {
                state.flight = Flight::IDLE;
            }
        }
        strobes - left
    }
}

impl State {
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
