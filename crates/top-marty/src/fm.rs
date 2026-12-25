// SPDX-License-Identifier: MPL-2.0
//! FM chip of the board \[1, section 8], ports `04D8h` to `04DEh`: its clock,
//! its ports and its output samples. The chip itself is `top-opn2`.

use top_opn2::{Config, Opn2, Opn2State, SLOT_TICKS};
use top_state::{Pod, StateError, Stateful};

use crate::clock::SOUND;

/// The chip as this board uses it: a YM3438 that gives the live status at its
/// first port only.
pub const CONFIG: Config = Config {
    all_status_ports: false,
    ..Config::YM3438
};

/// Chip clocks in one slot of the chip.
const SLOT_CLOCKS: u64 = 6;
/// Slots in one output sample.
const SAMPLE_SLOTS: u8 = 24;
/// Chip clocks in one output sample.
const SAMPLE_CLOCKS: u64 = SLOT_CLOCKS * SAMPLE_SLOTS as u64;
/// Samples in one count of timer B.
const TIMER_B_SAMPLES: u64 = 16;
/// The chip crate counts in ticks of another board's clock. Only the number of
/// them in one chip clock matters here.
const CLOCK_TICKS: u64 = SLOT_TICKS as u64 / SLOT_CLOCKS;
const _: () = assert!(CLOCK_TICKS * SLOT_CLOCKS == SLOT_TICKS as u64);

/// What the board adds to the state of the chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct FmState {
    /// Chip clocks since power-on.
    #[id(1)]
    clocks: u64,
    /// Sum of the output levels in the sample in progress, left and right.
    #[id(2)]
    sum: [i16; 2],
}

impl FmState {
    /// At power-on.
    pub const POWER_ON: Self = Self {
        clocks: 0,
        sum: [0; 2],
    };
}

/// FM chip with its clock and ports.
///
/// Times are grid ticks since power-on. The owner calls [`Self::advance`]
/// before every access and before it saves the state. The chip takes a write at
/// the end of the slot in progress, which lasts 0.75 µs.
pub struct Fm {
    chip: Opn2,
    board: FmState,
}

impl Default for Fm {
    fn default() -> Self {
        Self::new()
    }
}

impl Fm {
    /// The chip at power-on.
    #[must_use]
    pub fn new() -> Self {
        Self {
            chip: Opn2::new(CONFIG),
            board: FmState::POWER_ON,
        }
    }

    /// Reset input of the chip. The sample in progress is lost and the next one
    /// starts at the last chip clock.
    pub fn reset(&mut self) {
        self.chip.reset();
        self.board.sum = [0; 2];
    }

    /// Let time pass until `now`. `output` gets each sample that ends, with the
    /// time of its end: the sum of the levels of the 24 slots, left and right.
    pub fn advance(&mut self, now: u64, mut output: impl FnMut(u64, [i16; 2])) {
        let clocks = (now / SOUND).saturating_sub(self.board.clocks);
        let state = self.chip.state();
        let mut slot = state.slot;
        // Clocks since power-on at the end of the slot in progress.
        let mut end = self.board.clocks + SLOT_CLOCKS - u64::from(state.remainder) / CLOCK_TICKS;
        let sum = &mut self.board.sum;
        self.chip.advance(clocks * CLOCK_TICKS, |levels| {
            for (sum, level) in sum.iter_mut().zip(levels) {
                *sum += level;
            }
            slot += 1;
            if slot == SAMPLE_SLOTS {
                output(end * SOUND, *sum);
                *sum = [0; 2];
                slot = 0;
            }
            end += SLOT_CLOCKS;
        });
        self.board.clocks += clocks;
    }

    /// Level of the interrupt output: a timer of the chip ended with its flag
    /// enabled.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.chip.irq()
    }

    /// A time before which [`Self::interrupt`] stays as it is, if no write comes.
    /// It can be earlier than the change, but always comes after the last
    /// [`Self::advance`]. None while only a write can change the level.
    #[must_use]
    pub fn next_event(&self) -> Option<u64> {
        const CLEAR_FLAGS: u8 = 0x30;
        let state = self.chip.state();
        let control = state.timer_control;
        let written =
            state.host.address_strobe || state.host.data_strobe || control & CLEAR_FLAGS != 0;
        // Clocks that surely pass before the chip changes the output.
        let clocks = if written {
            0
        } else if self.interrupt() {
            return None;
        } else {
            let fast = state.test21 & 4 != 0;
            // Samples until each timer has its last count behind it.
            let a = 0x400 - u64::from(state.timer_a.count);
            let b = (0x100 - u64::from(state.timer_b.count)) * TIMER_B_SAMPLES
                - u64::from(state.b_divider);
            let (timer_a, timer_b) = (&state.timer_a, &state.timer_b);
            let ends = [timer_a, timer_b].map(|timer| fast || timer.carry || timer.reload);
            let a = samples_left(control, timer_a.running, ends[0], a);
            let b = samples_left(control >> 1, timer_b.running, ends[1], b);
            let samples = a.into_iter().chain(b).min()?;
            samples * SAMPLE_CLOCKS
        };
        let slot = SLOT_CLOCKS - u64::from(state.remainder) / CLOCK_TICKS;
        (self.board.clocks + clocks.max(slot)).checked_mul(SOUND)
    }

    /// Read a port. `04D8h` gives the live status and latches it; the other
    /// three give the latch.
    pub fn read(&mut self, port: u16) -> u8 {
        chip_port(port).map_or(0xff, |port| self.chip.read(port))
    }

    /// Value of a port without the effect of the read.
    #[must_use]
    pub fn peek(&self, port: u16) -> u8 {
        let mut copy = Self::new();
        copy.chip.load_scalars(self.chip.state());
        copy.read(port)
    }

    /// Write a port: the two register addresses at `04D8h` and `04DCh`, their
    /// data at `04DAh` and `04DEh`.
    pub fn write(&mut self, port: u16, value: u8) {
        if let Some(port) = chip_port(port) {
            self.chip.write(port, value);
        }
    }

    /// The chip, which has its own chunk in a state file.
    #[must_use]
    pub const fn chip(&self) -> &Opn2 {
        &self.chip
    }

    /// The rest of the state.
    #[must_use]
    pub const fn state(&self) -> &FmState {
        &self.board
    }

    /// Check a state that the owner saved at the time `now`.
    ///
    /// # Errors
    /// No sequence of accesses leads to the state.
    pub fn validate(chip: &Opn2State, board: &FmState, now: u64) -> Result<(), StateError> {
        Opn2::validate(chip, &CONFIG)?;
        // Clocks since the sample in progress began.
        let sample = u64::from(chip.slot) * SLOT_CLOCKS + u64::from(chip.remainder) / CLOCK_TICKS;
        // A level has nine bits with the sign.
        let slots = i16::from(chip.slot);
        let sums = -256 * slots..=255 * slots;
        // The counter of the busy flag stops at zero only.
        let busy_ended = !chip.host.busy_latch && chip.host.busy_count != 0;
        if board.clocks != now / SOUND
            || sample > board.clocks
            || u64::from(chip.remainder) % CLOCK_TICKS != 0
            || busy_ended
            || board.sum.iter().any(|sum| !sums.contains(sum))
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Take a saved state that the owner saved at the time `now`. Nothing
    /// changes on an error.
    ///
    /// # Errors
    /// Those of [`Self::validate`].
    pub fn restore(
        &mut self,
        chip: &Opn2State,
        board: &FmState,
        now: u64,
    ) -> Result<(), StateError> {
        Self::validate(chip, board, now)?;
        self.chip.load_scalars(chip);
        self.board = *board;
        Ok(())
    }
}

/// Whole samples that surely pass before a timer raises its flag. `control` has
/// the load bit of the timer in bit 0 and its enable bit in bit 2; `now` says
/// that it can count or end in any slot. None if it raises no flag.
const fn samples_left(control: u8, running: bool, now: bool, samples: u64) -> Option<u64> {
    if control & 4 == 0 {
        None
    } else if now || control & 1 != 0 && !running {
        Some(0)
    } else if running {
        // The first of them may be about to end.
        Some(samples - 1)
    } else {
        None
    }
}

/// Port of the chip behind an I/O port. The chip sits on the even ports.
const fn chip_port(port: u16) -> Option<u8> {
    match port {
        0x04d8 => Some(0),
        0x04da => Some(1),
        0x04dc => Some(2),
        0x04de => Some(3),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
