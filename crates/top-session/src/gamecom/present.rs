// SPDX-License-Identifier: MPL-2.0
//! Picture and sound for the host (notes 1 to 3 of the session). Nothing
//! here is machine state.

use alloc::{boxed::Box, vec, vec::Vec};

use top_core::gamecom::{ROWS, Sink};
use top_host_api::{FrameRef, PixelFormat, Ratio};

use super::{PCM_RATE, TICKS_PER_SECOND, ratio};
use crate::HostedRewindPicture;

const WIDTH: usize = super::WIDTH as usize;
const HEIGHT: usize = ROWS;
/// Square pixels.
pub(super) const ASPECT: Ratio = ratio(WIDTH as u64, HEIGHT as u64);

/// The colours of the five levels of the panel. Both sets are a product
/// choice, not a measurement.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GamecomPalette {
    /// The green-grey of an unlit panel.
    #[default]
    Lcd,
    /// White to black in even steps.
    Grey,
}

impl GamecomPalette {
    const ALL: [Self; 2] = [Self::Lcd, Self::Grey];

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Lcd => "lcd",
            Self::Grey => "grey",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|palette| palette.key() == key)
    }

    /// `0RGB` words from the lightest level to the darkest.
    pub(super) const fn colours(self) -> [u32; 5] {
        match self {
            Self::Lcd => [0xc6_d0b0, 0x9e_a88d, 0x76_806a, 0x4e_5847, 0x26_3024],
            Self::Grey => [0xff_ffff, 0xbf_bfbf, 0x80_8080, 0x40_4040, 0x00_0000],
        }
    }
}

pub(super) struct Picture {
    /// Levels of the picture that is being driven.
    open: Box<[u8]>,
    /// Levels of the last complete picture.
    levels: Box<[u8]>,
    pixels: Box<[u8]>,
    palette: GamecomPalette,
    driven: bool,
}

impl Picture {
    pub(super) fn new(palette: GamecomPalette) -> Self {
        let mut picture = Self {
            open: vec![0; WIDTH * HEIGHT].into(),
            levels: vec![0; WIDTH * HEIGHT].into(),
            pixels: vec![0; WIDTH * HEIGHT * 4].into(),
            palette,
            driven: false,
        };
        picture.colour();
        picture
    }

    pub(super) const fn palette(&self) -> GamecomPalette {
        self.palette
    }

    pub(super) fn set_palette(&mut self, palette: GamecomPalette) {
        self.palette = palette;
        self.colour();
    }

    pub(super) const fn begin(&mut self) {
        self.driven = false;
    }

    /// The frame is over.
    pub(super) fn finish(&mut self) {
        if !self.driven {
            self.levels.fill(0);
        }
        self.colour();
    }

    fn colour(&mut self) {
        let colours = self.palette.colours();
        for (pixel, &level) in self.pixels.chunks_exact_mut(4).zip(&self.levels) {
            pixel.copy_from_slice(&colours[usize::from(level)].to_ne_bytes());
        }
    }

    pub(super) fn frame(&self) -> FrameRef<'_> {
        FrameRef {
            pixels: &self.pixels,
            width: super::WIDTH,
            height: super::HEIGHT,
            pitch: super::WIDTH * 4,
            format: PixelFormat::Xrgb8888,
            aspect: ASPECT,
            field: None,
        }
    }

    pub(super) fn store(&self) -> HostedRewindPicture {
        let frame = self.frame();
        HostedRewindPicture {
            width: frame.width,
            height: frame.height,
            pitch: frame.pitch,
            format: frame.format,
            aspect: frame.aspect,
            pixels: self.pixels.clone(),
        }
    }

    /// The machine is at another cut. Without a stored picture the panel
    /// shows its lightest level until the next frame.
    pub(super) fn restore(&mut self, stored: Option<&HostedRewindPicture>) {
        self.open.fill(0);
        self.levels.fill(0);
        if let Some(stored) = stored {
            // The colours name their level, in the set of that time.
            for (level, pixel) in self.levels.iter_mut().zip(stored.pixels.chunks_exact(4)) {
                *level = GamecomPalette::ALL
                    .iter()
                    .find_map(|palette| {
                        (0..)
                            .zip(palette.colours())
                            .find(|(_, colour)| colour.to_ne_bytes() == pixel)
                    })
                    .map_or(0, |(level, _)| level);
            }
        }
        self.colour();
    }
}

/// One host sample lasts 2,304 fifths of a reference tick.
const PERIOD: Ratio = ratio(TICKS_PER_SECOND, PCM_RATE.numerator);
const SAMPLE: u64 = PERIOD.numerator;
const SCALE: u64 = PERIOD.denominator.get();
/// Level units, summed over a sample, in one step of the output.
const STEP: i64 = 48;
/// The high-pass filter forgets 1/1024 of the constant part per sample.
const FORGET: u32 = 10;
const FRACTION: u32 = 16;

/// Complete samples and the phase inside the next one. Scale only the
/// remainder so even the last live cut fits in a machine word.
fn sample_position(tick: u64) -> (u64, u64) {
    let part = tick % SAMPLE * SCALE;
    (tick / SAMPLE * SCALE + part / SAMPLE, part % SAMPLE)
}

/// The 48 kHz sound of the last run.
pub(super) struct Audio {
    pub(super) frames: Vec<[i16; 2]>,
    /// Samples from power-on to the first of `frames`.
    pub(super) first: u64,
    /// The time the sum has reached, and where the run ends.
    now: u64,
    target: u64,
    level: u16,
    sum: u64,
    /// The constant part, with [`FRACTION`] bits after the point.
    constant: i64,
    /// Changes of an instruction that crossed the last target.
    late: Vec<(u64, u16)>,
}

impl Audio {
    pub(super) fn new() -> Self {
        Self {
            frames: Vec::with_capacity(600),
            first: 0,
            now: 0,
            target: 0,
            level: 0,
            sum: 0,
            constant: 0,
            late: Vec::new(),
        }
    }

    /// Starts again at another cut, with the output at `level`.
    pub(super) fn restore(&mut self, cut: u64, level: u16) {
        self.frames.clear();
        self.late.clear();
        self.now = cut;
        self.target = cut;
        self.level = level;
        let (first, phase) = sample_position(cut);
        self.sum = u64::from(level) * phase;
        self.constant = Self::output(u64::from(level) * SAMPLE) << FRACTION;
        self.first = first;
    }

    fn output(sum: u64) -> i64 {
        i64::try_from(sum).unwrap_or(i64::MAX) / STEP
    }

    pub(super) fn begin(&mut self, target: u64) {
        self.frames.clear();
        self.first = sample_position(self.now).0;
        self.target = target;
        for (tick, level) in core::mem::take(&mut self.late) {
            self.change(tick, level);
        }
    }

    fn change(&mut self, tick: u64, level: u16) {
        if tick >= self.target {
            self.late.push((tick, level));
        } else {
            self.advance(tick);
            self.level = level;
        }
    }

    pub(super) fn finish(&mut self, cut: u64) {
        self.advance(cut);
    }

    fn advance(&mut self, tick: u64) {
        let mut phase = sample_position(self.now).1;
        // Only the interval since the last change (at most one frame).
        let mut remaining = tick.saturating_sub(self.now) * SCALE;
        while remaining != 0 {
            let take = remaining.min(SAMPLE - phase);
            self.sum += u64::from(self.level) * take;
            remaining -= take;
            phase += take;
            if phase == SAMPLE {
                phase = 0;
                let value = Self::output(core::mem::take(&mut self.sum));
                self.constant += ((value << FRACTION) - self.constant) >> FORGET;
                let value = value - (self.constant >> FRACTION);
                let value =
                    i16::try_from(value).unwrap_or(if value < 0 { i16::MIN } else { i16::MAX });
                self.frames.push([value; 2]);
            }
        }
        self.now = tick.max(self.now);
    }
}

/// The receiver of one run.
pub(super) struct Output<'a> {
    pub(super) video: &'a mut Picture,
    pub(super) audio: &'a mut Audio,
}

impl Sink for Output<'_> {
    fn column(&mut self, _: u64, column: usize, levels: &[u8; ROWS]) {
        self.video.driven = true;
        for (row, &level) in levels.iter().enumerate() {
            self.video.open[row * WIDTH + column] = level;
        }
    }

    fn picture(&mut self, _: u64) {
        core::mem::swap(&mut self.video.open, &mut self.video.levels);
        self.video.open.fill(0);
    }

    fn sound(&mut self, tick: u64, level: u16) {
        self.audio.change(tick, level);
    }
}
