// SPDX-License-Identifier: MPL-2.0
//! Sound generator: two wave channels and the D/A register (crate header,
//! quirks 14 to 16).
//!
//! `official` \[2] pp. 41 to 44, except where a comment says otherwise. The
//! noise channel is silent: its sequence is not documented (U-4441).
//!
//! A sample runs to its end. At each reload the channel uses the
//! constant then in effect, holding both sample and position for 0 or 1.
//! A reload coincident with the end of a write sees the new constant
//! (quirks 14 and 16, `inferred`, U-4440).

use top_state::Pod;

use crate::file::FILE_LEN;

/// SGC, the control register.
pub(crate) const CONTROL: usize = 0x40;
/// SGDA, the D/A register.
const DAC: usize = 0x4e;
/// SGC bit 7: the output is on.
const MASTER: u8 = 0x80;
/// SGC bit 3: the D/A register is heard, while bits 2..0 are clear.
const DIRECT: u8 = 0x08;
const CHANNELS: u8 = 0x07;
/// Samples in one pass through a wave.
const SAMPLES: u8 = 32;
/// The level of a channel sample of zero: half of the D/A range.
const CENTRE: i32 = 0x100;

/// The highest output level. One unit is half a step of the 8-bit D/A
/// converter, so that an attenuated wave keeps its last bit.
pub const MAX_LEVEL: u16 = 510;

/// What a channel reads when a sample begins (quirk 14). Kept only
/// across a single CPU step so a write cannot change an earlier reload.
pub struct WaveData {
    samples: [u8; 16],
    duration: u32,
}

impl WaveData {
    pub(crate) fn read(channel: usize, cells: &[u8; FILE_LEN]) -> Self {
        let at = 0x46 + 2 * channel;
        let constant = u16::from_be_bytes([cells[at], cells[at + 1]]) & 0x0fff;
        let start = 0x60 + 0x10 * channel;
        let mut samples = [0; 16];
        samples.copy_from_slice(&cells[start..start + 16]);
        Self {
            samples,
            duration: u32::from(constant.saturating_sub(1)),
        }
    }
}

/// One wave channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
struct Wave {
    #[id(1)]
    running: bool,
    /// The sample that plays, 0..31.
    #[id(2)]
    position: u8,
    /// Its value, -8..7.
    #[id(3)]
    sample: i8,
    /// Main-oscillator periods until the next sample. Zero when it is due
    /// or when the time constant holds the channel.
    #[id(4)]
    wait: u32,
}

impl Wave {
    /// The state after a hardware reset.
    const RESET: Self = Self {
        running: false,
        position: 0,
        sample: 0,
        wait: 0,
    };
}

impl Wave {
    /// Start the sample at the current position.
    ///
    /// It lasts one period less than the time constant. The data sheet
    /// does not allow a constant of 0 or 1; the channel holds its sample
    /// here (`inferred`).
    fn load(&mut self, data: &WaveData) {
        let byte = data.samples[usize::from(self.position / 2)];
        let nibble = (byte >> (4 * (self.position & 1))) & 15;
        self.sample = i8::from_ne_bytes([nibble << 4]) >> 4;
        self.wait = data.duration;
    }
}

/// The state of the generator beside its registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct Sound {
    #[id(1)]
    waves: [Wave; 2],
    /// SGC, the two output levels and SGDA as they are heard: a write
    /// counts from the end of the instruction that makes it.
    #[id(2)]
    control: u8,
    #[id(3)]
    levels: [u8; 2],
    #[id(4)]
    direct: u8,
    /// The output now, 0..=[`MAX_LEVEL`].
    #[id(5)]
    output: u16,
}

impl Sound {
    /// The state after a hardware reset.
    pub const RESET: Self = Self {
        waves: [Wave::RESET; 2],
        control: 0,
        levels: [0; 2],
        direct: 0,
        output: 0,
    };
}

/// Passive snapshot of one wave channel's live playback state.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct WaveState {
    pub running: bool,
    /// Current sample index, `0..=31`.
    pub position: u8,
    /// Signed 4-bit sample value, `-8..=7`.
    pub sample: i8,
    /// Main-oscillator periods until the next sample reload.
    pub wait: u32,
}

impl Sound {
    /// The output level now, from 0 volts to the reference voltage.
    #[must_use]
    pub const fn output(&self) -> u16 {
        self.output
    }

    /// Latched `SGC` control byte active in the mixer.
    #[must_use]
    pub const fn control(&self) -> u8 {
        self.control
    }

    /// Latched 5-bit output levels of wave channels 0 and 1.
    #[must_use]
    pub const fn levels(&self) -> [u8; 2] {
        self.levels
    }

    /// Latched `SGDA` direct output register.
    #[must_use]
    pub const fn direct(&self) -> u8 {
        self.direct
    }

    /// Live playback state of wave channels 0 and 1.
    #[must_use]
    pub const fn waves(&self) -> [WaveState; 2] {
        let w0 = self.waves[0];
        let w1 = self.waves[1];
        [
            WaveState {
                running: w0.running,
                position: w0.position,
                sample: w0.sample,
                wait: w0.wait,
            },
            WaveState {
                running: w1.running,
                position: w1.position,
                sample: w1.sample,
                wait: w1.wait,
            },
        ]
    }

    /// Whether a restored state is one the hardware can be in.
    pub(crate) fn is_valid(&self) -> bool {
        self.waves.iter().all(|wave| {
            wave.position < SAMPLES && (-8..8).contains(&wave.sample) && wave.wait < 0x0fff
        }) && self.levels.iter().all(|&level| level < 32)
            && self.output == self.mix()
    }

    /// The level that the latched registers and the samples give.
    ///
    /// A sample counts 16 converter steps, attenuated by its level in
    /// 32nds. Too large a sum stops at the ends of the range, and an
    /// output that is off gives 0 volts (both `inferred`; the data sheet
    /// tells software to avoid the first and to ramp for the second).
    fn mix(&self) -> u16 {
        if self.control & MASTER == 0 {
            return 0;
        }
        if self.control & (DIRECT | CHANNELS) == DIRECT {
            return 2 * u16::from(self.direct);
        }
        let sum: i32 = self
            .waves
            .iter()
            .zip(self.levels)
            .map(|(wave, level)| i32::from(wave.sample) * i32::from(level))
            .sum();
        let level = (CENTRE + sum).clamp(0, i32::from(MAX_LEVEL));
        u16::try_from(level).unwrap_or(MAX_LEVEL)
    }

    fn emit(&mut self, at: u32, sink: &mut impl FnMut(u32, u16)) {
        let level = self.mix();
        if level != self.output {
            self.output = level;
            sink(at, level);
        }
    }

    /// Play `ticks` main-oscillator periods and give each change of the
    /// output to `sink` with its offset, in order.
    ///
    /// Called after each instruction. A register that the instruction
    /// wrote is heard at its end.
    pub(crate) fn play(
        &mut self,
        before: &[WaveData; 2],
        cells: &[u8; FILE_LEN],
        ticks: u32,
        mut sink: impl FnMut(u32, u16),
    ) {
        let mut now = 0;
        while now < ticks {
            let mut next = ticks - now;
            for (wave, data) in self.waves.iter_mut().zip(before) {
                if !wave.running {
                    continue;
                }
                if wave.wait == 0 && data.duration != 0 {
                    wave.position = (wave.position + 1) % SAMPLES;
                    wave.load(data);
                }
                if wave.wait != 0 {
                    next = next.min(wave.wait);
                }
            }
            self.emit(now, &mut sink);
            for wave in &mut self.waves {
                wave.wait = wave.wait.saturating_sub(next);
            }
            now += next;
        }
        self.latch(cells);
        self.emit(ticks, &mut sink);
    }

    /// Take the registers. A channel that comes on starts at its first
    /// sample (`inferred`).
    fn latch(&mut self, cells: &[u8; FILE_LEN]) {
        self.control = cells[CONTROL];
        self.direct = cells[DAC];
        self.levels = [cells[0x42] & 31, cells[0x44] & 31];
        for (channel, wave) in self.waves.iter_mut().enumerate() {
            let enable = MASTER | (1 << channel);
            if self.control & enable != enable {
                *wave = Wave::RESET;
            } else if !wave.running {
                wave.running = true;
                wave.load(&WaveData::read(channel, cells));
            }
        }
    }
}
