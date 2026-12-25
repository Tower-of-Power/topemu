// SPDX-License-Identifier: MPL-2.0
//! PCM chip of the board \[1, section 8]: its clock, its registers at the ports
//! `04F0h` to `04F8h`, its wave memory, and the interrupt flags that the board
//! adds at `04EAh` and `04EBh`. The chip itself is `top_audio::rf5c68`.

use top_audio::rf5c68::{FRAME_CLOCKS, Rf5c68, WAVE_BYTES, WAVE_FILL};
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};

use crate::clock::{PCM_SAMPLE, SOUND};

const _: () = assert!(FRAME_CLOCKS * SOUND == PCM_SAMPLE);

const WAVE: MemId = MemId {
    path: [6, 2, 0, 0],
    key: 1,
};

/// Port of the interrupt mask.
const MASK: u16 = 0x04ea;
/// Port of the interrupt flags.
const FLAGS: u16 = 0x04eb;

/// The chip, its clock and its interrupts, without wave memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct PcmState {
    #[id(1)]
    chip: Rf5c68,
    /// End of the sample in progress, in grid ticks since power-on.
    #[id(2)]
    sample_end: u64,
    /// Interrupt mask, one bit for each 8 KiB of wave memory. A zero keeps the
    /// flag from rising.
    #[id(3)]
    mask: u8,
    /// Interrupt flags, in the order of the mask.
    #[id(4)]
    flags: u8,
}

impl PcmState {
    /// The state after a reset, with the end of the first sample.
    const fn reset(sample_end: u64) -> Self {
        Self {
            chip: Rf5c68::RESET,
            sample_end,
            mask: 0,
            flags: 0,
        }
    }

    /// Check a state that the owner saved at the time `now`.
    ///
    /// # Errors
    /// No sequence of accesses leads to the state.
    pub fn validate(&self, now: u64) -> Result<(), StateError> {
        let end = self.sample_end;
        // The sample began at a chip clock since power-on and has not ended.
        let in_progress = end
            .checked_sub(PCM_SAMPLE)
            .is_some_and(|start| start <= now && now < end && start % SOUND == 0);
        if in_progress && self.chip.valid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

/// PCM chip with its clock, ports and wave memory.
///
/// Times are grid ticks since power-on. The owner calls [`Self::advance`]
/// before every access and before it saves the state.
pub struct Pcm {
    state: PcmState,
    wave: MemBlock,
}

impl Default for Pcm {
    fn default() -> Self {
        Self::new()
    }
}

impl Pcm {
    /// The chip at power-on.
    ///
    /// # Panics
    /// Never: the memory has the size that is filled.
    #[must_use]
    pub fn new() -> Self {
        let mut wave = MemBlock::new(WAVE, MemClass::Volatile, WAVE_BYTES);
        assert!(wave.fill(0, WAVE_BYTES, WAVE_FILL));
        Self {
            state: PcmState::reset(PCM_SAMPLE),
            wave,
        }
    }

    /// Reset input of the chip at the time `now`. Wave memory stays. The next
    /// sample starts at the last chip clock.
    pub fn reset(&mut self, now: u64) {
        self.state = PcmState::reset(now / SOUND * SOUND + PCM_SAMPLE);
    }

    /// Let time pass until `now`. `output` gets each sample that ends, left and
    /// right, with the time of its end.
    pub fn advance(&mut self, now: u64, mut output: impl FnMut(u64, [i16; 2])) {
        while self.state.sample_end <= now {
            let (mask, flags) = (self.state.mask, &mut self.state.flags);
            let sample = self.state.chip.frame(self.wave.bytes(), |block| {
                *flags |= mask & 1 << (block >> 1);
            });
            output(self.state.sample_end, sample);
            self.state.sample_end += PCM_SAMPLE;
        }
    }

    /// Whether an interrupt flag is set.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.state.flags != 0
    }

    /// A time before which [`Self::interrupt`] stays as it is, if no access comes.
    /// It can be earlier than the change, but always comes after the last
    /// [`Self::advance`]. None while only an access can change the level.
    #[must_use]
    pub const fn next_event(&self) -> Option<u64> {
        let state = &self.state;
        if state.mask != 0 && state.flags == 0 && state.chip.on() {
            Some(state.sample_end)
        } else {
            None
        }
    }

    /// Read a port. A read of the interrupt flags clears them. The registers of
    /// the chip cannot be read.
    pub fn read(&mut self, port: u16) -> u8 {
        let value = self.peek(port);
        if port == FLAGS {
            self.state.flags = 0;
        }
        value
    }

    /// Value of a port without the effect of the read.
    #[must_use]
    pub const fn peek(&self, port: u16) -> u8 {
        match port {
            MASK => self.state.mask,
            FLAGS => self.state.flags,
            _ => 0xff,
        }
    }

    /// Write the interrupt mask, or a register of the chip at `04F0h` to
    /// `04F8h`. A flag that is set stays, whatever the mask.
    pub fn write(&mut self, port: u16, value: u8) {
        match port {
            MASK => self.state.mask = value,
            0x04f0..=0x04f8 => self
                .state
                .chip
                .write_register(port.to_le_bytes()[0] & 0xf, value),
            _ => {}
        }
    }

    /// Read a byte of the 4 KiB window. The chip keeps the memory for itself
    /// while it runs.
    #[must_use]
    pub fn read_wave(&self, offset: u16) -> u8 {
        if self.state.chip.on() {
            return 0xff;
        }
        self.wave.bytes()[self.state.chip.window(offset)]
    }

    /// Write a byte of the 4 KiB window.
    ///
    /// # Panics
    /// Never: the window is inside the memory.
    pub fn write_wave(&mut self, offset: u16, value: u8) {
        assert!(self.wave.set(self.state.chip.window(offset), value));
    }

    /// The chip, for inspection.
    #[must_use]
    pub const fn chip(&self) -> &Rf5c68 {
        &self.state.chip
    }

    /// Wave memory, which has its own block in a state file.
    #[must_use]
    pub const fn wave(&self) -> &MemBlock {
        &self.wave
    }

    /// Wave memory, to load it from a state file.
    pub const fn wave_mut(&mut self) -> &mut MemBlock {
        &mut self.wave
    }

    /// The rest of the state.
    #[must_use]
    pub const fn state(&self) -> &PcmState {
        &self.state
    }

    /// Take a state that the owner saved at the time `now`. Wave memory does
    /// not change. Nothing changes on an error.
    ///
    /// # Errors
    /// Those of [`PcmState::validate`].
    pub fn restore(&mut self, state: &PcmState, now: u64) -> Result<(), StateError> {
        state.validate(now)?;
        self.state = *state;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
