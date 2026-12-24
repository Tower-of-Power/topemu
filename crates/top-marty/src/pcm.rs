// SPDX-License-Identifier: MPL-2.0
//! PCM chip of the board \[1, section 8]: its clock, its registers at the ports
//! `04F0h` to `04F8h`, and its wave memory. The chip itself is
//! `top_audio::rf5c68`.

use top_audio::rf5c68::{FRAME_CLOCKS, Rf5c68, WAVE_BYTES, WAVE_FILL};
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};

use crate::clock::{PCM_SAMPLE, SOUND};

const _: () = assert!(FRAME_CLOCKS * SOUND == PCM_SAMPLE);

const WAVE: MemId = MemId {
    path: [6, 2, 0, 0],
    key: 1,
};

/// The chip and its clock, without wave memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct PcmState {
    #[id(1)]
    chip: Rf5c68,
    /// End of the sample in progress, in grid ticks since power-on.
    #[id(2)]
    sample_end: u64,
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
            state: PcmState {
                chip: Rf5c68::RESET,
                sample_end: PCM_SAMPLE,
            },
            wave,
        }
    }

    /// Reset input of the chip at the time `now`. Wave memory stays. The next
    /// sample starts at the last chip clock.
    pub fn reset(&mut self, now: u64) {
        self.state = PcmState {
            chip: Rf5c68::RESET,
            sample_end: now / SOUND * SOUND + PCM_SAMPLE,
        };
    }

    /// Let time pass until `now`. `output` gets each sample that ends, left and
    /// right, with the time of its end.
    pub fn advance(&mut self, now: u64, mut output: impl FnMut(u64, [i16; 2])) {
        while self.state.sample_end <= now {
            let sample = self.state.chip.frame(self.wave.bytes());
            output(self.state.sample_end, sample);
            self.state.sample_end += PCM_SAMPLE;
        }
    }

    /// Write a register, ports `04F0h` to `04F8h`. The registers cannot be
    /// read.
    pub fn write(&mut self, port: u16, value: u8) {
        if let 0x04f0..=0x04f8 = port {
            self.state
                .chip
                .write_register(port.to_le_bytes()[0] & 0xf, value);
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
    /// No sequence of accesses leads to the state.
    pub fn restore(&mut self, state: &PcmState, now: u64) -> Result<(), StateError> {
        let end = state.sample_end;
        // The sample began at a chip clock since power-on and has not ended.
        let in_progress = end
            .checked_sub(PCM_SAMPLE)
            .is_some_and(|start| start <= now && now < end && start % SOUND == 0);
        if !in_progress || !state.chip.valid() {
            return Err(StateError::InvalidScalar);
        }
        self.state = *state;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
