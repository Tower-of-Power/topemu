// SPDX-License-Identifier: MPL-2.0
//! The sound of a bench (ADR-0040 §2.11): every seat resampled to the device
//! rate, with a gain, a pan and a width, summed into one stereo stream.
//!
//! Presentation only. It runs after synthesis and nothing here reaches a guest.
use std::{collections::VecDeque, num::NonZeroU32};

use serde::{Deserialize, Serialize};
use top_host_api::{AudioSink, PcmBatch, Ratio};

use super::{AudioFamily, PcmQueue, StereoFrame, resampler::Resampler, volume::GainRamp};

/// Where the balance slider stands, in percent: -100 is the left seat alone,
/// 0 the left seat on the left and the right seat on the right, 100 the right
/// seat alone.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(from = "i8", into = "i8")]
pub struct Balance(i8);

impl Balance {
    pub const LEFT: Self = Self(-100);
    pub const SPLIT: Self = Self(0);
    pub const RIGHT: Self = Self(100);

    #[must_use]
    pub fn new(percent: i8) -> Self {
        Self(percent.clamp(-100, 100))
    }

    #[must_use]
    pub const fn percent(self) -> i8 {
        self.0
    }

    /// One mix per seat. The slider rules two seats. One seat plays as it is,
    /// and more than two stand side by side at full gain.
    #[must_use]
    pub fn mixes(self, seats: usize) -> Vec<SeatMix> {
        match seats {
            0 => Vec::new(),
            1 => vec![SeatMix::STEREO],
            2 => {
                let at = f64::from(self.0) / 100.0;
                [(-1.0, at), (1.0, -at)]
                    .map(|(pan, away)| SeatMix {
                        gain: 1.0 - away.max(0.0),
                        pan,
                        width: (-away).max(0.0),
                    })
                    .into()
            }
            _ => {
                let last = u32::try_from(seats - 1).unwrap_or(u32::MAX);
                (0..=last)
                    .map(|seat| SeatMix {
                        gain: 1.0,
                        pan: 2.0 * f64::from(seat) / f64::from(last) - 1.0,
                        width: 0.0,
                    })
                    .collect()
            }
        }
    }
}

impl From<i8> for Balance {
    fn from(percent: i8) -> Self {
        Self::new(percent)
    }
}

impl From<Balance> for i8 {
    fn from(balance: Balance) -> Self {
        balance.0
    }
}

/// How one seat sounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeatMix {
    /// 0 is silent, 1 is the seat's own level.
    pub gain: f64,
    /// Where the mono part stands: -1 left, 1 right.
    pub pan: f64,
    /// The share that stays stereo. The rest is downmixed to mono and panned.
    pub width: f64,
}

impl SeatMix {
    /// Unchanged.
    pub const STEREO: Self = Self {
        gain: 1.0,
        pan: 0.0,
        width: 1.0,
    };

    /// `[output][input]`, left before right.
    fn matrix(self) -> [[f64; 2]; 2] {
        // Half of the panned share comes from each input.
        let mono = (1.0 - self.width) / 2.0;
        let left = mono * f64::midpoint(1.0, -self.pan);
        let right = mono * f64::midpoint(1.0, self.pan);
        [
            [self.gain * (self.width + left), self.gain * left],
            [self.gain * right, self.gain * (self.width + right)],
        ]
    }
}

struct Lane {
    resampler: Resampler,
    queue: VecDeque<StereoFrame>,
    matrix: [[f64; 2]; 2],
    ramps: [[GainRamp; 2]; 2],
    /// Brings the machine to the common reference level.
    makeup: f64,
    /// Faded out when the queue runs dry.
    last: StereoFrame,
    held: bool,
}

impl Lane {
    fn next(&mut self) -> [f64; 2] {
        let frame = self.queue.pop_front();
        self.last = frame.unwrap_or(self.last);
        let mut out = [0.0; 2];
        for ((out, ramps), gains) in out.iter_mut().zip(&mut self.ramps).zip(self.matrix) {
            for ((ramp, gain), sample) in ramps.iter_mut().zip(gains).zip(self.last) {
                ramp.target(if frame.is_some() {
                    gain * self.makeup
                } else {
                    0.0
                });
                *out += ramp.next() * f64::from(sample);
            }
        }
        out
    }
}

pub(crate) struct Mixer {
    rate: NonZeroU32,
    lanes: Vec<Lane>,
    frames: Vec<StereoFrame>,
    out: PcmQueue,
}

impl Mixer {
    pub(crate) fn new(rate: NonZeroU32, families: &[AudioFamily], balance: Balance) -> Self {
        let ramp = rate.get().div_ceil(200);
        let lanes = families
            .iter()
            .zip(balance.mixes(families.len()))
            .map(|(family, mix)| {
                let (matrix, makeup) = (mix.matrix(), family.makeup());
                Lane {
                    resampler: Resampler::default(),
                    queue: VecDeque::new(),
                    matrix,
                    ramps: matrix.map(|row| row.map(|gain| GainRamp::new(gain * makeup, ramp))),
                    makeup,
                    last: [0; 2],
                    held: false,
                }
            })
            .collect();
        Self {
            rate,
            lanes,
            frames: Vec::new(),
            out: PcmQueue::default(),
        }
    }

    /// Takes effect over five milliseconds.
    pub(crate) fn set_balance(&mut self, balance: Balance) {
        let mixes = balance.mixes(self.lanes.len());
        for (lane, mix) in self.lanes.iter_mut().zip(mixes) {
            lane.matrix = mix.matrix();
        }
    }

    /// Nobody waits for the sound of a held seat. What it has already
    /// produced is played out.
    pub(crate) fn set_held(&mut self, seat: usize, held: bool) {
        if let Some(lane) = self.lanes.get_mut(seat) {
            lane.held = held;
        }
    }

    /// Forget all sound that was not played, at a jump of the timeline.
    pub(crate) fn flush(&mut self) {
        for lane in &mut self.lanes {
            lane.resampler = Resampler::default();
            lane.queue.clear();
            lane.last = [0; 2];
        }
    }

    pub(crate) fn push(&mut self, seat: usize, pcm: &PcmQueue) {
        let Some(lane) = self.lanes.get_mut(seat) else {
            return;
        };
        for (rate, frames) in pcm.batches() {
            lane.resampler
                .write(rate, frames, self.rate, 1.0, &mut lane.queue);
        }
    }

    /// Everything all running seats have reached, as one batch at the device
    /// rate. Seats are less than a field apart, so a seat that lags by more
    /// than a tenth of a second has no sound there and is taken as silent.
    pub(crate) fn mix(&mut self) -> &PcmQueue {
        self.out.clear();
        self.frames.clear();
        let lengths = |held| {
            self.lanes
                .iter()
                .filter(move |lane| !lane.held || held)
                .map(|lane| lane.queue.len())
        };
        let slack = usize::try_from(self.rate.get() / 10).unwrap_or(usize::MAX);
        let ahead = lengths(true).max().unwrap_or(0).saturating_sub(slack);
        let count = lengths(false).min().unwrap_or(0).max(ahead);
        for _ in 0..count {
            let mut sum = [0.0; 2];
            for lane in &mut self.lanes {
                for (sum, sample) in sum.iter_mut().zip(lane.next()) {
                    *sum += sample;
                }
            }
            self.frames.push(sum.map(to_sample));
        }
        self.out.push(PcmBatch {
            first: 0,
            rate: Ratio {
                numerator: u64::from(self.rate.get()),
                denominator: std::num::NonZeroU64::MIN,
            },
            frames: &self.frames,
        });
        &self.out
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "clamped to the sample range"
)]
pub(super) fn to_sample(value: f64) -> i16 {
    value.round().clamp(-32768.0, 32767.0) as i16
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: NonZeroU32 = NonZeroU32::new(48_000).unwrap();
    const LEFT: StereoFrame = [8000, 4000];
    const RIGHT: StereoFrame = [-2000, 6000];

    fn queue(frame: StereoFrame, count: usize) -> PcmQueue {
        let mut pcm = PcmQueue::default();
        pcm.push(PcmBatch {
            first: 0,
            rate: Ratio {
                numerator: 48_000,
                denominator: std::num::NonZeroU64::MIN,
            },
            frames: &vec![frame; count],
        });
        pcm
    }

    fn mixer(balance: Balance) -> Mixer {
        Mixer::new(RATE, &[AudioFamily::MegaDrive; 2], balance)
    }

    fn play(mixer: &mut Mixer, count: usize) -> Vec<StereoFrame> {
        mixer.push(0, &queue(LEFT, count));
        mixer.push(1, &queue(RIGHT, count));
        mixer.mix();
        mixer.frames.clone()
    }

    #[test]
    fn the_balance_isolates_splits_and_crossfades() {
        // Mono is 6000 on the left seat and 2000 on the right one.
        for (percent, expected) in [
            (-100, LEFT),
            (0, [6000, 2000]),
            (100, RIGHT),
            // Half of the left seat stays stereo, half is mono on the left,
            // and the right seat fades on its own side.
            (-50, [7000, 3000]),
            // The mirror image: half of the left seat's mono, and the right
            // seat's own left and right plus its mono.
            (50, [2000, 4000]),
        ] {
            let mut mixer = mixer(Balance::new(percent));
            let frames = play(&mut mixer, 400);
            assert_eq!(frames.len(), 399, "one frame opens the interpolation");
            assert!(
                frames.iter().all(|&frame| frame == expected),
                "{percent}: {:?}",
                frames[0]
            );
        }
        assert_eq!(Balance::new(i8::MIN), Balance::LEFT);
        assert_eq!(Balance::new(i8::MAX), Balance::RIGHT);
    }

    #[test]
    fn a_move_of_the_slider_never_steps() {
        let mut mixer = mixer(Balance::LEFT);
        let mut frames = play(&mut mixer, 400);
        for balance in [Balance::RIGHT, Balance::SPLIT, Balance::LEFT] {
            mixer.set_balance(balance);
            frames.extend(play(&mut mixer, 400));
        }
        assert_eq!(frames.last(), Some(&LEFT));
        for pair in frames.windows(2) {
            for channel in 0..2 {
                let step = i32::from(pair[1][channel]) - i32::from(pair[0][channel]);
                assert!(step.abs() <= 64, "{pair:?}");
            }
        }
    }

    #[test]
    fn a_held_seat_fades_out_and_nobody_waits_for_it() {
        let mut mixer = mixer(Balance::SPLIT);
        play(&mut mixer, 400);
        mixer.push(0, &queue(LEFT, 400));
        assert_eq!(
            mixer.mix().frames.len(),
            0,
            "the right seat is not there yet"
        );
        mixer.set_held(1, true);
        mixer.mix();
        assert_eq!(mixer.frames.len(), 400);
        assert_eq!(mixer.frames[399], [6000, 0]);
        assert!(mixer.frames.iter().all(|frame| frame[0] == 6000));
        assert!(mixer.frames.windows(2).all(|pair| pair[1][1] <= pair[0][1]));
        mixer.set_held(1, false);
        assert_eq!(*play(&mut mixer, 400).last().unwrap(), [6000, 2000]);
    }

    #[test]
    fn a_seat_without_sound_does_not_stop_the_others() {
        let mut mixer = mixer(Balance::SPLIT);
        mixer.push(0, &queue(LEFT, 4801));
        assert_eq!(mixer.mix().frames.len(), 0);
        mixer.push(0, &queue(LEFT, 800));
        assert_eq!(mixer.mix().frames.len(), 800);
    }

    #[test]
    fn more_seats_stand_side_by_side() {
        let pans = |seats| Balance::RIGHT.mixes(seats).into_iter().map(|mix| mix.pan);
        assert!(pans(3).eq([-1.0, 0.0, 1.0]));
        assert_eq!(Balance::RIGHT.mixes(1), [SeatMix::STEREO]);
    }
}
