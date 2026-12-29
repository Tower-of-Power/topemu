// SPDX-License-Identifier: MPL-2.0
//! # Frame buffer scalers
//!
//! The scalers take pixels from the primary accumulation buffer on the way
//! to texture memory. Read-out sees the stored pixels unchanged. The Y filter
//! spans tiles, so it runs when the pictures are collected in region order.
//!
//! ## Register map
//!
//! | CORE offset | Bits | Meaning |
//! |---|---|---|
//! | `0x0F4 SCALER_CTL` | 15:0 | source lines per output line, unsigned 6.10 |
//! | | 16 | halve the width |
//! | | 17, 18 | type B interlace, select the second field |
//! | `0x118 Y_COEFF` | 7:0 | weight of each outer line in 256ths |
//! | | 15:8 | weight of the middle line in 256ths |
//!
//! ## Behaviour and quirks
//!
//! 1. X averages adjacent pairs before Y operates. Y filters only for
//!    reduction (step above `0x400`). At `Y_COEFF = 0x8040` the weights
//!    are 1/4, 1/2, 1/4. The first and last lines supply their own missing
//!    neighbour. (official \[1] §§3.4.11–12, §8.4.2 p. 361, high)
//! 2. Source position starts at line zero and advances by the programmed
//!    step. Fractional positions interpolate between successive lines after
//!    filtering. Type A uses `0x401` to enable filtering near unity. Fig. 3-34
//!    gives 479 stored lines for 480 drawn, so only complete output lines
//!    count. The two read addresses and the read stride select alternate
//!    lines at display time. (official \[1] figs. 3-33–34, medium; the prose
//!    rounds the height to 480. \[2] treats this factor as unity.)
//! 3. Type B uses `0x800`. Field select chooses even or odd source lines
//!    and the corresponding write address. Each render stores one compact
//!    field. (official \[1] fig. 3-35 and §8.4.2, high)
//! 4. A column continues downwards through consecutive tile writes, even
//!    across a batch of jobs. A gap or column change ends it. (official
//!    \[1] §3.4.12 for the required ordering, low for out-of-order input)
//! 5. Clipping and dithering use destination coordinates. A zero step
//!    preserves the original height. (single-source \[2], medium for clipping
//!    and zero, low for dithering)
//!
//! ## Known unknowns
//!
//! U-5227, U-5223. The weights are programmable. Rounding and the final
//! tile artefact (\[1] §9, CORE bug 24) remain unverified. Here all four
//! components truncate at each stage, saturating at 255. Interpolation uses
//! all ten fractional bits. The artefact is not reproduced.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*, 2 September
//!    1999, pp. 127–131, 344–345, 359–361.
//! 2. Flycast `b515623c6a88a10b76417891119cbe5c02faee23`,
//!    `core/rend/transform_matrix.cpp:132-133,458-464` and
//!    `core/rend/gles/gldraw.cpp:732-736` (linear resampling).

use core::array;

use top_pvr2_format::region::{RegionControl, TILE_PIXELS};
use top_pvr2_format::{VramGeometry, bit, bits};

use crate::frame::store_line;
use crate::isp::PIXELS;
use crate::scene::Registers;
use crate::shade::Accumulators;
use crate::texture::Colour;

const ONE: u32 = 1 << 10;
pub(crate) type Line = [Colour; TILE_PIXELS as usize];

/// One render's line buffers, owned by the collector, outside the tile jobs.
#[derive(Default)]
pub(crate) struct Scaler {
    /// Tile column and source line that would continue this column.
    next: Option<(u32, u32)>,
    above: Line,
    centre: Line,
    filtered: Line,
    /// Next destination row to sample and the preceding sample, if any.
    destination: u32,
    pending: Option<Line>,
}

impl Scaler {
    pub fn tile(
        &mut self,
        regs: &Registers,
        control: RegionControl,
        buffers: &[Accumulators],
        geometry: VramGeometry,
        store: &mut impl FnMut(usize, &[u8]),
    ) {
        let x = control.tile_x();
        let top = control.tile_y() * TILE_PIXELS;
        let step = bits(regs.scaler, 0, 16);
        let half = bit(regs.scaler, 16);
        let rows = &buffers[..PIXELS];
        if step == 0 || step == ONE {
            for (y, row) in (top..).zip(rows.chunks_exact(TILE_PIXELS as usize)) {
                store_line(regs, x, y, &horizontal(row, half), geometry, store);
            }
            return;
        }

        if self.next != Some((x, top)) {
            self.finish(regs, geometry, store);
        }
        for (y, row) in (top..).zip(rows.chunks_exact(TILE_PIXELS as usize)) {
            let below = horizontal(row, half);
            if self.next.is_none() {
                // Repeat the first line above the column. Position is relative
                // to the full picture, even for a column starting below row 0.
                self.above = below;
                let first = (top * ONE).saturating_sub(phase(regs)).div_ceil(step);
                self.destination = first.max(bits(regs.clip_y, 0, 10));
            } else {
                let filtered = self.filter(regs, &below);
                self.interpolate(regs, x, y - 1, filtered, geometry, store);
                self.above = self.centre;
            }
            self.centre = below;
            self.next = Some((x, y + 1));
        }
    }

    /// Complete the column by repeating its bottom line for both stages.
    pub fn finish(
        &mut self,
        regs: &Registers,
        geometry: VramGeometry,
        store: &mut impl FnMut(usize, &[u8]),
    ) {
        let Some((x, end)) = self.next.take() else {
            return;
        };
        let last = self.filter(regs, &self.centre);
        self.interpolate(regs, x, end - 1, last, geometry, store);
        self.interpolate(regs, x, end, last, geometry, store);
        if let Some(line) = self.pending.take() {
            // A step ending exactly at the column boundary is complete.
            if self.destination * bits(regs.scaler, 0, 16) <= end * ONE {
                store_line(regs, x, self.destination - 1, &line, geometry, store);
            }
        }
    }

    fn filter(&self, regs: &Registers, below: &Line) -> Line {
        if bits(regs.scaler, 0, 16) <= ONE {
            return self.centre;
        }
        let outer = bits(regs.y_coeff, 0, 8);
        let middle = bits(regs.y_coeff, 8, 8);
        array::from_fn(|x| {
            array::from_fn(|c| {
                let edges = u32::from(self.above[x][c]) + u32::from(below[x][c]);
                let sum = edges * outer + u32::from(self.centre[x][c]) * middle;
                u8::try_from(sum >> 8).unwrap_or(255)
            })
        })
    }

    /// Sample the interval up to (but excluding) source line `end`.
    fn interpolate(
        &mut self,
        regs: &Registers,
        x: u32,
        end: u32,
        lower: Line,
        geometry: VramGeometry,
        store: &mut impl FnMut(usize, &[u8]),
    ) {
        let step = bits(regs.scaler, 0, 16);
        while self.destination <= bits(regs.clip_y, 16, 10) {
            let position = self.destination * step + phase(regs);
            if position >= end * ONE {
                break;
            }
            // Reaching this sample proves that the previous step fits in
            // the column. Only the very last sample can be incomplete.
            if let Some(line) = &self.pending {
                store_line(regs, x, self.destination - 1, line, geometry, store);
            }
            let fraction = position % ONE;
            self.pending = Some(array::from_fn(|column| {
                array::from_fn(|c| {
                    let a = u32::from(self.filtered[column][c]);
                    let b = u32::from(lower[column][c]);
                    // The weights sum to ONE, so the quotient fits in a byte.
                    ((a * (ONE - fraction) + b * fraction) / ONE).to_le_bytes()[0]
                })
            }));
            self.destination += 1;
        }
        self.filtered = lower;
    }
}

fn phase(regs: &Registers) -> u32 {
    if bit(regs.scaler, 17) && bit(regs.scaler, 18) {
        ONE
    } else {
        0
    }
}

fn horizontal(row: &[Accumulators], half: bool) -> Line {
    if half {
        let mut line = Line::default();
        for (pixel, pair) in line.iter_mut().zip(row.chunks_exact(2)) {
            *pixel = array::from_fn(|c| pair[0][0][c].midpoint(pair[1][0][c]));
        }
        line
    } else {
        array::from_fn(|x| row[x][0])
    }
}
