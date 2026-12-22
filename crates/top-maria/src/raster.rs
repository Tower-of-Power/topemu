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
    pub(crate) fn scan_out(&self, ram: &LineRam, dot: u16) -> ColourCode {
        let border = dot < ACTIVE_DOT;
        let dac = match dot {
            27..109 => return ColourCode::BLANK,
            _ if border && self.ctrl & 8 == 0 => 0,
            _ if border => self.colours[0],
            _ => {
                let x = usize::from(dot - ACTIVE_DOT);
                let cell = ram[usize::from(self.raster.display_bank)][x / 2] & 31;
                let index = palette_index(cell, self.ctrl & 3, x & 1 != 0);
                let colour = index & 0b11;
                self.colours[usize::from(if colour == 0 { 0 } else { index })]
            }
        };
        let colour_kill = self.ctrl & 0x80 != 0;
        ColourCode {
            dac: if colour_kill { dac & 15 } else { dac },
            blank: false,
            border,
            colour_kill,
        }
    }

    pub(crate) fn draw_byte(&mut self, ram: &mut LineRam, value: u8) {
        let (cells, count) = byte_cells(self.dma.object.palette, self.wide_cells, value);
        for &cell in &cells[..count] {
            self.write_cell(ram, cell);
        }
    }

    fn write_cell(&mut self, ram: &mut LineRam, cell: u8) {
        if cell & 3 != 0 || self.ctrl & 4 != 0 {
            let build = &mut ram[usize::from(!self.raster.display_bank)];
            if let Some(slot) = build.get_mut(usize::from(self.dma.object.hpos)) {
                *slot = cell;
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
