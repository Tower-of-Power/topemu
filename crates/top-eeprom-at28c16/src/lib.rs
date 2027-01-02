// SPDX-License-Identifier: MPL-2.0
//! # AT28C16 parallel EEPROM
//!
//! ## Used in
//!
//! Settings and high scores of arcade boards: Sony ZN-1 and ZN-2, Namco
//! System 11 and 12, Atari `CoJag`. The Capcom ZN-1 driver uses it.
//!
//! ## Overview and pin map
//!
//! 2048 bytes on a static RAM pinout: A0–A10, I/O0–I/O7, /CE, /OE and /WE
//! \[1]. The board decodes the chip, picks the byte lane and supplies the
//! time in its own ticks. An erased byte reads `FF`.
//!
//! ## Behaviour and quirks
//!
//! Confidence: official \[1] unless a quirk says otherwise.
//!
//! 1. A byte write latches the address and the data and then runs alone. The
//!    chip clears the byte before it writes it, so no erase command exists.
//!    There is no page write.
//! 2. While a write runs, a read **of any address** is a poll. I/O7 is the
//!    complement of the bit being written. The sheet leaves the other seven
//!    outputs undefined. They show the data being written here, as in the
//!    reference emulator (single-source \[2]).
//! 3. A write during a running write does nothing (single-source \[2]; the
//!    sheet only says that a new access can begin after the end).
//! 4. A write of the value already stored takes the full time. The reference
//!    emulator ends it at once \[2]. The sheet describes no comparison.
//! 5. The plain part takes at most 1 ms for a byte, and 0.5 ms is typical.
//!    The AT28C16E takes 100 µs, at most 200 µs. The board chooses.
//! 6. The array keeps the old byte until the write ends. A snapshot holds the
//!    write that runs and its absolute deadline.
//!
//! Left out because they need 12 V on a pin, which no known board supplies:
//! the chip clear and the 32 identification bytes at `7E0`–`7FF`. Also left
//! out: the 5 ms after power-on in which the chip refuses writes. No board
//! reaches its first write that early.
//!
//! ## Known unknowns
//!
//! U-6007: the speed grade on the Sony ZN boards. U-6135: the write gate of
//! `CoJag`, which belongs to that board.
//!
//! ## References
//!
//! - \[1] Atmel, AT28C16 16K (2K x 8) Parallel EEPROMs, rev. 0540B–10/98,
//!   Device Operation and AC Write Characteristics.
//!   <https://ww1.microchip.com/downloads/en/DeviceDoc/doc0540.pdf>
//! - \[2] MAME 7713cf7196a5f412c206117ce2c0d01320e5379f,
//!   src/devices/machine/at28c16.cpp. Behaviour only.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, pod_struct};

#[cfg(test)]
mod tests;

/// Bytes in the array.
pub const SIZE: usize = 0x800;

/// The write that runs. Address and data are zero when none does.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    address: u16,
    data: u8,
    deadline: Option<u64>,
}

pod_struct!(State {
    1 => address: u16 => 0..0x800,
    2 => data: u8,
    3 => deadline: Option<u64>,
});

impl State {
    /// No write runs.
    pub const IDLE: Self = Self {
        address: 0,
        data: 0,
        deadline: None,
    };

    /// When the write that runs ends. The board checks a saved state with it.
    #[must_use]
    pub const fn deadline(&self) -> Option<u64> {
        self.deadline
    }
}

/// One chip.
pub struct Eeprom {
    state: State,
    write_ticks: u64,
    array: MemBlock,
}

impl Eeprom {
    /// Supply the saved image, or `FF` in every byte for a new chip.
    /// `write_ticks` is the length of a byte write in board ticks.
    #[must_use]
    pub fn new(id: MemId, write_ticks: u64, bytes: &[u8; SIZE]) -> Self {
        let mut array = MemBlock::new(id, MemClass::Durable, SIZE);
        let written = array.write(0, bytes);
        debug_assert!(written);
        Self {
            state: State::IDLE,
            write_ticks,
            array,
        }
    }

    /// What the board saves. A write that still runs is not in it.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        self.array.bytes()
    }

    /// When the write that runs ends.
    #[must_use]
    pub const fn busy_until(&self) -> Option<u64> {
        self.state.deadline
    }

    /// Store the byte of a write that has ended by `now`.
    pub fn advance(&mut self, now: u64) {
        if self.state.deadline.is_some_and(|end| end <= now) {
            let written = self
                .array
                .set(usize::from(self.state.address), self.state.data);
            debug_assert!(written);
            self.state = State::IDLE;
        }
    }

    /// Read a byte at a board time that never goes back. Higher address bits
    /// are ignored.
    pub fn read(&mut self, now: u64, address: u16) -> u8 {
        self.advance(now);
        self.peek(address)
    }

    /// What the outputs show at the last board time, without any effect.
    #[must_use]
    pub fn peek(&self, address: u16) -> u8 {
        if self.state.deadline.is_some() {
            self.state.data ^ 0x80
        } else {
            self.array.bytes()[usize::from(address) % SIZE]
        }
    }

    /// Start a byte write, unless one already runs.
    pub fn write(&mut self, now: u64, address: u16, data: u8) {
        self.advance(now);
        if self.state.deadline.is_none() {
            self.state = State {
                address: address & 0x7ff,
                data,
                deadline: Some(now.saturating_add(self.write_ticks)),
            };
            self.advance(now);
        }
    }
}

impl Stateful for Eeprom {
    type Scalars = State;
    type Config = ();
    const CHUNK: [u8; 4] = *b"E28C";
    const VERSION: u16 = 1;

    fn config(&self) -> &() {
        &()
    }
    fn save_scalars(&self, out: &mut State) {
        *out = self.state;
    }
    fn load_scalars(&mut self, state: &State) {
        self.state = *state;
    }

    fn validate(state: &State, (): &()) -> Result<(), StateError> {
        if state.deadline.is_some() || *state == State::IDLE {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut visit: F) {
        visit(&self.array);
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut visit: F) {
        visit(&mut self.array);
    }
}
