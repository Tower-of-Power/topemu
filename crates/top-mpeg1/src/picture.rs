// SPDX-License-Identifier: MPL-2.0
//! Slice, macroblock and block layers \[1] §2.4.2.6 to §2.4.2.8 and §2.4.4.

use crate::bits::Bits;
use crate::idct;
use crate::tables::{
    ADDRESS, BACKWARD, COEFFICIENT_LONG, COEFFICIENT_SHORT, Code, DC_SIZE, FORWARD, INTRA, MOTION,
    PATTERN, PATTERNS, QUANT, TYPES, ZIGZAG,
};
use crate::video::{MAX_MACROBLOCKS, PictureKind};

/// Bytes of one macroblock: four luminance blocks, then Cb, then Cr.
const MACROBLOCK: usize = 384;
const DC_RESET: i32 = 128;
/// The first code of a slice start, `slice_vertical_position` 1.
const FIRST_SLICE: u8 = 0x01;
const LAST_SLICE: u8 = 0xaf;

/// A bit pattern the standard forbids. The rest of the slice is dropped.
struct Damaged;
type Decode<T> = Result<T, Damaged>;

/// Everything the slices of one picture share.
pub(crate) struct Picture<'a> {
    pub kind: PictureKind,
    /// Picture size in macroblocks.
    pub columns: usize,
    pub rows: usize,
    /// `full_pel_*_vector` and `*_f_code - 1`, forward then backward.
    pub vectors: [(bool, u8); 2],
    /// Intra and non-intra matrices in zigzag order.
    pub matrices: [&'a [u8; 64]; 2],
    /// Forward and backward reference frames.
    pub references: [&'a [u8]; 2],
    /// Source of macroblocks no slice delivered. `None` paints black.
    pub conceal: Option<&'a [u8]>,
}

/// Position, inside a frame store, of one plane of a macroblock.
struct Plane {
    base: usize,
    stride: usize,
    size: usize,
}

struct Slice<'a, 'b> {
    picture: &'b Picture<'a>,
    bits: Bits<'b>,
    scale: i32,
    /// DC predictors for Y, Cb and Cr, in units of 8.
    dc: [i32; 3],
    /// Vector predictors, forward then backward, horizontal then vertical.
    motion: [[i32; 2]; 2],
    /// Directions of the previous macroblock, for skipped ones in B pictures.
    directions: u8,
}

impl Picture<'_> {
    const fn macroblocks(&self) -> usize {
        self.columns * self.rows
    }

    /// Decodes every slice in `unit` (coded data after the picture header)
    /// into `target`, and returns how many macroblocks had to be concealed.
    pub(crate) fn decode(&self, unit: &[u8], target: &mut [u8]) -> u16 {
        let mut done = [false; MAX_MACROBLOCKS];
        let mut at = next_start_code(unit, 0);
        while let Some(start) = at {
            let body = start + 4;
            at = next_start_code(unit, body);
            let code = unit[start + 3];
            if (FIRST_SLICE..=LAST_SLICE).contains(&code) {
                let data = &unit[body..at.unwrap_or(unit.len())];
                let row = usize::from(code - FIRST_SLICE);
                if row < self.rows {
                    // A damaged slice ends early. Its lost macroblocks are
                    // concealed below, so there is nothing else to report.
                    let _ = self.slice(data, row, target, &mut done);
                }
            }
        }
        let mut lost = 0;
        for (address, _) in done[..self.macroblocks()]
            .iter()
            .enumerate()
            .filter(|(_, done)| !**done)
        {
            let mut pixels = [128; MACROBLOCK];
            if let Some(source) = self.conceal {
                self.predict(source, address, [0; 2], &mut pixels);
            } else {
                pixels[..256].fill(16);
            }
            self.store(target, address, &pixels);
            lost += 1;
        }
        lost
    }

    fn slice(
        &self,
        data: &[u8],
        row: usize,
        target: &mut [u8],
        done: &mut [bool; MAX_MACROBLOCKS],
    ) -> Decode<()> {
        let mut slice = Slice {
            picture: self,
            bits: Bits::new(data),
            scale: 0,
            dc: [DC_RESET; 3],
            motion: [[0; 2]; 2],
            directions: 0,
        };
        slice.read_scale()?;
        while slice.bits.flag() {
            slice.bits.skip(8);
        }
        let mut next = row * self.columns;
        let mut first = true;
        loop {
            let address = next + slice.address_increment()? - 1;
            if address >= self.macroblocks() {
                return Err(Damaged);
            }
            let mut pixels = [0; MACROBLOCK];
            if !first {
                for (skipped, done) in done.iter_mut().enumerate().take(address).skip(next) {
                    slice.skipped(skipped, &mut pixels)?;
                    self.store(target, skipped, &pixels);
                    *done = true;
                }
            }
            slice.macroblock(address, &mut pixels)?;
            if slice.bits.overrun() {
                return Err(Damaged);
            }
            self.store(target, address, &pixels);
            done[address] = true;
            first = false;
            next = address + 1;
            // 23 zero bits cannot start a macroblock. The reader supplies
            // zeros after the end, so this also ends an unpadded slice.
            if slice.bits.peek(23) == 0 {
                return Ok(());
            }
        }
    }

    fn planes(&self, address: usize) -> [Plane; 3] {
        let (row, column) = (address / self.columns, address % self.columns);
        let chroma = |index: usize| Plane {
            base: self.macroblocks() * (256 + index * 64) + (row * self.columns * 8 + column) * 8,
            stride: self.columns * 8,
            size: 8,
        };
        [
            Plane {
                base: (row * self.columns * 16 + column) * 16,
                stride: self.columns * 16,
                size: 16,
            },
            chroma(0),
            chroma(1),
        ]
    }

    fn store(&self, target: &mut [u8], address: usize, pixels: &[u8; MACROBLOCK]) {
        let mut source = pixels.as_slice();
        for plane in self.planes(address) {
            for y in 0..plane.size {
                let (line, rest) = source.split_at(plane.size);
                let at = plane.base + y * plane.stride;
                target[at..at + plane.size].copy_from_slice(line);
                source = rest;
            }
        }
    }

    /// Fetches one macroblock displaced by `vector`, in half samples of
    /// luminance, horizontal then vertical \[1] §2.4.4.2.
    fn predict(
        &self,
        source: &[u8],
        address: usize,
        vector: [i32; 2],
        pixels: &mut [u8; MACROBLOCK],
    ) {
        let (row, column) = (address / self.columns, address % self.columns);
        let mut out = pixels.as_mut_slice();
        for (index, plane) in self.planes(address).into_iter().enumerate() {
            let size = plane.size;
            // Chrominance halves the vector and drops the fraction towards zero.
            let vector = if index == 0 {
                vector
            } else {
                vector.map(|v| v / 2)
            };
            let (head, rest) = out.split_at_mut(size * size);
            out = rest;
            let window = Window {
                samples: &source[plane.base - row * size * plane.stride - column * size..],
                stride: plane.stride,
                height: self.rows * size,
            };
            window.fetch([column * size, row * size], vector, size, head);
        }
    }
}

/// One plane of a reference frame.
struct Window<'a> {
    samples: &'a [u8],
    stride: usize,
    height: usize,
}

impl Window<'_> {
    fn fetch(&self, at: [usize; 2], vector: [i32; 2], size: usize, out: &mut [u8]) {
        let half = vector.map(|v| usize::from(v & 1 != 0));
        // Coordinates outside the frame repeat its edge (crate header, quirk 9).
        let place = |axis: usize, offset: usize, limit: usize| {
            let whole = isize::try_from(vector[axis] >> 1).unwrap_or(0);
            (at[axis] + offset)
                .saturating_add_signed(whole)
                .min(limit - 1)
        };
        let mut lines = [[0; 17]; 17];
        for (y, line) in lines.iter_mut().enumerate().take(size + half[1]) {
            let start = place(1, y, self.height) * self.stride;
            let samples = &self.samples[start..start + self.stride];
            let width = size + half[0];
            let first = place(0, 0, self.stride);
            let inside = isize::try_from(at[0]).unwrap_or(0)
                + isize::try_from(vector[0] >> 1).unwrap_or(0)
                >= 0;
            if inside && first + width <= self.stride {
                line[..width].copy_from_slice(&samples[first..first + width]);
            } else {
                for (x, sample) in line.iter_mut().enumerate().take(width) {
                    *sample = samples[place(0, x, self.stride)];
                }
            }
        }
        for (y, out) in out.chunks_exact_mut(size).enumerate() {
            let (upper, lower) = (&lines[y], &lines[y + half[1]]);
            if half == [0, 0] {
                out.copy_from_slice(&upper[..size]);
                continue;
            }
            for (x, out) in out.iter_mut().enumerate() {
                // With one half axis each sample counts twice, which gives the
                // same result as the two-sample average of the standard.
                let sum = u16::from(upper[x])
                    + u16::from(upper[x + half[0]])
                    + u16::from(lower[x])
                    + u16::from(lower[x + half[0]]);
                *out = u8::try_from((sum + 2) >> 2).unwrap_or(u8::MAX);
            }
        }
    }
}

impl Slice<'_, '_> {
    fn code(&mut self, table: &[Code], bits: u32) -> Decode<Code> {
        let code = table[self.bits.index(bits)];
        if code.length == 0 {
            return Err(Damaged);
        }
        self.bits.skip(usize::from(code.length));
        Ok(code)
    }

    fn read_scale(&mut self) -> Decode<()> {
        self.scale = signed(self.bits.take(5));
        if self.scale == 0 {
            return Err(Damaged);
        }
        Ok(())
    }

    fn address_increment(&mut self) -> Decode<usize> {
        const STUFFING: u32 = 0x00f;
        const ESCAPE: u32 = 0x008;
        let mut total = 0;
        loop {
            match self.bits.peek(11) {
                STUFFING => self.bits.skip(11),
                ESCAPE => {
                    self.bits.skip(11);
                    total += 33;
                    if total > MAX_MACROBLOCKS {
                        return Err(Damaged);
                    }
                }
                _ => return Ok(total + usize::from(self.code(&ADDRESS, 11)?.first)),
            }
        }
    }

    const fn reset_dc(&mut self) {
        self.dc = [DC_RESET; 3];
    }

    fn skipped(&mut self, address: usize, pixels: &mut [u8; MACROBLOCK]) -> Decode<()> {
        match self.picture.kind {
            PictureKind::Intra => return Err(Damaged),
            PictureKind::Predicted => {
                self.motion[0] = [0; 2];
                self.directions = FORWARD;
            }
            // The previous macroblock was intra: there is nothing to repeat.
            PictureKind::Bidirectional if self.directions == 0 => return Err(Damaged),
            PictureKind::Bidirectional => {}
        }
        self.reset_dc();
        self.motion_compensate(address, pixels);
        Ok(())
    }

    fn macroblock(&mut self, address: usize, pixels: &mut [u8; MACROBLOCK]) -> Decode<()> {
        let kind = match self.picture.kind {
            PictureKind::Intra => 0,
            PictureKind::Predicted => 1,
            PictureKind::Bidirectional => 2,
        };
        let flags = self.code(&TYPES[kind], 6)?.first;
        if flags & QUANT != 0 {
            self.read_scale()?;
        }
        for (direction, flag) in [FORWARD, BACKWARD].into_iter().enumerate() {
            if flags & flag != 0 {
                for axis in 0..2 {
                    self.vector(direction, axis)?;
                }
            }
        }
        if flags & INTRA != 0 {
            self.motion = [[0; 2]; 2];
            self.directions = 0;
            for block in 0..6 {
                let samples = self.intra_block(block)?;
                write_block(pixels, block, |i, _| samples[i]);
            }
            return Ok(());
        }
        self.reset_dc();
        self.directions = flags & (FORWARD | BACKWARD);
        if self.directions == 0 {
            // Predicted pictures only: no vector means a zero vector.
            self.motion[0] = [0; 2];
            self.directions = FORWARD;
        }
        self.motion_compensate(address, pixels);
        if flags & PATTERN != 0 {
            let pattern = self.code(&PATTERNS, 9)?.first;
            for block in 0..6 {
                if pattern & (0x20 >> block) != 0 {
                    let samples = self.residual_block()?;
                    write_block(pixels, block, |i, base| i32::from(base) + samples[i]);
                }
            }
        }
        Ok(())
    }

    /// One vector component \[1] §2.4.4.2: `motion_code`, then its residual.
    fn vector(&mut self, direction: usize, axis: usize) -> Decode<()> {
        let size = self.picture.vectors[direction].1;
        let magnitude = i32::from(self.code(&MOTION, 10)?.first);
        if magnitude == 0 {
            return Ok(());
        }
        let negative = self.bits.flag();
        let mut delta = (magnitude - 1) << size;
        if size != 0 {
            delta += signed(self.bits.take(size));
        }
        delta += 1;
        let range = 16 << size;
        let predictor = &mut self.motion[direction][axis];
        *predictor += if negative { -delta } else { delta };
        if *predictor < -range {
            *predictor += 2 * range;
        } else if *predictor >= range {
            *predictor -= 2 * range;
        }
        Ok(())
    }

    fn motion_compensate(&self, address: usize, pixels: &mut [u8; MACROBLOCK]) {
        let fetch = |direction: usize, pixels: &mut [u8; MACROBLOCK]| {
            let scale = 1 + i32::from(self.picture.vectors[direction].0);
            let vector = self.motion[direction].map(|v| v * scale);
            let source = self.picture.references[direction];
            self.picture.predict(source, address, vector, pixels);
        };
        if self.directions == BACKWARD {
            fetch(1, pixels);
            return;
        }
        fetch(0, pixels);
        if self.directions & BACKWARD != 0 {
            let mut backward = [0; MACROBLOCK];
            fetch(1, &mut backward);
            for (out, other) in pixels.iter_mut().zip(backward) {
                let sum = u16::from(*out) + u16::from(other) + 1;
                *out = u8::try_from(sum >> 1).unwrap_or(u8::MAX);
            }
        }
    }

    fn intra_block(&mut self, block: usize) -> Decode<[i32; 64]> {
        let component = block.saturating_sub(3);
        let size = self.code(&DC_SIZE[usize::from(component != 0)], 8)?.first;
        if size != 0 {
            let bits = signed(self.bits.take(size));
            let half = 1 << (size - 1);
            // The upper half of the range is positive, the lower one negative.
            self.dc[component] += if bits >= half {
                bits
            } else {
                bits + 1 - 2 * half
            };
        }
        let mut block = [0; 64];
        block[0] = (self.dc[component] * 8).clamp(-2048, 2047);
        self.coefficients(&mut block, 1, 0)?;
        Ok(idct::inverse(&block))
    }

    fn residual_block(&mut self) -> Decode<[i32; 64]> {
        let mut block = [0; 64];
        let mut next = 0;
        // A leading 1 is run 0, level 1 here instead of 11, because a block is
        // never empty \[2] §7.2.2.2 and table B.14, notes 3 and 4.
        if self.bits.peek(1) == 1 {
            self.bits.skip(1);
            let negative = self.bits.flag();
            block[0] = self.dequantize(0, 1, negative, 1);
            next = 1;
        }
        self.coefficients(&mut block, next, 1)?;
        Ok(idct::inverse(&block))
    }

    /// Reads run and level pairs up to the end of block. `rounding` is 0 for
    /// intra blocks and 1 for the others.
    fn coefficients(
        &mut self,
        block: &mut [i32; 64],
        mut next: usize,
        rounding: i32,
    ) -> Decode<()> {
        loop {
            let window = self.bits.index(16);
            let code = if window >= 0x0400 {
                COEFFICIENT_SHORT[window >> 8]
            } else {
                COEFFICIENT_LONG[window]
            };
            if code.length == 0 {
                return Err(Damaged);
            }
            self.bits.skip(usize::from(code.length));
            let (run, level, negative) = match (code.first, code.second) {
                (0, 0) => return Ok(()),
                (_, 0) => {
                    let run = self.bits.take(6);
                    let level = self.escaped_level()?;
                    (signed(run), level.abs(), level < 0)
                }
                (run, level) => (i32::from(run), i32::from(level), self.bits.flag()),
            };
            next += usize::try_from(run).unwrap_or(0);
            if next >= 64 {
                return Err(Damaged);
            }
            block[usize::from(ZIGZAG[next])] = self.dequantize(next, level, negative, rounding);
            next += 1;
        }
    }

    /// The 8-bit or 16-bit level after an escape code \[1] table 2-B.5g.
    fn escaped_level(&mut self) -> Decode<i32> {
        let level = signed(self.bits.take(8));
        let level = match level {
            0 => signed(self.bits.take(8)),
            128 => match signed(self.bits.take(8)) {
                0 => return Err(Damaged),
                low => low - 256,
            },
            1..=127 => level,
            _ => level - 256,
        };
        if level == 0 { Err(Damaged) } else { Ok(level) }
    }

    /// Inverse quantization, mismatch control and clipping \[1] §2.4.4.1 and
    /// §2.4.4.2 of the coefficient at zigzag position `index`.
    fn dequantize(&self, index: usize, level: i32, negative: bool, rounding: i32) -> i32 {
        let matrix = self.picture.matrices[usize::from(rounding != 0)];
        let mut value = ((2 * level + rounding) * self.scale * i32::from(matrix[index])) >> 4;
        if value != 0 && value & 1 == 0 {
            value -= 1;
        }
        if negative {
            (-value).max(-2048)
        } else {
            value.min(2047)
        }
    }
}

/// Values of at most 22 bits, so the conversion is exact.
fn signed(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(0)
}

/// Replaces the samples of one block with `sample(index, current)`, clipped.
fn write_block(pixels: &mut [u8; MACROBLOCK], block: usize, sample: impl Fn(usize, u8) -> i32) {
    let (base, stride) = match block {
        0..=3 => ((block / 2) * 128 + (block % 2) * 8, 16),
        _ => (block * 64, 8),
    };
    for y in 0..8 {
        let at = base + y * stride;
        for (x, pixel) in pixels[at..at + 8].iter_mut().enumerate() {
            let value = sample(y * 8 + x, *pixel).clamp(0, 255);
            *pixel = u8::try_from(value).unwrap_or(0);
        }
    }
}

/// Offset of the next `00 00 01` prefix at or after `from` whose code byte is
/// also present.
pub(crate) fn next_start_code(data: &[u8], from: usize) -> Option<usize> {
    let mut at = from;
    while let Some(&[a, b, c, _]) = data.get(at..)?.first_chunk() {
        if c > 1 {
            at += 3;
        } else if a == 0 && b == 0 && c == 1 {
            return Some(at);
        } else {
            at += 1;
        }
    }
    None
}
