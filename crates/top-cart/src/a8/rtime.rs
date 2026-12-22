// SPDX-License-Identifier: MPL-2.0
//! R-Time 8 pass-through clock at CCTL `$D5B8–$D5BF` (quirk 10).
//!
//! Address, high nibble and low nibble strobes transfer one byte. Clock
//! registers use binary-coded decimal. See U-3360 for the calendar layout
//! and second-boundary choice.

use core::num::NonZeroU32;

use top_state::{Pod, StateError};
use top_time::Time;

use super::{CartEdge, Claims, Driven, Slot};

/// The launch manifest supplies these values. The epoch is 2000-01-01
/// 00:00:00 and uses a Gregorian calendar with no leap seconds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClockSeed {
    pub seconds_since_2000: u64,
    pub ticks_per_second: NonZeroU32,
    pub start: Time,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub struct RTime8State {
    #[id(1)]
    elapsed_ticks: u64,
    #[id(2)]
    phase: u8,
    #[id(3)]
    address: u8,
    #[id(4)]
    write_high: u8,
    #[id(5)]
    scratch: [u8; 9],
}

/// The clock electrically intercepts the nibble port. Other cycles and
/// both ROM windows pass to the cartridge in its downstream slot.
#[derive(Clone, Debug)]
pub struct RTime8 {
    seed: ClockSeed,
    state: RTime8State,
    downstream: Slot,
}

impl RTime8 {
    pub const CHUNK: [u8; 4] = *b"A8RT";
    pub const VERSION: u16 = 1;

    #[must_use]
    pub const fn new(seed: ClockSeed, downstream: Slot) -> Self {
        Self {
            seed,
            state: RTime8State {
                elapsed_ticks: 0,
                phase: 0,
                address: 0,
                write_high: 0,
                scratch: [0; 9],
            },
            downstream,
        }
    }

    #[must_use]
    pub const fn seed(&self) -> ClockSeed {
        self.seed
    }

    #[must_use]
    pub const fn state(&self) -> RTime8State {
        self.state
    }

    /// # Errors
    /// Rejects invalid serial port continuation.
    pub fn restore(&mut self, state: RTime8State) -> Result<(), StateError> {
        if state.phase > 2
            || state.address > 15
            || state.write_high > 15
            || state.elapsed_ticks > u64::MAX - self.seed.start.edge
        {
            return Err(StateError::InvalidScalar);
        }
        self.state = state;
        Ok(())
    }

    #[must_use]
    pub const fn downstream(&self) -> &Slot {
        &self.downstream
    }

    pub const fn downstream_mut(&mut self) -> &mut Slot {
        &mut self.downstream
    }

    #[must_use]
    pub fn claims(&self) -> Claims {
        self.downstream.claims()
    }

    pub fn advance(&mut self, time: Time) {
        if time.domain == self.seed.start.domain {
            self.state.elapsed_ticks = self
                .state
                .elapsed_ticks
                .max(time.edge.saturating_sub(self.seed.start.edge));
            self.downstream.advance(time);
        }
    }

    pub fn read(&mut self, edge: CartEdge) -> Driven {
        if edge.time.domain != self.seed.start.domain {
            return Driven::OPEN;
        }
        self.advance(edge.time);
        if is_clock_port(edge.address) {
            let result = self.peek_nibble();
            if self.state.phase != 0 {
                self.state.phase = (self.state.phase + 1) % 3;
            }
            result
        } else {
            self.downstream.read(edge)
        }
    }

    pub fn write(&mut self, edge: CartEdge, value: u8) {
        if edge.time.domain != self.seed.start.domain {
            return;
        }
        self.advance(edge.time);
        if !is_clock_port(edge.address) {
            self.downstream.write(edge, value);
            return;
        }
        let nibble = value & 15;
        match self.state.phase {
            0 => {
                self.state.address = nibble;
                self.state.write_high = 0;
            }
            1 => self.state.write_high = nibble,
            _ if self.state.address >= 7 => {
                self.state.scratch[usize::from(self.state.address - 7)] =
                    (self.state.write_high << 4) | nibble;
            }
            _ => {}
        }
        self.state.phase = (self.state.phase + 1) % 3;
    }

    #[must_use]
    pub fn peek(&self, address: u16) -> Driven {
        if is_clock_port(address) {
            self.peek_nibble()
        } else {
            self.downstream.peek(address)
        }
    }

    fn peek_nibble(&self) -> Driven {
        let value = match self.state.phase {
            1 => self.register() >> 4,
            2 => self.register() & 15,
            _ => 0,
        };
        Driven { value, mask: 15 }
    }

    fn register(&self) -> u8 {
        if self.state.address >= 7 {
            return self.state.scratch[usize::from(self.state.address - 7)];
        }
        const CYCLE_SECONDS: u64 = 146_097 * 86_400;
        let elapsed = self.state.elapsed_ticks / u64::from(self.seed.ticks_per_second.get());
        let seconds = (self.seed.seconds_since_2000 % CYCLE_SECONDS + elapsed % CYCLE_SECONDS)
            % CYCLE_SECONDS;
        let value = match self.state.address {
            0 => seconds % 60,
            1 => seconds / 60 % 60,
            2 => seconds / 3600 % 24,
            3 => (seconds / 86_400 + 6) % 7 + 1,
            address => calendar(seconds / 86_400)[usize::from(address - 4)],
        };
        let bcd = ((value / 10) << 4) | (value % 10);
        bcd.to_le_bytes()[0]
    }
}

fn is_clock_port(address: u16) -> bool {
    (0xd5b8..=0xd5bf).contains(&address)
}

fn leap(year: u64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn calendar(mut days: u64) -> [u64; 3] {
    let mut year = 2000;
    let mut length = 365 + u64::from(leap(year));
    while days >= length {
        days -= length;
        year += 1;
        length = 365 + u64::from(leap(year));
    }
    let months = [
        31,
        28 + u64::from(leap(year)),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut month = 1;
    for length in months {
        if days < length {
            break;
        }
        days -= length;
        month += 1;
    }
    [days + 1, month, year % 100]
}
