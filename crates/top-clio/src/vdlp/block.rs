// SPDX-License-Identifier: MPL-2.0
//! Renders whole source columns of a line in blocks, with the same result as
//! [`VdlpState::render_dot`] for each dot.
//!
//! Every step runs over the full block without branches, one array for each
//! color channel, so the compiler can work on many columns at a time. The two
//! dots of a doubled column are two passes over the block, because the output
//! slot decides which neighbor the horizontal filter takes.
//!
//! # Where a block ends
//!
//! A block never crosses a point where the guest can change what it reads.
//! The inputs are the source rows, both palettes, both display controls, the
//! line geometry and the dither phase.
//!
//! - **Line boundary.** Palette loads, display controls and the frame buffer
//!   address (a page flip) reach the display only through a VDL entry, and
//!   [`VdlpState::begin_line`] latches that entry between lines. The board
//!   copies both source rows from VRAM to SAM before the first dot, so a later
//!   VRAM write shows from the next line that reads it.
//! - **End of the caller's run.** The board ends a run before every edge that
//!   can observe or replace the raster: a CPU access to a device (unless it is
//!   on the board's list of registers that do neither), the line interrupt and
//!   the other raster edges, a player bus edge (a light gun reads the beam) and
//!   a soft reset. The next run resumes at the following dot.
//! - **End of the 64 columns.**
//!
//! Short runs, and the rest of a run after its last block, are rendered dot by
//! dot. So is a dot alone at the start or end inside a doubled column. No dot is
//! rendered twice or replayed.

use top_bus::av::PixelCode;

use super::{
    BACKGROUND_KEY, BYPASS, FILTER_V, REPLICATE, Sample, TDO_CLIO_SOURCE_ID, V_INHIBIT, VdlpState,
    sample,
};
use crate::clut::Clut;
use crate::regs::next_rand;

/// Source columns of one block.
pub(super) const COLUMNS: usize = 64;
/// Fewest columns for which a block is used instead of single dots.
pub(super) const WORTHWHILE: usize = COLUMNS / 2;

const KEYED: u16 = flag(Sample::KEYED);
const DITHER: u16 = flag(Sample::DITHER);
const FILTER_H_FLAG: u16 = flag(Sample::FILTER_H);
const FILTER_V_FLAG: u16 = flag(Sample::FILTER_V);
const POSITION_H: u16 = flag(1 << Sample::H_SHIFT);
const POSITION_V: u16 = flag(1 << Sample::V_SHIFT);

/// The flags of a [`Sample`] without its color.
const fn flag(sample: u32) -> u16 {
    let [_, _, _, flags] = sample.to_le_bytes();
    u16::from_le_bytes([flags, 0])
}

type Lane = [u16; COLUMNS];

/// Resolved samples of a block. Each color value stays within eight bits.
#[derive(Clone, Copy)]
struct Cells {
    rgb: [Lane; 3],
    flags: Lane,
}

impl Cells {
    const EMPTY: Self = Self {
        rgb: [[0; COLUMNS]; 3],
        flags: [0; COLUMNS],
    };
}

/// Samples of a block and of the columns on both sides of it.
struct Row([[u16; COLUMNS + 2]; 4]);

impl Row {
    /// The cells `offset - 1` columns to the right, with the dots' noise.
    fn cells(&self, offset: usize, noise: Option<&[Lane; 3]>) -> Cells {
        let Self([r, g, b, flags]) = self;
        let mut out = Cells::EMPTY;
        for (lane, from) in out
            .rgb
            .iter_mut()
            .chain([&mut out.flags])
            .zip([r, g, b, flags])
        {
            lane.copy_from_slice(&from[offset..offset + COLUMNS]);
        }
        if let Some(noise) = noise {
            for (lane, noise) in out.rgb.iter_mut().zip(noise) {
                for ((value, &noise), &flags) in lane.iter_mut().zip(noise).zip(&out.flags) {
                    *value |= noise & mask(flags & DITHER != 0);
                }
            }
        }
        out
    }
}

const fn mask(set: bool) -> u16 {
    if set { u16::MAX } else { 0 }
}

/// Resolves the source words of one row, as [`sample`] does.
struct Resolver<'a> {
    clut: &'a Clut,
    display: u32,
    /// Flags of a sample with a color, by bits 15 and 0 of its word.
    flags: [u16; 4],
    /// Shift and mask of the bit that becomes the low bit of blue, for the
    /// normal and the window path.
    blue: [(u32, u16); 2],
}

impl<'a> Resolver<'a> {
    fn new(clut: &'a Clut, display: u32) -> Self {
        // Any word with a green pen shows the flags of its path.
        let flags =
            [0x0200, 0x0201, 0x8200, 0x8201].map(|word| flag(sample(clut, display, word).0));
        let blue = [display >> 4, display >> 15].map(|path| match path & 3 {
            1 => (5, 1),
            2 => (0, 1),
            _ => (0, 0),
        });
        Self {
            clut,
            display,
            flags,
            blue,
        }
    }

    #[inline]
    fn resolve(&self, word: u16) -> [u16; 4] {
        let high = usize::from(word >> 15);
        let window = self.display & BYPASS != 0 && high != 0;
        let (shift, bit) = self.blue[usize::from(window)];
        let pens = [
            word >> 10 & 0x1f,
            word >> 5 & 0x1f,
            word & 0x1e | word >> shift & bit,
        ];
        let flags = self.flags[high << 1 | usize::from(word & 1)];
        if pens == [0; 3] {
            let [r, g, b] = self.clut.background.map(u16::from);
            let keyed = if self.display & BACKGROUND_KEY != 0 {
                KEYED
            } else {
                0
            };
            return [r, g, b, flags & !DITHER | keyed];
        }
        let [r, g, b] = if window {
            let replicate = self.display & (super::DITHER | REPLICATE) == REPLICATE;
            pens.map(|pen| pen << 3 | if replicate { pen >> 2 } else { 0 })
        } else {
            self.clut
                .lookup(pens.map(|pen| pen.to_le_bytes()[0]))
                .map(u16::from)
        };
        [r, g, b, flags]
    }

    /// Reads the `count` columns from `x` and the neighbor on each side.
    fn row(&self, x: usize, count: usize, width: usize, mut read: impl FnMut(u16) -> u16) -> Row {
        let mut row = Row([[0; COLUMNS + 2]; 4]);
        // The outer pixels of a line ignore their outer neighbor.
        let first = usize::from(x == 0);
        let last = (count + 2).min(width + 1 - x);
        for cell in first..last {
            let word = read(u16::try_from(x + cell - 1).unwrap_or(u16::MAX));
            for (lane, value) in row.0.iter_mut().zip(self.resolve(word)) {
                lane[cell] = value;
            }
        }
        row
    }
}

/// Filters `center` with the neighbor on the side of the output slot, where
/// `filter` enables it and the sample is not at the slot itself. `slot` is
/// the `position` flag of a sample at the slot.
fn interpolate(center: &Cells, other: &Cells, filter: u16, position: u16, slot: u16) -> Cells {
    let mut blend = [0; COLUMNS];
    let mut copy = [0; COLUMNS];
    let mut near = [0; COLUMNS];
    let mut flags = [0; COLUMNS];
    for i in 0..COLUMNS {
        let (own, next) = (center.flags[i], other.flags[i]);
        let active = mask(own & filter != 0) & mask(own & position != slot);
        blend[i] = active & mask(next & KEYED == 0);
        // Across a keyed and an opaque sample, extend the opaque color.
        copy[i] = blend[i] & mask(own & KEYED != 0);
        // The neighbor is two cells away, or three if it is at the slot's side.
        near[i] = mask(next & position != slot);
        flags[i] = own & !(copy[i] & KEYED);
    }
    let mut rgb = [[0; COLUMNS]; 3];
    for ((out, own), next) in rgb.iter_mut().zip(&center.rgb).zip(&other.rgb) {
        for i in 0..COLUMNS {
            let (own, next) = (own[i], next[i]);
            let mean = u16::midpoint(own, next);
            let third = third(2 * own + next);
            let mixed = mean & near[i] | third & !near[i];
            let mixed = next & copy[i] | mixed & !copy[i];
            out[i] = mixed & blend[i] | own & !blend[i];
        }
    }
    Cells { rgb, flags }
}

/// `sum / 3`, exact for sums of up to three color values.
#[inline]
pub(super) fn third(sum: u16) -> u16 {
    let [_, _, low, high] = (u32::from(sum) * 21_846).to_le_bytes();
    u16::from_le_bytes([low, high])
}

impl VdlpState {
    /// Renders the source columns from the cursor on, `slots` dots for each.
    pub(super) fn render_columns(
        &mut self,
        output: &mut [PixelCode],
        slots: usize,
        read: &mut impl FnMut(u16, bool) -> u16,
    ) {
        let width = usize::from(self.line.width);
        let current = Resolver::new(&self.current, self.display);
        let previous = Resolver::new(&self.previous, self.previous_display);
        let window = if self.display & BYPASS != 0 {
            self.display >> 13
        } else {
            0
        };
        // The previous row is needed only if a path enables the V filter.
        let vertical =
            self.display & V_INHIBIT == 0 && (self.display >> 2 | window) & FILTER_V != 0;
        let dither = (self.display | self.previous_display) & super::DITHER != 0;
        let slot_v = if self.line.odd { POSITION_V } else { 0 };
        let black = PixelCode::rgb888(TDO_CLIO_SOURCE_ID, Some([0; 3])).0;

        let mut random = self.random;
        let mut x = usize::from(self.dot) / slots;
        for output in output.chunks_mut(COLUMNS * slots) {
            let count = output.len() / slots;
            let mut noise = [[[0; COLUMNS]; 3]; 2];
            for column in 0..count {
                for noise in &mut noise[..slots] {
                    random = next_rand(random);
                    let [low, high, ..] = random.to_le_bytes();
                    let bits = u16::from_le_bytes([low, high]);
                    noise[0][column] = bits & 7;
                    noise[1][column] = bits >> 3 & 7;
                    noise[2][column] = bits >> 6 & 7;
                }
            }
            let current = current.row(x, count, width, |x| read(x, false));
            let previous = vertical.then(|| previous.row(x, count, width, |x| read(x, true)));
            for (slot, noise) in noise[..slots].iter().enumerate() {
                let noise = dither.then_some(noise);
                let (side, slot_h) = if slot == 0 { (0, 0) } else { (2, POSITION_H) };
                let filter = |row: &Row| {
                    let mut center = row.cells(1, noise);
                    for edge in [0, width - 1] {
                        if let Some(flags) =
                            edge.checked_sub(x).and_then(|i| center.flags.get_mut(i))
                        {
                            *flags &= !FILTER_H_FLAG;
                        }
                    }
                    interpolate(
                        &center,
                        &row.cells(side, noise),
                        FILTER_H_FLAG,
                        POSITION_H,
                        slot_h,
                    )
                };
                let mut cells = filter(&current);
                if let Some(previous) = &previous {
                    let previous = filter(previous);
                    cells = interpolate(&cells, &previous, FILTER_V_FLAG, POSITION_V, slot_v);
                }
                let [r, g, b] = &cells.rgb;
                for (((pixel, &r), &g), &b) in output
                    .iter_mut()
                    .skip(slot)
                    .step_by(slots)
                    .zip(r)
                    .zip(g)
                    .zip(b)
                {
                    *pixel =
                        PixelCode(black | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b));
                }
            }
            x += count;
        }
        self.random = random;
        self.dot = u16::try_from(x * slots).unwrap_or(u16::MAX);
    }
}
