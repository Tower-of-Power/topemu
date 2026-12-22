// SPDX-License-Identifier: MPL-2.0
//! Line RAM write wiring and live DAC lookup (quirks 5 and 10).

use crate::{Beam, Maria};

/// Five-bit cells per Line RAM bank.
pub const LINE_CELLS: usize = 160;
/// First dot of the 160-wide picture. Each column is two dots.
pub const ACTIVE_DOT: u16 = 134;

/// Two Line RAM banks in physical bank order. Initialize both to zero and
/// save them separately from the scalar [`Maria`] state.
pub type LineRam = [[u8; LINE_CELLS]; 2];

/// Same physical banks as [`LineRam`], addressed as a contiguous block.
pub type PackedLineRam = [u8; 2 * LINE_CELLS];

const SYNC_START: u16 = 27;
const SYNC_END: u16 = 109;

/// Chip-level digital output for a native MARIA dot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ColourCode {
    /// Post-colour-kill hue/luminance byte.
    pub dac: u8,
    /// Horizontal or vertical blanking.
    pub blank: bool,
    /// Driven horizontal border, including forced black.
    pub border: bool,
    /// Chroma suppressed by CTRL on a driven dot.
    pub colour_kill: bool,
}

impl ColourCode {
    /// Canonical blank, with no driven colour or other flags.
    pub const BLANK: Self = Self {
        dac: 0,
        blank: true,
        border: false,
        colour_kill: false,
    };
}

/// A timestamped run of native dots within one scanline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RasterSpan {
    /// Absolute chip timestamp of the first dot.
    pub start_dot: u64,
    /// Raster coordinate of the first dot.
    pub beam: Beam,
    /// Length on the native dot grid.
    pub dots: u16,
    /// DAC byte and raster flags for the run.
    pub code: ColourCode,
}

impl Maria {
    /// Render a quiet run from `beam` in the caller's pixel encoding.
    /// This does not consume any clocks. The caller advances with
    /// [`Self::skip_quiet`] and splits at line and chip event boundaries.
    ///
    /// # Panics
    /// Panics if the output extends past the end of the line.
    pub fn render_quiet<T: Copy>(
        &self,
        cells: &[u8; LINE_CELLS],
        beam: Beam,
        mut out: &mut [T],
        encode: impl Fn(ColourCode) -> T,
    ) {
        assert!(usize::from(beam.dot) + out.len() <= usize::from(crate::LINE_DOTS));
        if self.vblank(beam.line) {
            out.fill(encode(ColourCode::BLANK));
            return;
        }
        let mut x = beam.dot;
        if x < ACTIVE_DOT {
            let border = encode(self.driven(
                if self.ctrl & 8 == 0 {
                    0
                } else {
                    self.colours[0]
                },
                true,
            ));
            for (end, code) in [
                (SYNC_START, border),
                (SYNC_END, encode(ColourCode::BLANK)),
                (ACTIVE_DOT, border),
            ] {
                let count = usize::from(end.saturating_sub(x)).min(out.len());
                out[..count].fill(code);
                out = &mut out[count..];
                x += u16::try_from(count).unwrap_or_default();
            }
        }
        if out.is_empty() {
            return;
        }
        let x = usize::from(x - ACTIVE_DOT);
        let code = |cell, right| encode(self.driven(self.cell_dac(cell, right), false));
        // A register strobe can end the run after either half of a cell.
        let first = x / 2;
        let tail = if x & 1 == 0 {
            &cells[first..]
        } else {
            out[0] = code(cells[first] & 31, true);
            out = &mut out[1..];
            &cells[first + 1..]
        };
        let pair_count = out.len() / 2;
        let mut pairs = out.chunks_exact_mut(2);
        if pairs.len() >= 32 {
            let palette: [[T; 2]; 32] = core::array::from_fn(|i| {
                let cell = u8::try_from(i).unwrap_or_default();
                [code(cell, false), code(cell, true)]
            });
            for (pair, &cell) in pairs.by_ref().zip(tail) {
                pair.copy_from_slice(&palette[usize::from(cell & 31)]);
            }
        } else {
            for (pair, &cell) in pairs.by_ref().zip(tail) {
                pair.copy_from_slice(&[code(cell & 31, false), code(cell & 31, true)]);
            }
        }
        if let [last] = pairs.into_remainder() {
            *last = code(tail[pair_count] & 31, false);
        }
    }

    pub(crate) fn scan_out(&self, ram: &PackedLineRam, dot: u16) -> ColourCode {
        let border = dot < ACTIVE_DOT;
        let dac = match dot {
            SYNC_START..SYNC_END => return ColourCode::BLANK,
            _ if border && self.ctrl & 8 == 0 => 0,
            _ if border => self.colours[0],
            _ => {
                let x = usize::from(dot - ACTIVE_DOT);
                let cell = ram[usize::from(self.raster.display_bank) * LINE_CELLS + x / 2] & 31;
                self.cell_dac(cell, x & 1 != 0)
            }
        };
        self.driven(dac, border)
    }

    fn cell_dac(&self, cell: u8, right: bool) -> u8 {
        let index = palette_index(cell, self.ctrl & 3, right);
        self.colours[usize::from(if index.trailing_zeros() >= 2 {
            0
        } else {
            index
        })]
    }

    fn driven(&self, dac: u8, border: bool) -> ColourCode {
        let colour_kill = self.ctrl & 0x80 != 0;
        ColourCode {
            dac: if colour_kill { dac & 15 } else { dac },
            blank: false,
            border,
            colour_kill,
        }
    }

    pub(crate) fn draw_byte(&mut self, ram: &mut PackedLineRam, value: u8) {
        let (cells, count) = byte_cells(self.dma.object.palette, self.wide_cells, value);
        for &cell in &cells[..count] {
            self.write_cell(ram, cell);
        }
    }

    fn write_cell(&mut self, ram: &mut PackedLineRam, cell: u8) {
        if cell & 3 != 0 || self.ctrl & 4 != 0 {
            let x = usize::from(self.dma.object.hpos);
            if x < LINE_CELLS {
                ram[usize::from(!self.raster.display_bank) * LINE_CELLS + x] = cell;
            }
        }
        self.dma.object.hpos = self.dma.object.hpos.wrapping_add(1);
    }
}

/// The cells one graphics byte builds under header palette `palette` and
/// write mode `wide`, left to right, with how many are used (quirk 5).
#[must_use]
pub const fn byte_cells(palette: u8, wide: bool, value: u8) -> ([u8; 4], usize) {
    let palette = palette << 2;
    if wide {
        let left = (palette & 16) | (value & 0b1100) | (value >> 6);
        let right = (palette & 16) | ((value & 3) << 2) | ((value >> 4) & 3);
        ([left, right, 0, 0], 2)
    } else {
        (
            [
                palette | (value >> 6),
                palette | ((value >> 4) & 3),
                palette | ((value >> 2) & 3),
                palette | (value & 3),
            ],
            4,
        )
    }
}

/// The colour register index one dot of a stored cell selects under RM
/// `mode`. An index with both low bits clear means BACKGRND (quirk 5).
#[must_use]
pub const fn palette_index(cell: u8, mode: u8, right: bool) -> u8 {
    let pair = if right { cell } else { cell >> 1 };
    match mode {
        2 => (cell & 16) | ((pair & 1) << 1) | ((pair >> 2) & 1),
        3 => (cell & 0b1_1100) | ((pair & 1) << 1),
        _ => cell,
    }
}

#[cfg(test)]
mod tests {
    use super::{byte_cells, palette_index};

    #[test]
    fn cells_and_dots_follow_the_write_and_read_mode_tables() {
        assert_eq!(byte_cells(5, false, 0b0001_1011), ([20, 21, 22, 23], 4));
        assert_eq!(
            byte_cells(5, true, 0b0110_1100),
            ([0b1_1101, 0b1_0010, 0, 0], 2)
        );
        // 320B: C4 0 0 C1 C3 left, C4 0 0 C0 C2 right.
        assert_eq!(palette_index(0b1_0110, 2, false), 0b1_0010);
        assert_eq!(palette_index(0b1_0110, 2, true), 0b1_0001);
    }
}
