// SPDX-License-Identifier: MPL-2.0
//! Sound generator: two wave channels and the DAC register (crate header,
//! quirks 14 to 16).
//!
//! `single-source (MAME)` \[4]. The noise channel is silent: no source
//! describes it (U-4441).

use top_state::Pod;

use crate::file::FILE_LEN;

/// SGC, the control register.
const CONTROL: usize = 0x40;
/// SGC bit 7: the generator is on.
const MASTER: u8 = 0x80;
/// SGC bits that decide whether a write to the DAC register passes: the
/// generator and the DAC on, the three channels off.
const DAC_MASK: u8 = 0x8f;
const DAC_OPEN: u8 = 0x88;
/// Samples in one pass through a wave.
const SAMPLES: u8 = 32;
/// Main-oscillator periods for one count of a period register \[4]
/// (U-4440).
const TICKS_PER_COUNT: u32 = 4;
/// The largest value of a wave channel: sample 15 at level 31.
const WAVE_MAX: u32 = 15 * 31;
const DAC_MAX: u32 = 255;

/// What the three sources drive at one moment.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Pod)]
pub struct Output {
    /// Sample times level of each wave channel, 0..465.
    #[id(1)]
    pub waves: [u16; 2],
    #[id(2)]
    pub dac: u8,
}

impl Output {
    /// The largest value of [`Output::mix`].
    pub const MAX: u32 = 2 * WAVE_MAX * DAC_MAX + 2 * DAC_MAX * WAVE_MAX;

    /// One mono sample. The DAC has twice the range of a wave channel at
    /// full level, as in the reference (U-4442).
    #[must_use]
    pub fn mix(self) -> u32 {
        let [first, second] = self.waves.map(u32::from);
        2 * WAVE_MAX * u32::from(self.dac) + DAC_MAX * (first + second)
    }
}

/// One wave channel.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Pod)]
struct Wave {
    /// Samples already played in this pass.
    #[id(1)]
    position: u8,
    /// Ticks for one sample, taken from the period register when the pass
    /// started.
    #[id(2)]
    pace: u32,
    /// Ticks until the next sample. Zero when it is due, or when the
    /// channel is idle.
    #[id(3)]
    wait: u32,
}

impl Wave {
    /// Give the sample that is due, or `None` when the channel is idle.
    fn step(&mut self, channel: usize, cells: &[u8; FILE_LEN]) -> Option<u16> {
        if self.position % SAMPLES == 0 {
            self.position = 0;
            let enable = MASTER | (1 << channel);
            let at = 0x46 + 2 * channel;
            let period = u16::from_be_bytes([cells[at], cells[at + 1]]);
            if cells[CONTROL] & enable != enable || period == 0 {
                return None;
            }
            self.pace = TICKS_PER_COUNT * u32::from(period);
        }
        let byte = cells[0x60 + 0x10 * channel + usize::from(self.position / 2)];
        let sample = (byte >> (4 * (self.position & 1))) & 15;
        let level = cells[0x42 + 2 * channel] & 31;
        self.position += 1;
        self.wait = self.pace;
        Some(u16::from(sample) * u16::from(level))
    }
}

/// The state of the generator beside its registers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Pod)]
pub struct Sound {
    #[id(1)]
    waves: [Wave; 2],
    /// What the outputs show now.
    #[id(2)]
    output: Output,
    /// The DAC value last let through.
    #[id(3)]
    dac: u8,
}

impl Sound {
    #[must_use]
    pub const fn output(&self) -> Output {
        self.output
    }

    /// A write to SGDA. It passes only while the DAC is on alone.
    pub(crate) fn write_dac(&mut self, control: u8, value: u8) {
        if control & DAC_MASK == DAC_OPEN {
            self.dac = value;
        }
    }

    /// Play `ticks` main-oscillator periods and give each change of the
    /// output to `sink` with its offset, in order.
    ///
    /// Called after each instruction, so a DAC write appears at the end of
    /// the instruction that made it.
    pub(crate) fn play(
        &mut self,
        cells: &[u8; FILE_LEN],
        ticks: u32,
        mut sink: impl FnMut(u32, Output),
    ) {
        let mut now = 0;
        while now < ticks {
            let before = self.output;
            let mut next = ticks - now;
            for (channel, wave) in self.waves.iter_mut().enumerate() {
                if wave.wait == 0 {
                    if let Some(value) = wave.step(channel, cells) {
                        self.output.waves[channel] = value;
                    }
                }
                if wave.wait != 0 {
                    next = next.min(wave.wait);
                }
            }
            if self.output != before {
                sink(now, self.output);
            }
            for wave in &mut self.waves {
                wave.wait = wave.wait.saturating_sub(next);
            }
            now += next;
        }
        if self.output.dac != self.dac {
            self.output.dac = self.dac;
            sink(ticks, self.output);
        }
    }
}
