// SPDX-License-Identifier: MPL-2.0
//! The Z80 runs ahead of the 68000 inside one closed window.
//!
//! # Proved fast path
//!
//! In a window the two CPUs take turns in time order, one or two bus cycles
//! each. Most Z80 cycles are private: they use sound RAM, which the 68000
//! cannot reach while BUSREQ and RESET are idle, and the window closes before
//! either pin moves. A private Z80 cycle therefore commutes with every 68000
//! cycle of the window. The Z80 may take all of them first, up to an edge at
//! or before the window's fence. The 68000 then has one long turn.
//!
//! What keeps the order of the model:
//!
//! - A Z80 cycle that is not private is not taken early. The Z80 stops on its
//!   request, which stays unpublished, and repeats it in its own turn.
//! - HALT stops the Z80 in the same way. The driver sees it in time order.
//! - A 68000 cycle that the window cannot close, or a device effect that moves
//!   the fence or the Z80's input, can come before the edge the Z80 reached.
//!   The Z80 then returns to its state at the start, its writes are undone,
//!   and it repeats the private cycles up to that edge only.
//! - The fence covers every pin and interrupt change known at the start, so
//!   the sampled inputs are the ones of the turn-by-turn order.
//!
//! ares keeps the two closer: the 68000 brings the Z80 up at each of its bus
//! cycles (`ares/md/cpu/cpu.cpp`, `CPU::wait`) and never returns to a state.
//!
//! A return costs more than several kept runs give. Code that leaves the
//! window every few cycles, such as a 68000 that copies from CD memory, would
//! make each run return. After a return the Z80 therefore passes a number of
//! chances, which doubles while returns go on. [`Reach`] only sets how much
//! work is at risk. It changes no result, so it is not part of a state.

use super::super::{Arbiter, BoardState, GrantClass, Mode, Route, SOUND, Time, Transaction};
use super::Cpus;
use crate::exec::Boundary;

const SLOT: usize = SOUND as usize;

/// Four Z80 clocks are the shortest bus cycle that starts an instruction.
const BUS_CYCLE: u64 = 4 * 45;
/// Below this distance a normal turn costs less than a saved state.
pub(super) const WORTH: u64 = 6 * BUS_CYCLE;
/// Ticks of the first attempt and the range of the adaptive reach. The
/// largest one is about two lines of the picture.
const FIRST_REACH: u64 = 32 * BUS_CYCLE;
const LEAST_REACH: u64 = 2 * WORTH;
const MOST_REACH: u64 = 20_480;
/// Kept runs that make up for one return.
const RETURN_COST: u8 = 3;
/// The Z80 passes at most 255 chances between two attempts.
const MOST_DEBT: u8 = 8 * RETURN_COST;

/// When the Z80 goes ahead and how far.
pub(in crate::md) struct Reach {
    ticks: u64,
    /// Returns that kept runs have not made up for, in kept runs.
    debt: u8,
    /// Chances to pass before the next attempt.
    rest: u8,
}

impl Default for Reach {
    fn default() -> Self {
        Self {
            ticks: FIRST_REACH,
            debt: 0,
            rest: 0,
        }
    }
}

impl Reach {
    #[inline]
    pub(super) fn ticks(&self) -> u64 {
        self.ticks
    }
    /// True when the Z80 may use this chance.
    #[inline]
    pub(super) fn take_chance(&mut self) -> bool {
        let rested = self.rest == 0;
        self.rest = self.rest.saturating_sub(1);
        rested
    }
    #[inline]
    fn rest(&mut self) {
        self.rest = ((1_u16 << (self.debt / RETURN_COST)) - 1) as u8;
    }
    #[inline]
    fn kept(&mut self) {
        self.ticks = (self.ticks + self.ticks / 4).min(MOST_REACH);
        self.debt = self.debt.saturating_sub(1);
        self.rest();
    }
    fn returned(&mut self) {
        self.ticks = (self.ticks / 2).max(LEAST_REACH);
        self.debt = (self.debt + RETURN_COST).min(MOST_DEBT);
        self.rest();
    }
}

/// Old values of sound RAM, newest last.
pub(super) struct Undo {
    active: bool,
    used: usize,
    bytes: [(u16, u8); 64],
}

impl Default for Undo {
    fn default() -> Self {
        Self {
            active: false,
            used: 0,
            bytes: [(0, 0); 64],
        }
    }
}

impl Undo {
    fn start(&mut self) {
        self.active = true;
        self.used = 0;
    }
    /// One bus cycle writes at most one byte.
    #[inline]
    pub fn full(&self) -> bool {
        self.used == self.bytes.len()
    }
    #[inline]
    pub fn note(&mut self, index: usize, old: u8) {
        if self.active
            && let Some(entry) = self.bytes.get_mut(self.used)
        {
            let [low, high, ..] = index.to_le_bytes();
            *entry = (u16::from_le_bytes([low, high]), old);
            self.used += 1;
        }
    }
    fn rewind<const N: usize>(&mut self, board: &mut BoardState<N>) {
        for &(index, old) in self.bytes.iter().take(self.used).rev() {
            let restored = board.sound.set(usize::from(index), old);
            debug_assert!(restored);
        }
        self.active = false;
        self.used = 0;
    }
}

/// Everything a private Z80 cycle can change, except sound RAM.
struct Saved {
    cpu: top_z80::Z80State,
    record: Transaction,
    reservation: Arbiter,
    route: Route,
    mode: Mode,
    class: Option<GrantClass>,
    settled: u64,
    effect: u64,
    last_commit: u64,
    irq_at: Option<Time>,
    boundaries: [Option<Boundary>; 2],
    inputs: top_z80::Z80Inputs,
    now: u64,
    reach: u64,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Turn {
    /// In time order with the 68000.
    #[default]
    Ordered,
    /// Private cycles before the 68000 has reached them.
    Ahead,
    /// The repeat of private cycles after a return.
    Replay,
}

#[derive(Default)]
pub(super) struct Ahead {
    saved: Option<Saved>,
    pub turn: Turn,
    /// The Z80 waits for the 68000 on a cycle it may not take early. Its
    /// next turn is an ordered one.
    pub paused: bool,
}

impl Ahead {
    #[inline]
    pub fn live(&self) -> bool {
        self.saved.is_some()
    }
    /// The Z80 has started every cycle before this edge and none after it.
    pub fn reach(&self) -> Option<u64> {
        self.saved.as_ref().map(|saved| saved.reach)
    }
    /// The 68000 has caught up: the order is the one of the model again.
    #[inline]
    pub fn keep(&mut self, undo: &mut Undo, reach: &mut Reach) {
        self.saved = None;
        undo.active = false;
        reach.kept();
    }
}

pub(super) struct Parts<'a, const N: usize> {
    pub board: &'a mut BoardState<N>,
    pub undo: &'a mut Undo,
    pub settled: &'a mut u64,
    pub effect: &'a mut u64,
    pub last_commit: &'a mut u64,
    pub irq_at: &'a mut Option<Time>,
    pub boundaries: &'a mut [Option<Boundary>],
}

impl Ahead {
    pub fn save<const N: usize>(
        &mut self,
        parts: &mut Parts<'_, N>,
        cpus: &Cpus<'_>,
        inputs: top_z80::Z80Inputs,
        now: u64,
        reach: u64,
    ) {
        let state = &parts.board.state;
        self.saved = Some(Saved {
            cpu: *cpus.sound.state(),
            record: state.transactions[SLOT],
            reservation: state.reservations[SLOT],
            route: state.route(SLOT),
            mode: state.mode[SLOT],
            class: parts.board.grant_classes[SLOT],
            settled: *parts.settled,
            effect: *parts.effect,
            last_commit: *parts.last_commit,
            irq_at: *parts.irq_at,
            boundaries: [parts.boundaries[0], parts.boundaries[1]],
            inputs,
            now,
            reach,
        });
        parts.undo.start();
    }

    /// Return the Z80 to the saved state. The caller repeats its cycles from
    /// the returned time with the returned inputs.
    pub fn restore<const N: usize>(
        &mut self,
        parts: &mut Parts<'_, N>,
        cpus: &mut Cpus<'_>,
        reach: &mut Reach,
    ) -> Option<(u64, top_z80::Z80Inputs)> {
        let saved = self.saved.take()?;
        top_state::Stateful::load_scalars(&mut *cpus.sound, &saved.cpu);
        parts.undo.rewind(parts.board);
        let state = &mut parts.board.state;
        state.transactions[SLOT] = saved.record;
        state.reservations[SLOT] = saved.reservation;
        state.set_route(SLOT, saved.route);
        state.mode[SLOT] = saved.mode;
        parts.board.grant_classes[SLOT] = saved.class;
        *parts.settled = saved.settled;
        *parts.effect = saved.effect;
        *parts.last_commit = saved.last_commit;
        *parts.irq_at = saved.irq_at;
        parts.boundaries.copy_from_slice(&saved.boundaries);
        self.paused = false;
        reach.returned();
        Some((saved.now, saved.inputs))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Attempts in `chances`, when each run ends as `kept` says.
    fn attempts(reach: &mut Reach, chances: u32, kept: impl Fn(u32) -> bool) -> u32 {
        let mut attempts = 0;
        for _ in 0..chances {
            if reach.take_chance() {
                if kept(attempts) {
                    reach.kept();
                } else {
                    reach.returned();
                }
                attempts += 1;
            }
        }
        attempts
    }

    #[test]
    fn returns_that_go_on_make_attempts_rare_and_kept_runs_bring_them_back() {
        let mut reach = Reach::default();
        assert_eq!(attempts(&mut reach, 1_000, |_| true), 1_000);
        assert_eq!(reach.ticks(), MOST_REACH);
        // 1, 3, 7 … 127 chances pass, then 255 between two attempts.
        let rare = attempts(&mut reach, 25_600, |_| false);
        assert!((100..=110).contains(&rare), "{rare} attempts");
        assert_eq!(reach.ticks(), LEAST_REACH);
        attempts(&mut reach, 2_000, |_| true);
        assert_eq!(attempts(&mut reach, 1_000, |_| true), 1_000);
    }

    #[test]
    fn one_return_in_many_runs_keeps_the_attempts() {
        let mut reach = Reach::default();
        let made = attempts(&mut reach, 1_000, |run| run % 10 != 9);
        assert!(made > 700, "{made} attempts");
    }
}
