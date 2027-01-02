// SPDX-License-Identifier: MPL-2.0
//! # Whole turns of a waiting loop
//!
//! A loop that only looks at something comes back to the same state, moved
//! in time. While nothing that it reads changes and no input pin moves, each
//! further turn does the same again, because no step of the CPU depends on
//! the number of its clock, of its bus cycle or of its refresh row. A board
//! that knows when the next change comes can let whole turns pass at once.
//!
//! Three counters move with each turn: the clock, and with it every edge the
//! CPU still holds, the number of bus cycles, and the low seven bits of R.
//! Only `LD A,R` shows R to the program. The board must not prove a loop
//! that fetches `ED`, the prefix of that instruction.
use crate::{Z80, Z80State};
use top_bus::SampleState;

/// What one turn of a loop adds to the three counters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Turn {
    /// Clock edges on the grid of the board, never zero.
    clocks: u64,
    cycles: u32,
    refreshes: u8,
}

impl Turn {
    /// Clock edges that one turn takes, never zero.
    #[must_use]
    pub const fn clocks(&self) -> u64 {
        self.clocks
    }

    /// The counts of `count` turns. Only the clock needs all of its bits.
    const fn times(self, count: u64) -> Self {
        let low = count.to_le_bytes();
        Self {
            clocks: self.clocks * count,
            cycles: self
                .cycles
                .wrapping_mul(u32::from_le_bytes([low[0], low[1], low[2], low[3]])),
            refreshes: self.refreshes.wrapping_mul(low[0]) & 0x7f,
        }
    }
}

const fn refreshed(row: u8, turns: Turn) -> u8 {
    (row & 0x80) | (row.wrapping_add(turns.refreshes) & 0x7f)
}

/// Move a state in time. An edge that it does not hold stays as it is.
fn shift(s: &mut Z80State, turns: Turn) {
    let clocks = turns.clocks;
    s.now += clocks;
    s.req.request.edge += clocks;
    for edge in [&mut s.next_edge, &mut s.grant_at] {
        if *edge != 0 {
            *edge += clocks;
        }
    }
    for edge in [&mut s.effect_at, &mut s.m1_t2].into_iter().flatten() {
        *edge += clocks;
    }
    if s.sample.state != SampleState::None {
        s.sample.edge += clocks;
    }
    if let Some(result) = &mut s.result {
        result.effect += clocks;
    }
    s.seq = s.seq.wrapping_add(turns.cycles);
    s.req.seq = s.req.seq.wrapping_add(turns.cycles);
    s.regs.r = refreshed(s.regs.r, turns);
    if let Some(row) = &mut s.req.refresh {
        let [low, high] = row.to_le_bytes();
        *row = u16::from_le_bytes([refreshed(low, turns), high]);
    }
}

impl Z80 {
    /// The turn that led from `before` to the present state, if the two are
    /// the same but for the three counters.
    ///
    /// The board must know that nothing else changed between them: no byte
    /// that the CPU read, no pin, and no device by an access of the CPU.
    #[must_use]
    pub fn turn_since(&self, before: &Z80State) -> Option<Turn> {
        let now = &self.st;
        if now.regs.pc != before.regs.pc {
            return None;
        }
        let turn = Turn {
            clocks: now.now.checked_sub(before.now).filter(|&n| n != 0)?,
            cycles: now.seq.wrapping_sub(before.seq),
            refreshes: now.regs.r.wrapping_sub(before.regs.r) & 0x7f,
        };
        let mut moved = *before;
        shift(&mut moved, turn);
        (moved == *now).then_some(turn)
    }

    /// Let `count` whole turns pass, from any point of the loop. The board
    /// must hold no open receipt of this CPU, and the bytes and pins that the
    /// CPU reads must keep their values until the end of these turns.
    pub fn pass(&mut self, turn: Turn, count: u64) {
        shift(&mut self.st, turn.times(count));
    }
}
