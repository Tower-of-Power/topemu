// SPDX-License-Identifier: MPL-2.0
//! Timers of the board \[1, sections 3.3 and 5]: the channels of two 8253 chips
//! with their interrupt control, and what the computers do not all have, the
//! free-running counter, the second interval timer and the wait port.

use top_i8253::{CounterSnapshot, I8253};
use top_state::{Pod, StateError};

use crate::clock::{MICROSECOND, SERIAL_TIMER, TIMER};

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

/// Second switch of the buzzer, the FM-R register `CFF98h`: a read turns it on
/// and a write turns it off. The buzzer sounds with this switch or with the
/// sound bit of port `0060h`. `consensus` \[3]\[4].
pub const BUZZER_SWITCH: u16 = 0xff98;

const CLEAR_TIMEOUT_0: u8 = 0x80;
const SOUND_GATE: u8 = 0x04;
const ENABLES: u8 = 0x03;

/// Timer channels 0-5, ports `0040h`-`0056h`, and their interrupt control at
/// `0060h`, with the second switch of the buzzer at [`BUZZER_SWITCH`]. Channels
/// 0 and 1 time interrupts, 2 is the buzzer, 4 is the clock of a serial
/// port that the console does not have (quirk 88); 3 and 5 have no clock, they
/// are reserved.
///
/// Times are grid ticks since power-on. The owner calls [`Self::advance`]
/// before every access, at [`Self::next_event`] and before it saves the state.
/// Every gate input is tied high (`inferred`: no source names a gate signal).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct ChannelTimers {
    #[id(1)]
    low: I8253,
    #[id(2)]
    high: I8253,
    /// Time up to which the channels have counted.
    #[id(3)]
    now: u64,
    /// Timeouts of channels 0 and 1, in bits 0 and 1.
    #[id(4)]
    timeouts: u8,
    /// Interrupt enables of channels 0 and 1, in the same bits.
    #[id(5)]
    enables: u8,
    /// Sound bit of port `0060h`.
    #[id(6)]
    sound: bool,
    /// The switch at [`BUZZER_SWITCH`].
    #[id(7)]
    switch: bool,
}

impl ChannelTimers {
    /// The channels at power-on.
    #[must_use]
    pub fn new() -> Self {
        let mut chip = I8253::new();
        for channel in 0..3 {
            chip.set_gate(channel, true);
        }
        Self {
            low: chip,
            high: chip,
            now: 0,
            timeouts: 0b10,
            enables: 0,
            sound: false,
            switch: false,
        }
    }

    /// Let time pass until `now` where nothing listens to the buzzer.
    pub fn advance(&mut self, now: u64) {
        self.play(now, |_, _| {});
    }

    /// Let time pass until `now`. `buzzer` gets the level of the buzzer with
    /// the time from which it holds, `None` while no switch lets it sound:
    /// first the level at the start, then each change.
    pub fn play(&mut self, now: u64, mut buzzer: impl FnMut(u64, Option<bool>)) {
        let audible = self.sound || self.switch;
        buzzer(self.now, audible.then(|| self.low.output(2)));
        let first = self.now / TIMER;
        let pulses = |period| now / period - self.now / period;
        let (low, serial) = (pulses(TIMER), pulses(SERIAL_TIMER));
        for channel in 0..2 {
            // One rising edge is enough: the timeout is a level.
            if self.low.clock(channel, low).any(|edge| edge.level) {
                self.timeouts |= 1 << channel;
            }
        }
        let edges = self.low.clock(2, low);
        if audible {
            for edge in edges {
                buzzer((first + edge.offset) * TIMER, Some(edge.level));
            }
        }
        // Nothing on the console takes this clock (quirk 88).
        let _ = self.high.clock(1, serial);
        self.now = now;
    }

    /// When the request next rises by itself. None also past the end of the
    /// clock's range.
    #[must_use]
    pub fn next_event(&self) -> Option<u64> {
        if self.request() {
            return None;
        }
        (0..2)
            .filter(|channel| self.enables & 1 << channel != 0)
            .filter_map(|channel| {
                let mut chip = self.low;
                chip.clock(channel, HORIZON).find(|edge| edge.level)
            })
            .filter_map(|edge| (self.now / TIMER + edge.offset).checked_mul(TIMER))
            .min()
    }

    /// Level of the interrupt request of the two channels.
    #[must_use]
    pub const fn request(&self) -> bool {
        self.timeouts & self.enables != 0
    }

    /// Both timer chips in board channel order, including unclocked channels.
    #[must_use]
    pub fn counters(&self) -> [CounterSnapshot; 6] {
        let [irq0, irq1, buzzer] = self.low.counters();
        let [reserved3, serial, reserved5] = self.high.counters();
        [irq0, irq1, buzzer, reserved3, serial, reserved5]
    }

    /// Buzzer switch controlled by accesses to the FM-R window.
    #[must_use]
    pub const fn buzzer_switch(&self) -> bool {
        self.switch
    }

    /// Output level of a channel, 0-5.
    #[must_use]
    pub fn output(&self, channel: usize) -> bool {
        if channel < 3 {
            self.low.output(channel)
        } else {
            self.high.output(channel - 3)
        }
    }

    /// Read a port. A counter gives its next byte.
    pub fn read(&mut self, port: u16) -> u8 {
        self.switch |= port == BUZZER_SWITCH;
        match port {
            0x0040 | 0x0042 | 0x0044 | 0x0046 => self.low.read(register(port)),
            0x0050 | 0x0052 | 0x0054 | 0x0056 => self.high.read(register(port)),
            _ => self.peek(port),
        }
    }

    /// Value of a port without the effect of the read.
    #[must_use]
    pub fn peek(&self, port: u16) -> u8 {
        match port {
            0x0040 | 0x0042 | 0x0044 | 0x0046 => self.low.peek(register(port)),
            0x0050 | 0x0052 | 0x0054 | 0x0056 => self.high.peek(register(port)),
            0x0060 => u8::from(self.sound) << 4 | self.enables << 2 | self.timeouts,
            _ => 0xff,
        }
    }

    /// Write a port.
    pub fn write(&mut self, port: u16, value: u8) {
        match port {
            0x0040 | 0x0042 | 0x0044 | 0x0046 => self.write_low(register(port), value),
            0x0050 | 0x0052 | 0x0054 | 0x0056 => self.high.write(register(port), value),
            0x0060 => {
                if value & CLEAR_TIMEOUT_0 != 0 {
                    self.timeouts &= !1;
                }
                self.enables = value & ENABLES;
                self.sound = value & SOUND_GATE != 0;
            }
            BUZZER_SWITCH => self.switch = false,
            _ => {}
        }
    }

    fn write_low(&mut self, register: u8, value: u8) {
        let before = [self.low.output(0), self.low.output(1)];
        self.low.write(register, value);
        // A latch command, bits 5-4 clear, is not a mode.
        let mode_of_1 = register == 3 && value >> 6 == 1 && value & 0x30 != 0;
        if register == 1 || mode_of_1 && !self.low.output(1) {
            self.timeouts &= !0b10;
        }
        for (channel, was_high) in before.into_iter().enumerate() {
            if !was_high && self.low.output(channel) {
                self.timeouts |= 1 << channel;
            }
        }
    }

    /// Check a loaded state against the time of the machine that owns it.
    ///
    /// # Errors
    /// No sequence of accesses leads to the state.
    pub fn validate(&self, now: u64) -> Result<(), StateError> {
        if self.now == now
            && self.low.valid()
            && self.high.valid()
            && (self.timeouts | self.enables) & !ENABLES == 0
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

impl Default for ChannelTimers {
    fn default() -> Self {
        Self::new()
    }
}

/// Pulses in which a running channel surely raises its output: two of the
/// longest counts.
const HORIZON: u64 = 0x2_0000;

const fn register(port: u16) -> u8 {
    (port >> 1 & 3) as u8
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

    /// Start and end ticks of the running interval, even with IRQ 0 pending.
    #[must_use]
    pub fn interval(&self) -> Option<(u64, u64)> {
        self.enabled.then(|| {
            (
                self.started,
                self.started.saturating_add(ticks(self.length)),
            )
        })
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
