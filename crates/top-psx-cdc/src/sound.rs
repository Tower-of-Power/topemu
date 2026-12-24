// SPDX-License-Identifier: MPL-2.0
//! The sound of the disc on its way to the sound unit: plain sectors, and
//! compressed ones with the filter that brings them to 44.1 kHz (crate notes
//! 28 to 31).

use top_disc::mode2::{DATA_OFFSET, SECTOR_BYTES};
use top_state::{StateError, pod_enum, pod_struct};
use top_xa_adpcm::{
    Coding, GROUP_BYTES, Predictor, ReservedRange, SAMPLES_PER_UNIT, SOUND_GROUPS, decode_unit,
};

use crate::sectors::SectorMemory;

/// Stereo pairs of a plain sector.
const PAIRS: u16 = 588;
/// Samples of a compressed sector with four bits each; half with eight.
const SAMPLES: u16 = 4032;
/// Bits of the coding byte the decoder looks at (note 29).
const CODING_BITS: u8 = 0x15;
/// Output positions between two decoded pairs.
const SEVENTHS: u8 = 7;
/// Decoded pairs the filter reaches over.
const REACH: usize = 26;

/// Weights of the filter by position, 0x8000 is one. Row `n` is for a place
/// `n` sevenths after pair 12, and starts at pair 0. Rows 4 to 6 are the
/// mirror images of rows 3 to 1, one pair later. The values are those \[3]
/// gives.
const FILTER: [[i16; 25]; 4] = [
    [
        -1, 3, -2, -5, 31, -74, 179, -402, 689, -926, 1272, -1446, 31033, -1446, 1272, -926, 689,
        -402, 179, -74, 31, -5, -2, 3, -1,
    ],
    [
        -1, 3, -8, 6, 5, -27, 166, -424, 882, -1471, 2488, -4532, 29883, 3229, -615, -67, 306,
        -227, 162, -75, 60, -19, 3, 0, -2,
    ],
    [
        -1, 3, -8, 17, -16, 10, 107, -365, 848, -1571, 3021, -6016, 26516, 9036, -2680, 1024, -266,
        9, 52, -84, 65, -34, 10, -2, 0,
    ],
    [
        0, 2, -8, 16, -35, 43, 26, -235, 635, -1352, 2810, -5882, 21472, 15367, -4681, 2062, -839,
        347, -68, -23, 70, -35, 17, -5, 0,
    ],
];

/// What the sound memory holds.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Kind {
    /// Plain audio at the speed of its recording.
    #[default]
    Plain = 0,
    /// Plain audio at double speed.
    PlainDouble = 1,
    /// Compressed audio at 37.8 kHz.
    Compressed = 2,
    /// Compressed audio at 18.9 kHz.
    CompressedLow = 3,
}

pod_enum!(Kind: u8 { Plain = 0, PlainDouble = 1, Compressed = 2, CompressedLow = 3 });

/// The sector that plays, and the memory of the decoder and its filter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DiscSound {
    kind: Kind,
    /// One sample for both sides.
    mono: bool,
    /// The next pair, and the number of pairs in the sector.
    next: u16,
    end: u16,
    /// Sevenths of a decoded pair that have passed since the last one.
    phase: u8,
    /// The last decoded pairs, the oldest first.
    history: [[i16; 2]; REACH],
    /// The decoder of each side.
    predictors: [Predictor; 2],
}

pod_struct!(DiscSound {
    1 => kind: Kind, 2 => mono: bool, 3 => next: u16, 4 => end: u16, 5 => phase: u8,
    6 => history: [[i16; 2]; REACH], 7 => predictors: [Predictor; 2],
});

impl Default for DiscSound {
    fn default() -> Self {
        Self::SILENT
    }
}

impl DiscSound {
    pub(crate) const SILENT: Self = Self {
        kind: Kind::Plain,
        mono: false,
        next: 0,
        end: 0,
        phase: 0,
        history: [[0; 2]; REACH],
        predictors: [Predictor::RESET; 2],
    };

    pub(crate) fn validate(&self) -> Result<(), StateError> {
        let longest = if self.mono { SAMPLES } else { SAMPLES / 2 };
        let valid = self.end <= longest && self.next <= self.end && self.phase < SEVENTHS;
        valid.then_some(()).ok_or(StateError::InvalidScalar)
    }

    pub(crate) const fn playing(&self) -> bool {
        self.next < self.end
    }

    const fn compressed(&self) -> bool {
        matches!(self.kind, Kind::Compressed | Kind::CompressedLow)
    }

    /// Status bit 2.
    pub(crate) const fn decoder_busy(&self) -> bool {
        self.compressed() && self.playing()
    }

    /// Takes a sector of plain audio, unless one still plays.
    pub(crate) fn plain(
        &mut self,
        raw: &[u8; SECTOR_BYTES],
        double: bool,
        memory: &mut SectorMemory,
    ) {
        if self.playing() {
            return;
        }
        memory.put_sound(0, raw);
        self.kind = if double {
            Kind::PlainDouble
        } else {
            Kind::Plain
        };
        self.mono = false;
        self.next = 0;
        self.end = PAIRS;
    }

    /// Decodes a sector of compressed audio, unless one still plays.
    pub(crate) fn decode(
        &mut self,
        raw: &[u8; SECTOR_BYTES],
        coding: u8,
        memory: &mut SectorMemory,
    ) {
        if self.playing() {
            return;
        }
        let Some(coding) = Coding::from_byte(coding & CODING_BITS) else {
            return;
        };
        let mut at = 0;
        let groups = raw[DATA_OFFSET..].chunks_exact(GROUP_BYTES);
        for bytes in groups.take(SOUND_GROUPS) {
            let mut group = [0; GROUP_BYTES];
            group.copy_from_slice(bytes);
            for unit in (0..coding.width.units()).step_by(2) {
                let mut decode = |unit, side: usize| {
                    let predictor = &mut self.predictors[side];
                    decode_unit(&group, coding.width, unit, ReservedRange::Nine, predictor)
                };
                let first = decode(unit, 0);
                let second = decode(unit + 1, usize::from(coding.stereo));
                let mut samples = [0; SAMPLES_PER_UNIT * 2];
                for (index, (first, second)) in first.into_iter().zip(second).enumerate() {
                    let (a, b) = if coding.stereo {
                        (index * 2, index * 2 + 1)
                    } else {
                        (index, SAMPLES_PER_UNIT + index)
                    };
                    samples[a] = first;
                    samples[b] = second;
                }
                let mut bytes = [0; SAMPLES_PER_UNIT * 4];
                for (to, sample) in bytes.chunks_exact_mut(2).zip(samples) {
                    to.copy_from_slice(&sample.to_le_bytes());
                }
                memory.put_sound(at, &bytes);
                at += bytes.len();
            }
        }
        self.kind = if coding.low_rate {
            Kind::CompressedLow
        } else {
            Kind::Compressed
        };
        self.mono = !coding.stereo;
        self.next = 0;
        self.end = (at / if coding.stereo { 4 } else { 2 }) as u16;
    }

    /// The next pair for the sound unit, before the volumes.
    pub(crate) fn pair(&mut self, memory: &SectorMemory) -> [i16; 2] {
        if !self.playing() {
            return [0; 2];
        }
        if !self.compressed() {
            let pair = memory.pair(usize::from(self.next));
            let step = if self.kind == Kind::PlainDouble { 2 } else { 1 };
            self.next = (self.next + step).min(self.end);
            return pair;
        }
        let pair = self.filter();
        self.phase += if self.kind == Kind::CompressedLow {
            3
        } else {
            6
        };
        if self.phase >= SEVENTHS {
            self.phase -= SEVENTHS;
            let index = usize::from(self.next);
            self.history.rotate_left(1);
            self.history[REACH - 1] = if self.mono {
                [memory.sample(index); 2]
            } else {
                memory.pair(index)
            };
            self.next += 1;
        }
        pair
    }

    /// The value between the decoded pairs (note 30).
    fn filter(&self) -> [i16; 2] {
        let mut sums = [0_i32; 2];
        let mut add = |pair: &[i16; 2], weight: i16| {
            for (sum, sample) in sums.iter_mut().zip(pair) {
                *sum += i32::from(weight) * i32::from(*sample);
            }
        };
        let row = usize::from(self.phase % SEVENTHS);
        if let Some(row) = FILTER.as_slice().get(row) {
            for (pair, weight) in self.history.iter().zip(row) {
                add(pair, *weight);
            }
        } else {
            let row = &FILTER[usize::from(SEVENTHS) - row];
            for (pair, weight) in self.history[1..].iter().zip(row.iter().rev()) {
                add(pair, *weight);
            }
        }
        sums.map(|sum| (sum >> 15).clamp(-0x8000, 0x7fff) as i16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(phase: u8, history: [[i16; 2]; REACH]) -> [i16; 2] {
        DiscSound {
            phase,
            history,
            ..DiscSound::SILENT
        }
        .filter()
    }

    /// The sums of the columns of \[3], tables 3, 2, 1 and 7.
    #[test]
    fn a_constant_loses_a_tenth() {
        let sums = FILTER.map(|row| row.iter().map(|weight| i32::from(*weight)).sum::<i32>());
        assert_eq!(sums, [0x73e5, 0x741d, 0x73eb, 0x7408]);
        for phase in 0..SEVENTHS {
            let [left, right] = at(phase, [[0x4000, -0x4000]; REACH]);
            assert!((0x39f2..=0x3a0e).contains(&left), "{left}");
            assert!((-right - left).abs() <= 1);
        }
    }

    /// One loud pair comes out as the weights, and the seven places are one
    /// smooth curve: each is the mirror image of its opposite.
    #[test]
    fn one_pair_shows_the_weights() {
        let one = |phase, place: usize| {
            let mut history = [[0; 2]; REACH];
            history[place] = [i16::MIN, 0];
            i32::from(at(phase, history)[0])
        };
        assert_eq!(
            [0, 1, 2, 3].map(|phase| one(phase, 12)),
            [-31033, -29883, -26516, -21472]
        );
        assert_eq!(
            [4, 5, 6].map(|phase| one(phase, 13)),
            [-21472, -26516, -29883]
        );
        for phase in 1..SEVENTHS {
            for place in 0..REACH {
                assert_eq!(one(phase, place), one(SEVENTHS - phase, REACH - 1 - place));
            }
        }
    }
}
