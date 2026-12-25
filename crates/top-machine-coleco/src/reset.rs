// SPDX-License-Identifier: MPL-2.0
//! The console's reset button and the line it drives (note 11 of the crate
//! header). Changes carry their tick and are part of the saved state.

use core::num::NonZeroU64;

use top_bus::{AsyncIn, EdgeRule, Filter, Receiver, Receiving};
use top_coleco::timing;
use top_state::{Pod, StateError};
use top_time::{ClockDef, DomainId, Ratio, Time};
use top_z80::Z80State;

use crate::{
    input::InputError,
    run::{MAX_CUT, TIMEBASE},
};

/// Changes of the button the machine can hold ahead of its cut.
pub const RESET_CAPACITY: usize = 8;

/// Time the line stays driven after the button is released. The board has a
/// resistor and capacitor network there whose delay is not measured; the
/// reference emulators start the processor at once (U-4014).
pub const RESET_RELEASE_TICKS: u64 = 0;

const CLOCK: u64 = timing::CPU_TICKS as u64;

/// The processor samples its reset input on every clock.
const RESET: Receiver = Receiver {
    clock: ClockDef {
        domain: DomainId::Md,
        period: NonZeroU64::new(CLOCK).unwrap(),
        phase: 0,
        cost: Ratio::IDENTITY,
    },
    filter: Filter::Stages(1),
    edge_rule: EdgeRule::Into(1),
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Change {
    #[id(1)]
    tick: u64,
    #[id(2)]
    held: bool,
}

impl Change {
    const VACANT: Self = Self {
        tick: u64::MAX,
        held: false,
    };
}

/// The button, the line and what the processor has taken from it.
#[derive(Clone, Copy, Pod)]
pub(crate) struct ResetLine {
    #[id(1)]
    queue: [Change; RESET_CAPACITY],
    #[id(2)]
    len: u16,
    #[id(3)]
    line: Receiving<1>,
    /// End of the drive once the button is released.
    #[id(4)]
    release_at: Option<u64>,
    /// Count of the last assertion the processor has accepted.
    #[id(5)]
    decided: u64,
}

impl ResetLine {
    pub(crate) fn cold() -> Self {
        Self {
            queue: [Change::VACANT; RESET_CAPACITY],
            len: 0,
            line: Receiving::new(0, Time::md(0), RESET.filter),
            release_at: None,
            decided: 0,
        }
    }

    /// Whether the line is active.
    pub(crate) const fn held(&self) -> bool {
        self.line.level != 0
    }

    /// Queue one change. Equal ticks keep the order they came in.
    pub(crate) fn insert(&mut self, tick: u64, held: bool) -> Result<(), InputError> {
        let len = usize::from(self.len);
        if len == RESET_CAPACITY {
            return Err(InputError::QueueFull);
        }
        let index = self.queue[..len].partition_point(|old| old.tick <= tick);
        self.queue.copy_within(index..len, index + 1);
        self.queue[index] = Change { tick, held };
        self.len += 1;
        Ok(())
    }

    /// Clock edge at which the processor sees a level it has not seen yet.
    fn capture(&self) -> Option<u64> {
        (self.line.seen != self.line.level)
            .then(|| self.line.next_transition(&TIMEBASE, &RESET))
            .flatten()
    }

    /// Tick of the next change of the button, the line or the captured level.
    pub(crate) fn next(&self) -> u64 {
        self.queue[0]
            .tick
            .min(self.release_at.unwrap_or(u64::MAX))
            .min(self.capture().unwrap_or(u64::MAX))
    }

    /// Make every change due at a tick, and return whether the line went
    /// active there.
    pub(crate) fn apply(&mut self, tick: u64) -> bool {
        let at = Time::md(tick);
        let before = self.line.level;
        while self.queue[0].tick == tick {
            let held = self.queue[0].held;
            let len = usize::from(self.len);
            self.queue.copy_within(1..len, 0);
            self.queue[len - 1] = Change::VACANT;
            self.len -= 1;
            if held {
                self.release_at = None;
                if self.line.level == 0 {
                    self.line.drive(&TIMEBASE, &RESET, 1, at);
                }
            } else if self.line.level != 0 && self.release_at.is_none() {
                self.release_at = Some(tick + RESET_RELEASE_TICKS);
            }
            self.release(tick);
        }
        self.release(tick);
        self.line.advance(&TIMEBASE, &RESET, at);
        before == 0 && self.line.level != 0
    }

    fn release(&mut self, tick: u64) {
        if self.release_at == Some(tick) {
            self.release_at = None;
            self.line.drive(&TIMEBASE, &RESET, 0, Time::md(tick));
        }
    }

    /// What the processor reads.
    pub(crate) fn input(&self) -> AsyncIn {
        self.line.async_input(&RESET)
    }

    /// The processor has taken every assertion captured so far.
    pub(crate) const fn accept(&mut self) {
        self.decided = self.line.edge_id;
    }

    /// Tick at which the processor has something to do. Held in reset it
    /// waits for the release, or for an assertion it has not taken.
    pub(crate) fn processor_due(&self, cpu: &Z80State, now: u64) -> u64 {
        if !cpu.in_reset() {
            return now;
        }
        let input = self.input();
        if input.edge_id != self.decided {
            now.max(input.since)
        } else if input.level == 0 {
            now.max(input.released.unwrap_or(0))
        } else {
            u64::MAX
        }
    }

    pub(crate) const fn decided(&self) -> u64 {
        self.decided
    }

    /// Whether everything here is still ahead of an exclusive cut and the
    /// line is one the button can leave behind.
    pub(crate) fn validate(&self, cpu: &Z80State, cut: u64) -> Result<(), StateError> {
        let line = &self.line;
        let queue = self
            .queue
            .split_at_checked(usize::from(self.len))
            .is_some_and(|(used, vacant)| {
                used.iter().all(|item| (cut..=MAX_CUT).contains(&item.tick))
                    && used.windows(2).all(|pair| pair[0].tick <= pair[1].tick)
                    && vacant.iter().all(|item| *item == Change::VACANT)
            });
        let levels = line.level <= 1 && line.prev <= 1 && line.seen <= 1 && line.was <= 1;
        let times = line.changed_at.domain == DomainId::Md
            && line.changed_at.edge <= cut
            && line.tap_edge <= cut
            && line.tap_edge % CLOCK == 0
            && line.seen_at <= line.tap_edge;
        let release = self.release_at.is_none_or(|at| {
            line.level != 0
                && at >= cut
                && at
                    .checked_sub(RESET_RELEASE_TICKS)
                    .is_some_and(|at| at <= cut)
        });
        let taken = self.decided <= line.edge_id && (self.decided != 0 || !cpu.in_reset());
        if queue
            && levels
            && times
            && release
            && taken
            && line.captures_valid(1)
            && self.next() >= cut
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::CPU_CONFIG;
    use top_z80::{Registers, Z80};

    #[test]
    fn a_line_the_button_cannot_leave_behind_is_refused() {
        let cpu = *Z80::new(CPU_CONFIG, Registers::power_on(), 0).state();
        let refused = |change: fn(&mut ResetLine)| {
            let mut line = ResetLine::cold();
            line.insert(3 * CLOCK, true).unwrap();
            assert_eq!(line.validate(&cpu, 2 * CLOCK), Ok(()));
            change(&mut line);
            assert!(line.validate(&cpu, 2 * CLOCK).is_err());
        };
        refused(|line| line.queue[0].tick = 0);
        refused(|line| line.queue[1].held = true);
        refused(|line| line.len = 9);
        refused(|line| line.release_at = Some(CLOCK));
        refused(|line| line.decided = 1);
        refused(|line| line.line.seen = 1);
        refused(|line| line.line.level = 2);
        // Pressed at the start, and the clock edge that shows it is past.
        refused(|line| line.line.level = 1);
    }
}
