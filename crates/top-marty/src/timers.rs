// SPDX-License-Identifier: MPL-2.0
//! Timers of the console that the computers do not all have \[1, sections 3.3
//! and 5]: the free-running counter, the second interval timer and the wait
//! port. The timer channels at `0040h`-`0056h` are a separate chip.

use top_state::{Pod, StateError};

use crate::clock::MICROSECOND;

/// Time that a write to port `006Ch` holds the processor, on top of the bus
/// cycle. A read does not wait. `single-source (FMT)`.
pub const WAIT_HOLD: u64 = MICROSECOND;
/// What port `006Ch` reads, `single-source (Geartowns)`.
pub const WAIT_READ: u8 = 0;

/// Byte of the free-running counter at port `0026h` or `0027h`: microseconds
/// since power-on, 16 bits. `uptime` counts grid ticks. The two bytes are not
/// latched together, `single-source (Geartowns)`; a word read is one bus cycle.
#[must_use]
pub const fn free_run(port: u16, uptime: u64) -> u8 {
    let [low, high] = ((uptime / MICROSECOND) as u16).to_le_bytes();
    if port & 1 == 0 { low } else { high }
}

const DISABLE: u8 = 0x80;
const REQUEST: u8 = 0x40;
const OVERRUN: u8 = 0x20;

/// Second interval timer, ports `0068h`, `006Ah` and `006Bh`. Its request goes
/// to interrupt line 0.
///
/// The interval in progress keeps the length it started with; the period
/// registers give the length of the one after it. Times are grid ticks since
/// power-on. The owner calls [`Self::advance`] before every access, at
/// [`Self::next_event`] and before it saves the state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct IntervalTimer {
    #[id(1)]
    enabled: bool,
    /// An interval ended and the status was not read since.
    #[id(2)]
    request: bool,
    /// Another interval ended while the request was waiting.
    #[id(3)]
    overrun: bool,
    /// Period registers. Microseconds; zero stands for 65 536.
    #[id(4)]
    period: u16,
    /// Length of the interval in progress, in the same form. Zero while
    /// disabled.
    #[id(5)]
    length: u16,
    /// Start of the interval in progress. Zero while disabled.
    #[id(6)]
    started: u64,
}

impl IntervalTimer {
    /// At power-on: disabled, `single-source (Geartowns)`.
    pub const POWER_ON: Self = Self {
        enabled: false,
        request: false,
        overrun: false,
        period: 0,
        length: 0,
        started: 0,
    };

    /// Let time pass until `now`.
    pub const fn advance(&mut self, now: u64) {
        if !self.enabled || now - self.started < ticks(self.length) {
            return;
        }
        self.end_interval();
        // Every later interval has the length of the registers.
        let missed = (now - self.started) / ticks(self.length);
        if missed != 0 {
            self.end_interval();
            self.started += (missed - 1) * ticks(self.length);
        }
    }

    /// The interval in progress ends and the next one starts.
    const fn end_interval(&mut self) {
        self.started += ticks(self.length);
        self.length = self.period;
        self.overrun = self.request;
        self.request = true;
    }

    /// When the request next changes by itself. None while the timer is
    /// disabled or a request is already waiting.
    #[must_use]
    pub const fn next_event(&self) -> Option<u64> {
        if self.enabled && !self.request {
            Some(self.started + ticks(self.length))
        } else {
            None
        }
    }

    /// Level of the interrupt request.
    #[must_use]
    pub const fn request(&self) -> bool {
        self.request
    }

    /// Read a port. The status read ends the request.
    pub const fn read(&mut self, port: u16) -> u8 {
        let value = self.peek(port);
        if port == 0x0068 {
            self.request = false;
            self.overrun = false;
        }
        value
    }

    /// Value of a port without the effect of the read.
    #[must_use]
    pub const fn peek(&self, port: u16) -> u8 {
        let [low, high] = self.period.to_le_bytes();
        match port {
            0x0068 => {
                let mut status = 0;
                if !self.enabled {
                    status |= DISABLE;
                }
                if self.request {
                    status |= REQUEST;
                }
                if self.overrun {
                    status |= OVERRUN;
                }
                status
            }
            0x006a => low,
            0x006b => high,
            _ => 0xff,
        }
    }

    /// Write a port at the time `now`. A new period applies from the next
    /// interval. Enabling starts a full interval, and does nothing when the
    /// timer already counts.
    pub const fn write(&mut self, port: u16, value: u8, now: u64) {
        let [low, high] = self.period.to_le_bytes();
        match port {
            0x0068 if value & DISABLE != 0 => {
                *self = Self {
                    period: self.period,
                    ..Self::POWER_ON
                }
            }
            0x0068 if !self.enabled => {
                self.enabled = true;
                self.started = now;
                self.length = self.period;
            }
            0x006a => self.period = u16::from_le_bytes([value, high]),
            0x006b => self.period = u16::from_le_bytes([low, value]),
            _ => {}
        }
    }

    /// Check a loaded state against the time of the machine that owns it, which
    /// advanced the timer to that time before it saved.
    ///
    /// # Errors
    /// No sequence of accesses leads to the state.
    pub const fn validate(&self, now: u64) -> Result<(), StateError> {
        let sound = if self.enabled {
            // Each flag needs an interval that ended, of 1 µs at least.
            let ended = self.request as u64 + self.overrun as u64;
            self.started <= now
                && now - self.started < ticks(self.length)
                && self.started >= ended * MICROSECOND
                && (self.request || !self.overrun)
        } else {
            !self.request && !self.overrun && self.length == 0 && self.started == 0
        };
        if sound {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

/// Grid ticks of a length in the form of the period registers.
const fn ticks(length: u16) -> u64 {
    // Zero wraps to the longest.
    (length.wrapping_sub(1) as u64 + 1) * MICROSECOND
}

#[cfg(test)]
mod tests;
