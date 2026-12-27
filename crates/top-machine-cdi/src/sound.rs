// SPDX-License-Identifier: MPL-2.0
//! The audio path after the CDIC (note 17 of the crate header): de-emphasis,
//! conversion to 44.1 kHz, the attenuator, and the 48 kHz grid of the host.

extern crate alloc;

use alloc::vec::Vec;

use top_audio::CdResampler;
use top_cdi::slave::ATTENUATION_SILENT;
use top_cdic::{AudioSector, MAX_FRAMES};
use top_state::{MemBlock, MemClass, MemId, Pod};
use top_time::CdiTimebase;
use top_xa_adpcm::resample::{MAX_OUTPUTS, Resampler};

use crate::board::Attenuator;

const SOURCE: u64 = CdiTimebase::AUDIO_SAMPLE;
const HOST: u64 = CdiTimebase::HOST_SAMPLE;

pub(crate) const AUDIO_PATH: [u8; 4] = [7, 0, 0, 0];
const SAMPLES: MemId = MemId {
    path: AUDIO_PATH,
    key: 1,
};
/// Two channels of 16 bits.
const PAIR: usize = 4;
/// Samples in a sector of CD audio.
const DISC_FRAMES: usize = 588;

/// Fraction bits of a gain, of a filter coefficient and of a filter's memory.
const GAIN_SHIFT: u32 = 16;
const FILTER_SHIFT: u32 = 16;
const MEMORY_SHIFT: u32 = 8;

/// 1 - 10^(-1/20), what a decibel takes away, with 32 fraction bits.
const DECIBEL: i64 = 467_073_664;

/// Gain of every attenuation step that is heard.
const GAINS: [i64; ATTENUATION_SILENT as usize] = {
    let mut gains = [0; ATTENUATION_SILENT as usize];
    let mut gain: i64 = 1 << 32;
    let mut step = 0;
    while step < gains.len() {
        gains[step] = (gain + (1 << 15)) >> (32 - GAIN_SHIFT);
        gain -= (gain * DECIBEL) >> 32;
        step += 1;
    }
    gains
};

impl Attenuator {
    /// Applies the four gains. The sums can pass 16 bits.
    pub(crate) fn apply(self, [left, right]: [i32; 2]) -> [i64; 2] {
        if self.muted {
            return [0; 2];
        }
        let [ll, lr, rr, rl] = self.steps.map(|step| {
            GAINS
                .as_slice()
                .get(usize::from(step))
                .copied()
                .unwrap_or(0)
        });
        let (left, right) = (i64::from(left), i64::from(right));
        [left * ll + right * rl, left * lr + right * rr]
            .map(|sum| (sum + (1 << (GAIN_SHIFT - 1))) >> GAIN_SHIFT)
    }
}

/// The 50/15 µs de-emphasis at one sample rate, by the bilinear transform.
pub(crate) struct Deemphasis {
    /// Gains of the sample, of the one before it, and of the result before.
    now: i64,
    before: i64,
    fed_back: i64,
}

impl Deemphasis {
    pub(crate) const DISC: Self = Self::at(44_100);
    const HIGH: Self = Self::at(37_800);
    const LOW: Self = Self::at(18_900);

    const fn at(hz: i64) -> Self {
        // Twice the rate times 15 µs and 50 µs, in millionths.
        let (zero, pole) = (30 * hz, 100 * hz);
        let whole = 1_000_000 + pole;
        let now = ((1_000_000 + zero) << FILTER_SHIFT) / whole;
        let before = ((1_000_000 - zero) << FILTER_SHIFT) / whole;
        Self {
            now,
            before,
            // A constant passes unchanged.
            fed_back: (1 << FILTER_SHIFT) - now - before,
        }
    }
}

/// Memory of the filter of one channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct FilterMemory {
    #[id(1)]
    sample: i16,
    /// The last result, with [`MEMORY_SHIFT`] fraction bits.
    #[id(2)]
    result: i32,
}

impl FilterMemory {
    /// After a long silence.
    pub(crate) const SILENT: Self = Self {
        sample: 0,
        result: 0,
    };

    /// With no filter the memory follows the samples, so that turning it on
    /// makes no click.
    pub(crate) fn step(&mut self, sample: i16, filter: Option<&Deemphasis>) -> i16 {
        let raised = |sample| i64::from(sample) << MEMORY_SHIFT;
        let result = filter.map_or(raised(sample), |filter| {
            let sum = filter.now * raised(sample)
                + filter.before * raised(self.sample)
                + filter.fed_back * i64::from(self.result);
            (sum + (1 << (FILTER_SHIFT - 1))) >> FILTER_SHIFT
        });
        *self = Self {
            sample,
            // The answer to one sample is never negative and adds up to
            // one, so the result stays in the range of the samples.
            result: i32::try_from(result).unwrap_or_default(),
        };
        clamp((result + (1 << (MEMORY_SHIFT - 1))) >> MEMORY_SHIFT)
    }
}

fn clamp(value: i64) -> i16 {
    i16::try_from(value.clamp(i16::MIN.into(), i16::MAX.into())).unwrap_or_default()
}

/// What the path remembers beside the samples of the sector that plays.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct SoundState {
    #[id(1)]
    pub(crate) attenuator: Attenuator,
    /// Pairs of the sector that plays, and how many of them are gone.
    #[id(2)]
    pub(crate) frames: u16,
    #[id(3)]
    pub(crate) played: u16,
    /// They are CD audio at 44.1 kHz. Otherwise they are ADPCM.
    #[id(4)]
    pub(crate) disc: bool,
    #[id(5)]
    low_rate: bool,
    #[id(6)]
    pub(crate) emphasis: bool,
    #[id(7)]
    filters: [FilterMemory; 2],
    #[id(8)]
    adpcm: Resampler,
    /// Results of the last ADPCM pair that are still to come.
    #[id(9)]
    ready: [[i32; 2]; MAX_OUTPUTS],
    #[id(10)]
    pub(crate) waiting: u8,
    #[id(11)]
    output: CdResampler,
    /// Samples of the 44.1 kHz grid and of the host's grid that are made.
    #[id(12)]
    pub(crate) source: u64,
    #[id(13)]
    pub(crate) next: u64,
}

impl SoundState {
    const POWER_ON: Self = Self {
        attenuator: Attenuator::RESET,
        frames: 0,
        played: 0,
        disc: false,
        low_rate: false,
        emphasis: false,
        filters: [FilterMemory::SILENT; 2],
        adpcm: Resampler::SILENT,
        ready: [[0; 2]; MAX_OUTPUTS],
        waiting: 0,
        output: CdResampler::SILENT,
        source: 0,
        next: 0,
    };

    /// Whether every sample before an exclusive cut is made, and no other.
    pub(crate) const fn is_valid(&self, cut: u64) -> bool {
        self.frames as usize <= MAX_FRAMES
            && self.played <= self.frames
            && self.waiting as usize <= MAX_OUTPUTS
            && self.adpcm.valid()
            && self.output.valid()
            && self.source == cut.div_ceil(SOURCE)
            && self.next == cut.div_ceil(HOST)
    }
}

pub(crate) struct Sound {
    pub(crate) state: SoundState,
    /// The pairs of the sector that plays, low byte first.
    pub(crate) samples: MemBlock,
    /// Finished samples that the host has not taken. Not part of the state:
    /// a run hands them out before it ends.
    pub(crate) made: Vec<[i16; 2]>,
}

impl Sound {
    pub(crate) fn new() -> Self {
        Self {
            state: SoundState::POWER_ON,
            samples: MemBlock::new(SAMPLES, MemClass::Volatile, MAX_FRAMES * PAIR),
            made: Vec::new(),
        }
    }

    /// The reset line. The sector stops, and what the converters still hold
    /// is heard.
    pub(crate) const fn reset(&mut self) {
        self.state.attenuator = Attenuator::RESET;
        self.state.frames = 0;
        self.state.played = 0;
    }

    fn start(&mut self, pairs: &[[i16; 2]]) {
        let mut bytes = [0; MAX_FRAMES * PAIR];
        for (cell, [left, right]) in bytes.chunks_exact_mut(PAIR).zip(pairs) {
            let ([a, b], [c, d]) = (left.to_le_bytes(), right.to_le_bytes());
            cell.copy_from_slice(&[a, b, c, d]);
        }
        let stored = self.samples.write(0, &bytes[..pairs.len() * PAIR]);
        debug_assert!(stored);
        self.state.frames = u16::try_from(pairs.len()).unwrap_or(0);
        self.state.played = 0;
    }

    /// An ADPCM sector starts to play, in place of what still does.
    pub(crate) fn start_adpcm(&mut self, audio: AudioSector, pairs: &[[i16; 2]]) {
        if audio.first_in_map {
            self.state.filters = [FilterMemory::SILENT; 2];
        }
        self.start(pairs);
        self.state.disc = false;
        self.state.low_rate = audio.coding.low_rate;
        self.state.emphasis = audio.coding.emphasis;
    }

    /// A sector of CD audio, in words with the high byte first, starts to
    /// play.
    pub(crate) fn start_disc(&mut self, raw: &[u8; DISC_FRAMES * PAIR], emphasis: bool) {
        let mut pairs = [[0; 2]; DISC_FRAMES];
        for (pair, cell) in pairs.iter_mut().zip(raw.chunks_exact(PAIR)) {
            *pair = [
                i16::from_be_bytes([cell[0], cell[1]]),
                i16::from_be_bytes([cell[2], cell[3]]),
            ];
        }
        self.start(&pairs);
        self.state.disc = true;
        self.state.emphasis = emphasis;
    }

    /// The next pair of the sector that plays, after the de-emphasis if it
    /// asks for it. Silence after its end.
    fn take(&mut self) -> [i16; 2] {
        let state = &mut self.state;
        let mut pair = [0; 2];
        let mut filter = None;
        if state.played < state.frames {
            let at = usize::from(state.played) * PAIR;
            if let &[a, b, c, d] = &self.samples.bytes()[at..at + PAIR] {
                pair = [i16::from_le_bytes([a, b]), i16::from_le_bytes([c, d])];
            }
            state.played += 1;
            filter = state
                .emphasis
                .then_some(match (state.disc, state.low_rate) {
                    (true, _) => &Deemphasis::DISC,
                    (_, false) => &Deemphasis::HIGH,
                    (_, true) => &Deemphasis::LOW,
                });
        }
        let [left, right] = &mut state.filters;
        [left.step(pair[0], filter), right.step(pair[1], filter)]
    }

    /// One sample of the 44.1 kHz grid.
    fn step(&mut self) {
        let playing = self.state.played < self.state.frames;
        let disc = if playing && self.state.disc {
            self.take()
        } else {
            [0; 2]
        };
        if self.state.waiting == 0 {
            // While a disc plays, the converter still gives the end of the
            // ADPCM sound before it, which is mixed in. To cut it off would
            // make a click.
            let (pair, low_rate) = if playing && self.state.disc {
                ([0; 2], false)
            } else {
                (self.take(), playing && self.state.low_rate)
            };
            let outputs = self.state.adpcm.push(pair, low_rate);
            let outputs = outputs.as_slice();
            self.state.ready[..outputs.len()].copy_from_slice(outputs);
            self.state.waiting = u8::try_from(outputs.len()).unwrap_or_default();
        }
        let state = &mut self.state;
        let mut sum = disc.map(i32::from);
        if state.waiting != 0 {
            for (side, adpcm) in sum.iter_mut().zip(state.ready[0]) {
                *side += adpcm;
            }
            // Used up results are cleared, so that equal states are equal.
            state.ready[0] = [0; 2];
            state.ready.rotate_left(1);
            state.waiting -= 1;
        }
        state.output.push(state.attenuator.apply(sum).map(clamp));
    }

    /// Makes the samples before `at`. A source sample comes before a sample
    /// of the host on the same tick.
    pub(crate) fn advance(&mut self, at: u64) {
        loop {
            let source = self.state.source * SOURCE;
            let host = self.state.next * HOST;
            if source.min(host) >= at {
                return;
            }
            if source <= host {
                self.step();
                self.state.source += 1;
            } else {
                let pair = self.state.output.pull();
                self.made.push(pair.map(|side| clamp(side.into())));
                self.state.next += 1;
            }
        }
    }
}
