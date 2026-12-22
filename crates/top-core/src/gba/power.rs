// SPDX-License-Identifier: MPL-2.0
//! GBA low-power clock mapping (ADR-0034, Frame and STOP).
//!
//! HALTCNT bit 7 set gates the oscillator after the current bus effect.
//! The next oscillator cycle retains all device-local deadlines. Only
//! reference-timed inputs, cartridge work and host outputs run during STOP.
//! Keypad, Game Pak and GPIO SI can qualify against published IE. Resume
//! strictly after the wake on the old 375-edge phase grid (U-2671).
//!
//! See the firmware and IRQ headers for the register map and references.

use top_state::Pod;

use super::{GbaTimebase, board::reference};

const CYCLE: u64 = GbaTimebase::MASTER_CYCLE;
pub(super) const SIO: u16 = 1 << 7;
pub(super) const KEYPAD: u16 = 1 << 12;
pub(super) const GAME_PAK: u16 = 1 << 13;
const WAKE_MASK: u16 = SIO | KEYPAD | GAME_PAK;

#[derive(Clone, Copy, Default, Pod)]
pub(super) struct Power {
    /// Reference edges subtracted from elapsed time to obtain oscillator time.
    #[id(1)]
    pub(super) offset: u64,
    #[id(2)]
    pub(super) stopped: bool,
    #[id(3)]
    wake: u16,
    #[id(4)]
    pub(super) halt_at: Option<u64>,
    #[id(5)]
    pub(super) halted: bool,
    #[id(6)]
    pub(super) halt_wake_at: Option<u64>,
    #[id(7)]
    restart_after: Option<u64>,
}

impl Power {
    pub(super) const fn edge(self, cycle: u64) -> u64 {
        reference(cycle).saturating_add(self.offset)
    }

    pub(super) const fn next(self, tick: u64) -> u64 {
        if self.stopped {
            u64::MAX
        } else {
            self.edge(tick)
        }
    }

    pub(super) fn wake(&mut self, edge: u64, tick: u64, enabled: u16, sources: u16) {
        let qualified = enabled & sources & WAKE_MASK;
        if qualified == 0 {
            return;
        }
        if self.stopped {
            self.resume(edge, tick);
        }
        if self.restart_after.is_some() {
            self.wake |= qualified;
        }
    }

    pub(super) const fn waiting(self) -> bool {
        self.stopped || self.restart_after.is_some()
    }

    pub(super) fn resume(&mut self, edge: u64, tick: u64) {
        self.offset = (edge / CYCLE + 1).saturating_sub(tick) * CYCLE;
        self.stopped = false;
        self.restart_after = Some(edge);
    }

    pub(super) fn adopt_clock(&mut self, power: Self) {
        // Reset clears the wake IRQ while preserving an already scheduled restart.
        self.offset = power.offset;
        self.restart_after = power.restart_after;
    }

    pub(super) fn take_wake(&mut self) -> u16 {
        self.restart_after = None;
        core::mem::take(&mut self.wake)
    }

    pub(super) fn valid(self, tick: u64, cut: u64) -> bool {
        let next = self.edge(tick);
        let last = self.edge(tick.saturating_sub(1));
        self.offset % CYCLE == 0
            && self.wake & !WAKE_MASK == 0
            && if let Some(after) = self.restart_after {
                !self.stopped
                    && after < cut
                    && cut <= next
                    && next == (after / CYCLE * CYCLE).saturating_add(CYCLE)
            } else if (tick != 0 && last >= cut) || self.wake != 0 {
                false
            } else if self.stopped {
                tick != 0 && self.wake == 0
            } else {
                cut <= next
            }
    }
}

#[cfg(test)]
mod tests {
    use super::{GAME_PAK, Power, SIO};

    #[test]
    fn only_enabled_async_sources_resume_on_the_old_phase_grid() {
        let mut power = Power {
            stopped: true,
            ..Power::default()
        };
        // An edge just after 2 * 375 resumes on the following grid edge, 3 * 375.
        power.wake(751, 2, GAME_PAK, SIO);
        power.wake(751, 2, 1 << 3, 1 << 3);
        assert_eq!(power.next(2), u64::MAX);
        power.wake(751, 2, GAME_PAK, GAME_PAK | SIO);
        assert_eq!(power.next(2), 1125);
        assert_eq!(power.take_wake(), GAME_PAK);
        assert_eq!(power.next(3), 1500);
    }
}
