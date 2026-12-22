// SPDX-License-Identifier: MPL-2.0
//! SIO wire levels, their reduction and the timed 8N1 primitives a peripheral
//! uses (crate header, "Line map" and quirks 1-2).
//!
//! Every time is an absolute tick of the connector's clock. A unit is built
//! with the number of ticks in one slot (90 on the computer), so nothing here
//! knows the console model. Half cells are exact when a slot has an even
//! number of ticks.

use top_state::pod_struct;

/// Levels the computer drives; `true` is a high line. COMMAND and MOTOR are
/// active low.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HostLines {
    /// DATA OUT.
    pub sod: bool,
    pub command: bool,
    pub motor: bool,
}

impl HostLines {
    /// Every line released, as after reset.
    pub const IDLE: Self = Self {
        sod: true,
        command: true,
        motor: true,
    };
}

/// What one peripheral does to DATA IN.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DataDrive {
    #[default]
    Release,
    PullLow,
}

/// DATA IN is the wired AND of every device and idles high.
pub fn data_in(drives: impl IntoIterator<Item = DataDrive>) -> bool {
    drives.into_iter().all(|drive| drive == DataDrive::Release)
}

/// The SIO frame checksum: an 8-bit sum with each carry added back.
#[must_use]
pub fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |sum, &byte| {
        let (sum, carry) = sum.overflowing_add(byte);
        sum + u8::from(carry)
    })
}

/// Largest bit cell and start time accepted from a saved state.
const MAX_CELL: u64 = 1 << 24;
const MAX_TIME: u64 = 1 << 62;

/// One byte decoded by a [`Receiver`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RxByte {
    pub byte: u8,
    /// End of the last data cell, the tick at which the byte is admitted.
    pub data_end: u64,
    /// End of the stop cell. The stop bit itself is not checked.
    pub stop_end: u64,
}

const ARMED: u8 = 0;
const FIRST_BIT: u8 = 1;
const ADMIT: u8 = 9;
const REARM: u8 = 10;
const WAIT_HIGH: u8 = 11;

/// A device's own asynchronous receiver (quirk 1). It never shares a clock
/// with the sender.
///
/// At each tick, call [`Receiver::line`] with the level first and then
/// [`Receiver::fire`] for a deadline due at that tick, so a sample sees a
/// change made at the same tick.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Receiver {
    phase: u8,
    shift: u8,
    level: bool,
    start: u64,
    cell: u64,
}

pod_struct!(Receiver {
    1 => phase: u8,
    2 => shift: u8,
    3 => level: bool,
    4 => start: u64,
    5 => cell: u64,
});

impl Default for Receiver {
    fn default() -> Self {
        Self {
            phase: ARMED,
            shift: 0,
            level: true,
            start: 0,
            cell: 0,
        }
    }
}

impl Receiver {
    /// Observes DATA OUT at `now`. A falling edge on an armed receiver starts
    /// a byte with a bit cell of `cell` ticks.
    pub fn line(&mut self, now: u64, level: bool, cell: u64) {
        if self.phase == ARMED && self.level && !level {
            self.phase = FIRST_BIT;
            self.shift = 0;
            self.start = now;
            self.cell = cell;
        } else if self.phase == WAIT_HIGH && level {
            self.phase = ARMED;
        }
        self.level = level;
    }

    /// The tick of the next sample, admission or rearm.
    #[must_use]
    pub fn deadline(&self) -> Option<u64> {
        let half_cells = |halves: u64| self.start + self.cell * halves / 2;
        match self.phase {
            FIRST_BIT..ADMIT => Some(half_cells(2 * u64::from(self.phase - FIRST_BIT) + 3)),
            ADMIT => Some(half_cells(18)),
            REARM => Some(half_cells(19)),
            _ => None,
        }
    }

    /// Runs the step due at [`Receiver::deadline`].
    pub fn fire(&mut self) -> Option<RxByte> {
        match self.phase {
            FIRST_BIT..ADMIT => {
                self.shift |= u8::from(self.level) << (self.phase - FIRST_BIT);
                self.phase += 1;
                None
            }
            ADMIT => {
                self.phase = REARM;
                Some(RxByte {
                    byte: self.shift,
                    data_end: self.start + 9 * self.cell,
                    stop_end: self.start + 10 * self.cell,
                })
            }
            REARM => {
                self.phase = if self.level { ARMED } else { WAIT_HIGH };
                None
            }
            _ => None,
        }
    }

    /// Whether a restored value can be executed.
    #[must_use]
    pub const fn valid(&self) -> bool {
        self.phase <= WAIT_HIGH && self.cell <= MAX_CELL && self.start <= MAX_TIME
    }
}

/// Edges of one 8N1 byte: the start bit, eight data bits and the stop level.
const EDGES: u8 = 10;

/// A device's own asynchronous transmitter (quirk 2): a start bit, eight data
/// bits from bit 0, then high until the next byte. The caller owns the byte
/// period.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Transmitter {
    byte: u8,
    next: u8,
    low: bool,
    start: u64,
    cell: u64,
}

pod_struct!(Transmitter {
    1 => byte: u8,
    2 => next: u8,
    3 => low: bool,
    4 => start: u64,
    5 => cell: u64,
});

impl Default for Transmitter {
    fn default() -> Self {
        Self {
            byte: 0,
            next: EDGES,
            low: false,
            start: 0,
            cell: 0,
        }
    }
}

impl Transmitter {
    /// Starts `byte` with its start bit beginning at `start`. The caller
    /// calls this once the previous byte has reached its stop level.
    pub fn send(&mut self, start: u64, byte: u8, cell: u64) {
        self.byte = byte;
        self.next = 0;
        self.start = start;
        self.cell = cell;
    }

    /// The tick of the next bit boundary.
    #[must_use]
    pub fn deadline(&self) -> Option<u64> {
        (self.next < EDGES).then(|| self.start + u64::from(self.next) * self.cell)
    }

    /// Applies the edge due at [`Transmitter::deadline`].
    pub fn fire(&mut self) {
        if self.next >= EDGES {
            return;
        }
        self.low = match self.next {
            0 => true,
            9 => false,
            bit => self.byte & (1 << (bit - 1)) == 0,
        };
        self.next += 1;
    }

    #[must_use]
    pub const fn drive(&self) -> DataDrive {
        if self.low {
            DataDrive::PullLow
        } else {
            DataDrive::Release
        }
    }

    /// Whether a restored value can be executed.
    #[must_use]
    pub const fn valid(&self) -> bool {
        self.next <= EDGES && self.cell <= MAX_CELL && self.start <= MAX_TIME
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SLOT: u64 = 90;

    #[test]
    fn checksum_vectors() {
        for (bytes, sum) in [
            ([0x31, 0x53, 0x00, 0x00], 0x84),
            ([0x31, 0x21, 0x00, 0x00], 0x52),
            ([0x34, 0x50, 0x69, 0x01], 0xee),
            ([0x31, 0x52, 0x01, 0x00], 0x84),
            ([0x31, 0x57, 0xd0, 0x02], 0x5b),
            ([0x31, 0x4e, 0x00, 0x00], 0x7f),
        ] {
            assert_eq!(checksum(&bytes), sum);
        }
        assert_eq!(checksum(&[0xff; 128]), 0xff);
        let ramp: [u8; 128] = core::array::from_fn(|i| u8::try_from(i).unwrap());
        assert_eq!(checksum(&ramp), 0xdf);
        assert_eq!(checksum(&[0; 128]), 0);
    }

    #[test]
    fn data_in_is_a_wired_and() {
        assert!(data_in([]));
        assert!(data_in([DataDrive::Release, DataDrive::Release]));
        assert!(!data_in([DataDrive::Release, DataDrive::PullLow]));
    }

    /// Sends `byte` with a sender cell of `tx` slots into a receiver with a
    /// cell of `rx` slots, stepping every bit boundary of both.
    fn loopback(byte: u8, tx: u64, rx: u64) -> RxByte {
        let mut sender = Transmitter::default();
        let mut receiver = Receiver::default();
        sender.send(1_000, byte, tx * SLOT);
        loop {
            let sent = sender.deadline();
            let due = receiver.deadline();
            let now = [sent, due].into_iter().flatten().min().unwrap();
            if sent == Some(now) {
                sender.fire();
            }
            receiver.line(now, sender.drive() == DataDrive::Release, rx * SLOT);
            if due == Some(now)
                && let Some(received) = receiver.fire()
            {
                return received;
            }
        }
    }

    #[test]
    fn receiver_samples_on_its_own_clock() {
        for tx in [93, 94, 95] {
            for byte in [0x00, 0x31, 0x53, 0xa5, 0xff] {
                let received = loopback(byte, tx, 94);
                assert_eq!(received.byte, byte, "sender cell {tx}");
                assert_eq!(received.data_end, 1_000 + 9 * 94 * SLOT);
                assert_eq!(received.stop_end, 1_000 + 10 * 94 * SLOT);
            }
        }
        assert_ne!(loopback(0x55, 34, 94).byte, 0x55);
    }

    #[test]
    fn receiver_waits_for_high_after_a_long_low() {
        let mut receiver = Receiver::default();
        receiver.line(0, false, 94 * SLOT);
        while receiver.deadline().is_some() {
            receiver.fire();
        }
        receiver.line(100_000, false, 94 * SLOT);
        assert_eq!(receiver.deadline(), None);
        receiver.line(100_001, true, 94 * SLOT);
        receiver.line(100_002, false, 94 * SLOT);
        assert_eq!(receiver.deadline(), Some(100_002 + 141 * SLOT));
    }
}
