// SPDX-License-Identifier: MPL-2.0
//! Observations at a field cut, before display filters, mixing or resampling.

use std::{sync::Arc, time::Duration};

use sha2::{Digest, Sha256};
use top_gfx::copy_xrgb8888;
use top_host_api::{Effect, EffectSink, FrameRef, Ratio, VideoOut};
use top_workbench::{BenchHost, HostSample, Instant, SeatIndex, SeatOutputs, SeatSink};

use super::{CompareError, Comparison, Difference};
use crate::{StereoFrame, audio::PcmQueue};

/// Visible pixels in row order, independent of the core's pitch and packing.
#[derive(Debug, Eq, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// One 0x00RRGGBB word per pixel.
    pub pixels: Vec<u32>,
    /// SHA-256 of width, height and pixel words, all big-endian.
    pub digest: [u8; 32],
}

impl Picture {
    pub(super) fn read(frame: FrameRef<'_>) -> Option<Arc<Self>> {
        let mut pixels = Vec::new();
        copy_xrgb8888(&mut pixels, frame).ok()?;
        let mut digest = Sha256::new();
        digest.update(frame.width.to_be_bytes());
        digest.update(frame.height.to_be_bytes());
        for pixel in &pixels {
            digest.update(pixel.to_be_bytes());
        }
        Some(Arc::new(Self {
            width: frame.width,
            height: frame.height,
            pixels,
            digest: digest.finalize().into(),
        }))
    }

    fn matches(&self, other: &Self, tolerance: u8) -> bool {
        if self.digest == other.digest {
            return true;
        }
        self.width == other.width
            && self.height == other.height
            && tolerance != 0
            && self.pixels.iter().zip(&other.pixels).all(|(a, b)| {
                a.to_be_bytes()
                    .into_iter()
                    .zip(b.to_be_bytes())
                    .all(|(x, y)| x.abs_diff(y) <= tolerance)
            })
    }
}

/// One point of the stereo level and timing envelope per field.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Envelope {
    pub duration: Duration,
    /// Mean absolute sample value on the left and right.
    pub level: [u16; 2],
}

impl Envelope {
    fn measure(pcm: &PcmQueue) -> Option<Self> {
        let mut nanos = 0_u128;
        let mut total = [0_u64; 2];
        let mut count = 0_u64;
        // The queue coalesces adjacent spans at the same rate. Round only
        // once per rate, independently of callback boundaries.
        for (rate, frames) in pcm.batches() {
            let ticks = frames.len() as u128 * u128::from(rate.denominator.get());
            let span = ticks
                .checked_mul(1_000_000_000)?
                .checked_div(u128::from(rate.numerator))?;
            nanos = nanos.checked_add(span)?;
            for frame in frames {
                for (sum, sample) in total.iter_mut().zip(frame) {
                    *sum += u64::from(sample.unsigned_abs());
                }
            }
            count += frames.len() as u64;
        }
        Some(Self {
            duration: Duration::from_nanos(u64::try_from(nanos).ok()?),
            level: total.map(|sum| u16::try_from(sum / count.max(1)).unwrap_or_default()),
        })
    }
}

/// One seat's retained field. A duplicate shares the preceding picture.
#[derive(Debug)]
pub struct Output {
    pub picture: Arc<Picture>,
    pub envelope: Envelope,
    pcm: PcmQueue,
}

impl Output {
    /// Original stereo frames, in order, split at changes of sample rate.
    pub fn audio(&self) -> impl Iterator<Item = (Ratio, &[StereoFrame])> {
        self.pcm.batches()
    }

    pub(super) fn compare(&self, other: &Self, rules: &Comparison) -> Option<Difference> {
        if !self.picture.matches(&other.picture, rules.pixel_tolerance) {
            return Some(Difference::Video);
        }
        let a = self.envelope;
        let b = other.envelope;
        if self.pcm.is_empty() != other.pcm.is_empty()
            || a.duration.abs_diff(b.duration) > rules.time_tolerance
            || a.level
                .into_iter()
                .zip(b.level)
                .any(|(x, y)| x.abs_diff(y) > rules.level_tolerance)
        {
            return Some(Difference::Audio);
        }
        None
    }
}

/// A single unlinked turn. The bench can sample twice in a pair when the
/// clocks differ. Both samples read the very same pad levels.
#[derive(Default)]
pub(super) struct Capture<'a> {
    pub pads: &'a [u16],
    pub previous: Option<Arc<Picture>>,
    pub picture: Option<Arc<Picture>>,
    pub pcm: PcmQueue,
    pub effects: Discard,
}

impl Capture<'_> {
    pub fn finish(self, seat: SeatIndex) -> Result<Output, CompareError> {
        Ok(Output {
            picture: self.picture.ok_or(CompareError::NoPicture(seat))?,
            envelope: Envelope::measure(&self.pcm).ok_or(CompareError::InvalidAudio(seat))?,
            pcm: self.pcm,
        })
    }
}

impl BenchHost for Capture<'_> {
    fn sample(&mut self, _: Instant, _: &[SeatIndex]) -> HostSample {
        HostSample {
            pads: self.pads.to_vec(),
            direct: Vec::new(),
        }
    }

    fn sink(&mut self, _: SeatIndex) -> &mut dyn SeatSink {
        self
    }
}

#[derive(Default)]
pub(super) struct Discard;
impl EffectSink for Discard {
    fn stage(&mut self, _: Effect) {}
}

impl SeatSink for Capture<'_> {
    fn outputs(&mut self) -> SeatOutputs<'_> {
        SeatOutputs {
            audio: &mut self.pcm,
            effects: &mut self.effects,
        }
    }

    fn video(&mut self, picture: VideoOut<'_>) {
        match picture {
            VideoOut::Duplicate => self.picture = self.previous.take(),
            VideoOut::Software(frame) => self.picture = Picture::read(frame),
            VideoOut::Hardware(_) | VideoOut::None => self.picture = None,
        }
    }

    // Only speculative cable turns can be taken back.
    fn mark(&mut self) {}
    fn take_back(&mut self) {}
}
