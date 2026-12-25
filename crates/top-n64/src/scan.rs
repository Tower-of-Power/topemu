// SPDX-License-Identifier: MPL-2.0
//! Pixel path of the video interface: from the frame buffer in main memory
//! to the colours that the interface sends to the video DAC.
//!
//! # Overview
//!
//! The machine calls [`Scan::line`] at the start of each line. The result is
//! one colour for each dot of the line, 8 bits per channel, as the interface
//! sends it. Dot 0 is the start of the horizontal sync. A dot takes four
//! periods of the video clock. The interface has no scaling to a fixed
//! picture: the guest chooses the active area with the two video registers.
//!
//! # Behaviour
//!
//! 1. The active lines are those between the two halves of the vertical
//!    video register, which counts half-lines and is latched for each field.
//!    The first 8 dots of the active area and the last 7 are black
//!    (`doc-verified` \[3] that some are; the counts are `reference`). A label
//!    `reference` is \[14] in this module.
//! 2. The position in the frame buffer is a 2.10 number in both directions.
//!    The vertical one starts with its offset and grows by the scale after
//!    each active line. It does not start again when a register changes
//!    (`doc-verified` \[3]).
//! 3. A pixel has 5 or 8 bits for each channel and a coverage of 3 bits. In
//!    the 16-bit format the coverage is the low bit of the halfword and its
//!    two ninth bits; in the 32-bit format it is the top of the last byte.
//!    The two modes without anti-aliasing take every pixel as covered
//!    (`reference`).
//! 4. Anti-aliasing changes a pixel that is not fully covered. Of itself,
//!    twice, and of the fully covered ones among six neighbours it takes the
//!    second lowest and the second highest value. It adds what they are above
//!    the pixel, weighted with the coverage that is missing (`reference`).
//! 5. The de-dither filter changes a pixel that is fully covered. For each of
//!    the eight neighbours the pixel goes one step towards it, comparing the
//!    upper five bits (`reference`).
//! 6. The divot filter takes the median of three pixels in a row, for each
//!    channel, if one of them is not fully covered (`doc-verified` \[3]).
//! 7. The scaler mixes two pixels of two rows with weights of 5 bits, first
//!    down and then across. The replicate mode takes the first pixel
//!    (`reference`).
//! 8. When a row is shown for more than one line, the line before the next
//!    row appears has not all rows that filters 4 and 5 need for the lower of
//!    its two rows: they use the row itself instead of the one below
//!    (`reference`).
//! 9. Gamma is twice the integer square root of the value times 64. Its
//!    dither puts noise in the six bits below the value first. Dither without
//!    gamma adds noise to the lowest bit (`reference`). The generator of the
//!    noise is not known (U-5170).
//! 10. In replicate mode with a scale of 0.5 or less and an active area that
//!     starts early, the interface repeats the first pixels of the row, with
//!     garbage after each copy (`doc-verified` \[3] for 16 bits, 64 pixels
//!     and a start before dot 128; `reference` for 32 bits, 32 pixels and a
//!     start before dot 64). The garbage is black here.
//!
//! The memory is read at the start of the line, a choice of this model. With
//! interlaced output both fields use the same line numbers for the active
//! area (U-5162). The wrong pictures of scales above the documented range are
//! U-5155.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "channels are 8 bits, and the mixes stay between two channels"
)]

use top_rdp::Dram;
use top_state::pod_struct;

use crate::vi::{Register, Vi, ctrl};

/// Dots of the longest line.
pub const DOTS: usize = 1024;

/// Black dots at the start of the active area (rule 1).
const LEFT_BLANK: u32 = 8;
/// Black dots at its end.
const RIGHT_BLANK: u32 = 7;

/// Columns of the frame buffer that a line can reach, with the neighbours: a
/// step is less than four pixels, and at most 1008 dots are not blank.
const COLUMNS: usize = 4096;

/// Pixels in a [`Plane`]: the columns of a line that shows at most one pixel
/// for each dot, and [`MARGIN`] more on each side.
const WIDE: usize = 1024;
/// How far to the side the filters look.
const MARGIN: usize = 2;

/// Full coverage.
const FULL: u8 = 7;

/// A pixel of the frame buffer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Pixel {
    colour: [u8; 3],
    coverage: u8,
}

/// State of the pixel path between two lines.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Scan {
    /// Vertical position in the frame buffer, with 10 fraction bits.
    pub position: u32,
    /// Bit 1: the next line shows the same row as this one. Bit 0: this line
    /// is the last of several with one row (rule 8).
    pub repeats: u8,
    pub noise: u32,
}

impl Default for Scan {
    fn default() -> Self {
        Self::blank()
    }
}

impl Scan {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            position: 0,
            repeats: 0,
            noise: 0,
        }
    }
}

/// A piece of a row of the frame buffer, channel by channel. The filters read
/// up to ten pixels for each one that they make, so a line decodes its rows
/// once and then works on these.
#[derive(Clone, Copy)]
struct Plane {
    colour: [[u8; WIDE]; 3],
    coverage: [u8; WIDE],
}

impl Plane {
    const BLANK: Self = Self {
        colour: [[0; WIDE]; 3],
        coverage: [0; WIDE],
    };

    fn pixel(&self, at: usize) -> Pixel {
        Pixel {
            colour: [self.colour[0][at], self.colour[1][at], self.colour[2][at]],
            coverage: self.coverage[at],
        }
    }
}

/// The frame buffer as one line sees it.
struct Source<'a, M> {
    memory: &'a mut M,
    origin: u32,
    width: u32,
    control: u32,
}

impl<M: Dram> Source<'_, M> {
    const fn has(&self, bit: u32) -> bool {
        self.control & bit != 0
    }

    const fn deep(&self) -> bool {
        self.control & ctrl::TYPE == ctrl::TYPE_32
    }

    /// The pixel at an index from the origin (rule 3).
    fn pixel(&mut self, index: u32) -> Pixel {
        if self.deep() {
            let address = self.origin.wrapping_add(index << 2) & 0x00ff_fffc;
            let (high, _) = self.memory.read_half(address);
            let (low, _) = self.memory.read_half(address | 2);
            let [red, green] = high.to_be_bytes();
            let [blue, last] = low.to_be_bytes();
            Pixel {
                colour: [red, green, blue],
                coverage: last >> 5,
            }
        } else {
            let address = self.origin.wrapping_add(index << 1) & 0x00ff_fffe;
            let (value, ninth) = self.memory.read_half(address);
            Pixel {
                colour: [11, 6, 1].map(|shift| ((value >> shift & 0x1f) << 3) as u8),
                coverage: ((value & 1) << 2) as u8 | ninth & 3,
            }
        }
    }

    /// The pixel at an index after filters 4 and 5. `below` is the distance
    /// to the row below, zero under rule 8.
    fn filtered(&mut self, index: u32, below: u32) -> Pixel {
        let mut pixel = self.pixel(index);
        if self.control & ctrl::AA_MODE > 1 << ctrl::AA_MODE_SHIFT {
            pixel.coverage = FULL;
        }
        if pixel.coverage != FULL {
            self.smooth(&mut pixel, index, below);
        } else if self.has(ctrl::DEDITHER) {
            self.restore(&mut pixel, index, below);
        }
        pixel
    }

    /// Rule 4.
    fn smooth(&mut self, pixel: &mut Pixel, index: u32, below: u32) {
        let above = index.wrapping_sub(self.width);
        // Under rule 8 the two pixels below are the two at the sides again.
        let side = if below == 0 { 2 } else { 1 };
        let under = index.wrapping_add(below);
        let neighbours = [
            above.wrapping_sub(1),
            above.wrapping_add(1),
            index.wrapping_sub(2),
            index.wrapping_add(2),
            under.wrapping_sub(side),
            under.wrapping_add(side),
        ]
        .map(|at| self.pixel(at));
        smooth(pixel, &neighbours);
    }

    /// Rule 5.
    fn restore(&mut self, pixel: &mut Pixel, index: u32, below: u32) {
        let above = index.wrapping_sub(self.width);
        let under = index.wrapping_add(below);
        let own = pixel.colour;
        for at in [
            above.wrapping_sub(1),
            above,
            above.wrapping_add(1),
            index.wrapping_sub(1),
            index.wrapping_add(1),
            under.wrapping_sub(1),
            // Under rule 8 this is the pixel itself, which changes nothing.
            under,
            under.wrapping_add(1),
        ] {
            let other = self.pixel(at).colour;
            for ((value, own), other) in pixel.colour.iter_mut().zip(own).zip(other) {
                let step = (other >> 3).cmp(&(own >> 3)) as i8;
                *value = value.wrapping_add_signed(step);
            }
        }
    }

    /// Decodes pixels in a row from an index on. Returns whether the memory has a fast way for all of it.
    fn decode(&mut self, start: u32, length: usize, plane: &mut Plane) -> bool {
        let mut halves = [(0, 0); 2 * WIDE];
        let [red, green, blue] = &mut plane.colour;
        let colours = red.iter_mut().zip(green).zip(blue).zip(&mut plane.coverage);
        if self.deep() {
            let address = self.origin.wrapping_add(start << 2) & 0x00ff_fffc;
            let halves = &mut halves[..2 * length];
            if !self.memory.read_halves(address, halves) {
                return false;
            }
            for ((((red, green), blue), coverage), pair) in colours.zip(halves.chunks_exact(2)) {
                [*red, *green] = pair[0].0.to_be_bytes();
                let last;
                [*blue, last] = pair[1].0.to_be_bytes();
                *coverage = last >> 5;
            }
        } else {
            let address = self.origin.wrapping_add(start << 1) & 0x00ff_fffe;
            let halves = &mut halves[..length];
            if !self.memory.read_halves(address, halves) {
                return false;
            }
            for ((((red, green), blue), coverage), &mut (value, ninth)) in colours.zip(halves) {
                *red = (value >> 8 & 0xf8) as u8;
                *green = (value >> 3 & 0xf8) as u8;
                *blue = (value << 2 & 0xf8) as u8;
                *coverage = (value << 2 & 4) as u8 | ninth & 3;
            }
        }
        true
    }

    /// Does what two calls of [`Source::row`] do, for `row` and the one below
    /// it, on decoded rows. `lower` is empty if nobody needs it, and `below`
    /// is for that row. Returns whether it could.
    fn rows(
        &mut self,
        row: u32,
        below: u32,
        first: u32,
        upper: &mut [Pixel],
        lower: &mut [Pixel],
    ) -> bool {
        let length = upper.len() + 2 * MARGIN;
        if length > WIDE {
            return false;
        }
        let mut planes = [Plane::BLANK; 4];
        let count = if lower.is_empty() || below == 0 { 3 } else { 4 };
        let corner = self
            .width
            .wrapping_mul(row.wrapping_sub(1))
            .wrapping_add(first)
            .wrapping_sub(1 + MARGIN as u32);
        for (number, plane) in (0..).zip(&mut planes[..count]) {
            let start = corner.wrapping_add(self.width.wrapping_mul(number));
            if !self.decode(start, length, plane) {
                return false;
            }
        }
        let [a, b, c, d] = &planes;
        self.filter([a, b, c], false, upper);
        if !lower.is_empty() {
            self.filter([b, c, if below == 0 { c } else { d }], below == 0, lower);
        }
        true
    }

    /// Filters a decoded row between its neighbours. `last` is rule 8.
    fn filter(&self, [above, own, under]: [&Plane; 3], last: bool, pixels: &mut [Pixel]) {
        let length = pixels.len();
        let mut colour = [[0; WIDE]; 3];
        let covered = self.control & ctrl::AA_MODE > 1 << ctrl::AA_MODE_SHIFT;
        for (channel, colour) in colour.iter_mut().enumerate() {
            let colour = &mut colour[..length];
            colour.copy_from_slice(&own.colour[channel][MARGIN..][..length]);
            if self.has(ctrl::DEDITHER) {
                let rows = [above, own, under].map(|plane| &plane.colour[channel][..]);
                restore(rows, colour);
            }
        }
        // Under rule 8 the two pixels below are the two at the sides again.
        let side = if last { 2 } else { 1 };
        for (column, pixel) in pixels.iter_mut().enumerate() {
            let at = column + MARGIN;
            let coverage = own.coverage[at];
            if covered || coverage == FULL {
                *pixel = Pixel {
                    colour: [colour[0][column], colour[1][column], colour[2][column]],
                    coverage: FULL,
                };
            } else {
                *pixel = own.pixel(at);
                let neighbours = [
                    above.pixel(at - 1),
                    above.pixel(at + 1),
                    own.pixel(at - 2),
                    own.pixel(at + 2),
                    under.pixel(at - side),
                    under.pixel(at + side),
                ];
                smooth(pixel, &neighbours);
            }
        }
        if self.has(ctrl::DIVOT) {
            divot(pixels);
        }
    }

    /// Filters the columns `first..first + pixels.len()` of a row, where
    /// column 0 is the pixel before the row.
    fn row(&mut self, row: u32, below: u32, first: u32, pixels: &mut [Pixel]) {
        let start = self.width.wrapping_mul(row).wrapping_sub(1);
        for (column, pixel) in (first..).zip(pixels.iter_mut()) {
            *pixel = self.filtered(start.wrapping_add(column), below);
        }
        if self.has(ctrl::DIVOT) {
            divot(pixels);
        }
    }
}

/// The sum of rule 4.
fn smooth(pixel: &mut Pixel, neighbours: &[Pixel; 6]) {
    for (channel, value) in pixel.colour.iter_mut().enumerate() {
        let own = *value;
        let (mut lowest, mut low) = (own, own);
        let (mut highest, mut high) = (own, own);
        for other in neighbours.iter().filter(|other| other.coverage == FULL) {
            let other = other.colour[channel];
            low = low.min(other.max(lowest));
            lowest = lowest.min(other);
            high = high.max(other.min(highest));
            highest = highest.max(other);
        }
        let above = i32::from(low) + i32::from(high) - 2 * i32::from(own);
        let missing = i32::from(FULL - pixel.coverage);
        *value = (i32::from(own) + ((above * missing + 4) >> 3)) as u8;
    }
}

/// Rule 5 for one channel of all pixels of a row. The rows have [`MARGIN`]
/// more pixels on each side than `own`.
fn restore(rows: [&[u8]; 3], own: &mut [u8]) {
    let length = own.len();
    let mut steps = [0_i8; WIDE];
    let steps = &mut steps[..length];
    let [above, row, under] = rows;
    for (row, shift) in [
        (above, 1),
        (above, 2),
        (above, 3),
        (row, 1),
        (row, 3),
        (under, 1),
        (under, 2),
        (under, 3),
    ] {
        let others = &row[shift..][..length];
        for ((step, own), other) in steps.iter_mut().zip(&*own).zip(others) {
            let (own, other) = (own >> 3, other >> 3);
            *step += i8::from(other > own) - i8::from(other < own);
        }
    }
    for (own, step) in own.iter_mut().zip(steps) {
        *own = own.wrapping_add_signed(*step);
    }
}

/// Rule 6, for each pixel that has two neighbours.
fn divot(pixels: &mut [Pixel]) {
    let Some(mut left) = pixels.first().copied() else {
        return;
    };
    for at in 1..pixels.len().saturating_sub(1) {
        let (own, right) = (pixels[at], pixels[at + 1]);
        if own.coverage & left.coverage & right.coverage != FULL {
            for channel in 0..3 {
                let (a, b, c) = (
                    left.colour[channel],
                    own.colour[channel],
                    right.colour[channel],
                );
                pixels[at].colour[channel] = a.min(b).max(a.max(b).min(c));
            }
        }
        left = own;
    }
}

/// Rule 7: a colour between two, with a weight of 5 bits.
fn mix(first: [u8; 3], second: [u8; 3], weight: u32) -> [u8; 3] {
    let weight = weight as i32;
    let mut mixed = first;
    for (value, second) in mixed.iter_mut().zip(second) {
        let distance = i32::from(second) - i32::from(*value);
        *value = (i32::from(*value) + ((distance * weight + 16) >> 5)) as u8;
    }
    mixed
}

impl Scan {
    /// Conservative main-memory byte range `(start, length)` that [`Scan::line`]
    /// will read on the current line, or `Some((0, 0))` when the line is blank.
    /// Returns `None` if the range wraps or overflows (Q3.4, Q5).
    #[must_use]
    pub fn line_range(&self, vi: &Vi) -> Option<(u32, u32)> {
        let line = vi.get(Register::VCurrent) >> 1;
        let first = vi.active_lines >> 17 & 0x1ff;
        let end = vi.active_lines >> 1 & 0x1ff;
        if line < first || line >= end {
            return Some((0, 0));
        }
        let control = vi.get(Register::Ctrl);
        if control & ctrl::TYPE_16 == 0 {
            return Some((0, 0));
        }
        let scale = vi.get(Register::YScale);
        let position = if line <= first {
            scale >> 16 & 0x3ff
        } else {
            self.position
        };
        let row = position >> 10;
        let origin = vi.get(Register::Origin);
        let width = vi.get(Register::Width);
        let bpp = if control & ctrl::TYPE_32 == ctrl::TYPE_32 {
            4u32
        } else {
            2
        };
        let row_bytes = width.checked_mul(bpp)?;
        // Filters look one row above `upper` and one row below `lower`, plus a
        // small horizontal margin.
        let start = origin
            .checked_add(row.saturating_sub(1).checked_mul(row_bytes)?)?
            .saturating_sub(4 * bpp);
        let span = row_bytes.checked_mul(4)?.checked_add(16 * bpp)?;
        start.checked_add(span).map(|_| (start, span))
    }

    /// Writes the colours of the line that starts now, red in bits 23..16 and
    /// blue in bits 7..0. Dots outside the active area are black.
    ///
    /// The caller has moved [`Vi`] to this line. While the interface is off
    /// ([`Vi::running`]) there is no signal at all, which the machine shows.
    pub fn line(&mut self, vi: &Vi, memory: &mut impl Dram, dots: &mut [u32; DOTS]) {
        dots.fill(0);
        let scale = vi.get(Register::YScale);
        let line = vi.get(Register::VCurrent) >> 1;
        let first = vi.active_lines >> 17 & 0x1ff;
        let end = vi.active_lines >> 1 & 0x1ff;
        if line <= first {
            self.position = scale >> 16 & 0x3ff;
            self.repeats = 0;
        }
        if line < first || line >= end {
            return;
        }
        let position = self.position;
        self.position = position.wrapping_add(scale & 0xfff);
        if position >> 10 == self.position >> 10 {
            self.repeats = 2;
        } else {
            self.repeats >>= 1;
        }
        let control = vi.get(Register::Ctrl);
        // The reserved pixel type gives no picture either.
        if control & ctrl::TYPE_16 != 0 {
            let source = Source {
                memory,
                origin: vi.get(Register::Origin),
                width: vi.get(Register::Width),
                control,
            };
            self.active(source, vi, position, dots);
        }
    }

    /// The active part of a line.
    fn active<M: Dram>(
        &mut self,
        mut source: Source<'_, M>,
        vi: &Vi,
        position: u32,
        dots: &mut [u32; DOTS],
    ) {
        let area = vi.get(Register::HVideo);
        let (start, end) = (area >> 16 & 0x3ff, area & 0x3ff);
        let shown = start + LEFT_BLANK..end.saturating_sub(RIGHT_BLANK);
        if shown.is_empty() {
            return;
        }
        let horizontal = vi.get(Register::XScale);
        let (offset, step) = (horizontal >> 16 & 0xfff, horizontal & 0xfff);
        let at = |dot: u32| offset + (dot - start) * step;

        let replicate = source.control & ctrl::AA_MODE == ctrl::AA_MODE;
        let (row, down) = (position >> 10, position >> 5 & 0x1f);
        // Rule 10.
        let copies = if source.deep() { 32 } else { 64 };
        let broken = replicate && step <= 0x200 && start < 2 * copies;

        // Column 0 of a row is the pixel before it. The divot filter needs
        // one pixel on each side, and the scaler one more on the right.
        let (first, last) = if broken {
            (0, copies + 1)
        } else {
            (at(shown.start) >> 10, (at(shown.end - 1) >> 10) + 3)
        };
        let columns = (last - first + 1) as usize;
        let mut upper = [Pixel::default(); COLUMNS];
        let upper = &mut upper[..columns];
        let mut lower = [Pixel::default(); COLUMNS];
        let lower = &mut lower[..if replicate { 0 } else { columns }];
        let below = if self.repeats == 1 { 0 } else { source.width };
        if !source.rows(row, below, first, upper, lower) {
            source.row(row, source.width, first, upper);
            if !replicate {
                source.row(row + 1, below, first, lower);
            }
        }

        for dot in shown {
            let across = at(dot);
            let column = (across >> 10) as usize + 1 - first as usize;
            let mut colour = if replicate {
                if broken {
                    let column = across >> 10;
                    if column & copies != 0 {
                        [0; 3]
                    } else {
                        upper[(column & (copies - 1)) as usize + 1].colour
                    }
                } else {
                    upper[column].colour
                }
            } else {
                let left = mix(upper[column].colour, lower[column].colour, down);
                let right = mix(upper[column + 1].colour, lower[column + 1].colour, down);
                mix(left, right, across >> 5 & 0x1f)
            };
            self.gamma(source.control, &mut colour);
            let [red, green, blue] = colour;
            dots[dot as usize] = u32::from_be_bytes([0, red, green, blue]);
        }
    }

    /// Rule 9.
    fn gamma(&mut self, control: u32, colour: &mut [u8; 3]) {
        let gamma = control & ctrl::GAMMA != 0;
        let mut noise = 0;
        if control & ctrl::GAMMA_DITHER != 0 {
            self.noise = self
                .noise
                .wrapping_mul(0x0019_660d)
                .wrapping_add(0x3c6e_f35f);
            noise = self.noise >> 14;
        }
        for value in colour {
            if gamma {
                let wide = u32::from(*value) << 6 | noise & 0x3f;
                *value = (wide.isqrt() << 1) as u8;
            } else {
                *value = value.saturating_add((noise & 1) as u8);
            }
            noise >>= 6;
        }
    }
}

pod_struct!(Scan { 1 => position: u32, 2 => repeats: u8, 3 => noise: u32 });
