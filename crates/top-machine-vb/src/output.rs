// SPDX-License-Identifier: MPL-2.0
//! Picture and sound output on the kernel (behaviours 8 and 9 of the crate
//! header).

use top_audio::RATE;
use top_bus::av::{
    Aperture, Field, FieldInfo, FrameSink, Parity, PcmBatch, PixelCode, SourceId, Span,
    VideoStandard, ViewId, ViewWriter,
};
use top_core::System;
use top_state::{MemBlock, MemClass, pod_struct};
use top_time::Time;
use top_vip::{COLUMN_PIXEL_BYTES, Column, ColumnEntry, FRAME_CLOCKS, HEIGHT, WIDTH};

use crate::{
    bus::PICTURE,
    machine::Output,
    run::{CLOCK, VirtualBoy, valid_cut},
};

const SOURCE: SourceId = SourceId::VbVip;

/// Bytes kept of a lit column: its pixels, its column table entry, the three
/// brightness registers and `REST`.
const COLUMN_BYTES: usize = 64;
const PICTURE_BYTES: usize = WIDTH as usize * COLUMN_BYTES;
static DARK: [u8; PICTURE_BYTES] = [0; PICTURE_BYTES];

/// The columns lit so far in the window of one eye. It is dark outside the
/// windows, and a column that was never lit stays dark.
pub(crate) struct Picture(MemBlock);

impl Picture {
    pub(crate) fn new() -> Self {
        Self(MemBlock::new(PICTURE, MemClass::Volatile, PICTURE_BYTES))
    }

    pub(crate) const fn memory(&self) -> &MemBlock {
        &self.0
    }

    pub(crate) const fn memory_mut(&mut self) -> &mut MemBlock {
        &mut self.0
    }

    pub(crate) fn store(&mut self, column: &Column) {
        let mut bytes = [0; COLUMN_BYTES];
        let (pixels, light) = bytes.split_at_mut(COLUMN_PIXEL_BYTES);
        pixels.copy_from_slice(&column.pixels);
        light[..2].copy_from_slice(&column.entry.0.to_le_bytes());
        light[2..5].copy_from_slice(&column.brightness);
        light[5] = column.rest;
        let stored = self.0.write(usize::from(column.x) * COLUMN_BYTES, &bytes);
        debug_assert!(stored);
    }

    pub(crate) fn clear(&mut self) {
        let stored = self.0.write(0, &DARK);
        debug_assert!(stored);
    }
}

/// The picture of one eye at the end of its window.
pub struct Eye<'a> {
    /// Processor clock at which the window ends.
    pub clock: u64,
    pub right: bool,
    picture: &'a Picture,
}

impl<'a> Eye<'a> {
    pub(crate) const fn new(clock: u64, right: bool, picture: &'a Picture) -> Self {
        Self {
            clock,
            right,
            picture,
        }
    }

    /// Hands out the rows, top first: lit time of each dot in units of 5 ns.
    pub fn rows(&self, mut emit: impl FnMut(u16, &[u16; WIDTH as usize])) {
        let bytes = self.picture.0.bytes();
        let mut levels = [[0; 4]; WIDTH as usize];
        for ((x, levels), bytes) in (0..).zip(&mut levels).zip(bytes.chunks_exact(COLUMN_BYTES)) {
            let (_, light) = bytes.split_at(COLUMN_PIXEL_BYTES);
            *levels = Column {
                right: self.right,
                x,
                pixels: [0; COLUMN_PIXEL_BYTES],
                brightness: [light[2], light[3], light[4]],
                rest: light[5],
                entry: ColumnEntry(u16::from_le_bytes([light[0], light[1]])),
            }
            .levels();
        }
        let mut row = [0; WIDTH as usize];
        for y in 0..HEIGHT {
            let (byte, shift) = (usize::from(y / 4), y % 4 * 2);
            for ((dot, levels), column) in row
                .iter_mut()
                .zip(&levels)
                .zip(bytes.chunks_exact(COLUMN_BYTES))
            {
                *dot = levels[usize::from((column[byte] >> shift) & 3)];
            }
            emit(y, &row);
        }
    }
}

/// Thirds of a processor clock in one frame of 48 kHz sound.
const FRAME_PARTS: u64 = 1_250;
const CLOCK_PARTS: u64 = 3;

/// Largest level of the converter (`top_vsu`, behaviour 8).
const LEVEL_MAX: u16 = 685;

/// Host units of one step of the converter. The largest swing after the
/// filter is 21,920 of 32,767 (project choice, U-4132).
const STEP: i64 = 32;

/// Fraction bits below one [`FRAME_PARTS`]th of a level in the filter.
const FRACTION: u32 = 16;
/// One step of the converter for a whole frame, in the unit of the filter.
const UNIT: i64 = 1_250 << FRACTION;

/// What the capacitor of the output stage follows in one 48 kHz frame, in
/// units of 2^-32: `1 - exp(-1 / (48,000 * 0.022 s))` for 100 ohm and
/// 220 microfarad.
const FOLLOW: i64 = 4_065_279;

/// Revision of the sound projection: the grid, the filter and [`STEP`].
pub(crate) const SOUND_REVISION: u16 = 1;

/// The converter level on the 48 kHz grid, through the output capacitor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sound {
    /// The last native sample, left and right.
    held: [u16; 2],
    /// Level times thirds of a clock in the open frame.
    area: [u32; 2],
    /// Charge of the capacitor, in the unit of `area` with [`FRACTION`] more
    /// bits.
    charge: [i64; 2],
}

pod_struct!(Sound {
    1 => held: [u16; 2],
    2 => area: [u32; 2],
    3 => charge: [i64; 2],
});

impl Sound {
    /// Silence with an empty capacitor.
    pub(crate) const COLD: Self = Self {
        held: [0; 2],
        area: [0; 2],
        charge: [0; 2],
    };

    #[cfg(test)]
    pub(crate) const fn with_area(area: u32) -> Self {
        Self {
            area: [area; 2],
            ..Self::COLD
        }
    }

    /// The converter drives a new level from now on.
    pub(crate) const fn set(&mut self, sides: [u16; 2]) {
        self.held = sides;
    }

    /// Accounts the clock that starts at `clock`. Returns the frame that
    /// ends in it.
    pub(crate) fn advance(&mut self, clock: u64) -> Option<(u64, [i16; 2])> {
        let at = clock * CLOCK_PARTS;
        let left = FRAME_PARTS - at % FRAME_PARTS;
        if left > CLOCK_PARTS {
            self.fill(CLOCK_PARTS);
            return None;
        }
        self.fill(left);
        let frame = self.close();
        self.fill(CLOCK_PARTS - left);
        Some((at / FRAME_PARTS, frame))
    }

    fn fill(&mut self, parts: u64) {
        let parts = u32::try_from(parts).unwrap_or(0);
        for (area, held) in self.area.iter_mut().zip(self.held) {
            *area += u32::from(held) * parts;
        }
    }

    fn close(&mut self) -> [i16; 2] {
        let mut frame = [0; 2];
        for ((out, area), charge) in frame.iter_mut().zip(&mut self.area).zip(&mut self.charge) {
            let output = (i64::from(core::mem::take(area)) << FRACTION) - *charge;
            *charge += (output * FOLLOW) >> 32;
            let rounded = (output * STEP + UNIT / 2).div_euclid(UNIT);
            *out = i16::try_from(rounded).unwrap_or(if rounded < 0 { i16::MIN } else { i16::MAX });
        }
        frame
    }

    /// Whether the path can be in this state at a clock.
    pub(crate) fn valid(&self, clock: u64) -> bool {
        let parts = clock * CLOCK_PARTS % FRAME_PARTS;
        let full = i64::from(LEVEL_MAX) * UNIT;
        self.held.iter().all(|&held| held <= LEVEL_MAX)
            && self
                .area
                .iter()
                .all(|&area| u64::from(area) <= u64::from(LEVEL_MAX) * parts)
            && self.charge.iter().all(|charge| (0..=full).contains(charge))
    }
}

/// Index of the frame of 48 kHz sound that is open at a clock.
pub(crate) const fn sound_index(clock: u64) -> u64 {
    clock * CLOCK_PARTS / FRAME_PARTS
}

/// Turns the output of one run into kernel spans and batches. It is not
/// machine state: a run delivers everything before it returns.
pub(crate) struct Batches<'a, S: FrameSink> {
    sink: &'a mut S,
    pcm: [[i16; 2]; 128],
    frames: usize,
    first: u64,
}

impl<'a, S: FrameSink> Batches<'a, S> {
    pub(crate) const fn new(sink: &'a mut S) -> Self {
        Self {
            sink,
            pcm: [[0; 2]; 128],
            frames: 0,
            first: 0,
        }
    }

    pub(crate) fn finish(&mut self) {
        if self.frames != 0 {
            self.sink.pcm(PcmBatch {
                first: self.first,
                rate: RATE,
                frames: &self.pcm[..self.frames],
            });
            self.frames = 0;
        }
    }
}

impl<S: FrameSink> Output for Batches<'_, S> {
    fn eye(&mut self, eye: &Eye<'_>) {
        if !self.sink.wants_pixels() {
            return;
        }
        let view = if eye.right {
            ViewId::RIGHT
        } else {
            ViewId::LEFT
        };
        let origin = eye.clock * CLOCK;
        eye.rows(|raster, row| {
            let codes = row.map(|light| PixelCode::light(SOURCE, Some(u32::from(light))));
            let span = Span {
                raster,
                start: origin,
                period: 1,
            };
            self.sink.view_span(view, origin, span, &codes);
        });
    }

    fn frame(&mut self, index: u64, frame: [i16; 2]) {
        if self.frames == 0 {
            self.first = index;
        }
        self.pcm[self.frames] = frame;
        self.frames += 1;
        if self.frames == self.pcm.len() {
            self.finish();
        }
    }
}

/// The interval from a cut to the next display frame (behaviour 8).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameTarget {
    /// Exclusive cut at which the frame is complete.
    pub target: Time,
    start: u64,
    index: u64,
    /// The interval starts with a display frame.
    aligned: bool,
}

pub(crate) fn frame_target(system: &System<VirtualBoy>) -> Option<FrameTarget> {
    let clock = system.machine().clock();
    let index = clock / u64::from(FRAME_CLOCKS);
    let target = Time::pcfx((index + 1) * u64::from(FRAME_CLOCKS) * CLOCK);
    valid_cut(target).then_some(FrameTarget {
        target,
        start: clock * CLOCK,
        index,
        aligned: clock % u64::from(FRAME_CLOCKS) == 0,
    })
}

/// The left and the right view, or `None` away from the target.
pub(crate) fn finish_frame<'a>(
    system: &System<VirtualBoy>,
    frame: FrameTarget,
    writer: ViewWriter<'a, 2>,
) -> Option<[Field<'a>; 2]> {
    if system.cut() != frame.target {
        return None;
    }
    let mut views = writer.finish(
        FieldInfo {
            index: frame.index,
            complete: frame.aligned,
            aperture: Aperture::FullRaster,
            // Neither standard applies. This one has the frame rate.
            standard: VideoStandard::Pal,
            start: frame.start,
            end: frame.target.edge,
            parity: Parity::Progressive,
            aligned: frame.aligned,
            // The rows are snapshots, so no cut is inside one.
            start_cut: None,
        },
        SOURCE,
    );
    let whole = views.iter().all(view_is_whole);
    for view in &mut views {
        view.info.complete &= whole;
    }
    Some(views)
}

/// Whether every row is there once, in order and in one piece.
fn view_is_whole(view: &Field<'_>) -> bool {
    view.lines.len() == usize::from(HEIGHT)
        && (0..).zip(view.lines).all(|(raster, line)| {
            line.raster == raster
                && line.span_count == 1
                && view
                    .spans
                    .get(line.first_span as usize)
                    .is_some_and(|span| (span.start, span.period, span.count) == (0, 1, WIDTH))
        })
}

#[cfg(test)]
#[path = "output_tests.rs"]
mod tests;
