// SPDX-License-Identifier: MPL-2.0
//! Read-only PC Engine video snapshots and the opt-in per-line raster log
//! (ADR-0033, #597).
//!
//! The snapshot holds the raw memories and registers of one VDC and the shared
//! VCE, plus the `SuperGrafx` VPC. The decoders here are pure functions over
//! that data and follow the chip model in `top-huc6270`.

use alloc::{boxed::Box, vec::Vec};

/// VRAM words populated on a PC Engine VDC.
pub const PCE_VIDEO_VRAM_WORDS: usize = 0x8000;
/// Sprite entries in the SATB.
pub const PCE_VIDEO_SPRITES: usize = 64;
/// Sprite cells of 16 pixels that one line can show.
pub const PCE_VIDEO_CELLS_PER_LINE: u8 = 16;
/// Lines the viewers show at most, the longer VCE field.
pub const PCE_VIDEO_MAX_LINES: u16 = 263;

/// The `HuC6202` window and priority registers of a `SuperGrafx`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceVpcRegisters {
    /// Window 1 and 2 widths, `$0A`/`$0B` and `$0C`/`$0D`.
    pub widths: [u16; 2],
    /// Priority bytes `$08` and `$09`.
    pub priority: [u8; 2],
    /// The VDC (0 or 1) receiving ST0, ST1 and ST2.
    pub st_target: u8,
    /// Full-line VCE dot of the next sample.
    pub next_x: u16,
}

/// Raster position at the cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceVideoBeam {
    pub field: u64,
    /// VCE line.
    pub line: u16,
    /// Master clocks since the line origin.
    pub h: u16,
    /// The VDC raster counter before the comparator's `$40` bias.
    pub relative_line: u16,
    pub vertical_display: bool,
    pub burst: bool,
    /// Master clocks per dot.
    pub divider: u8,
    pub frame_lines: u16,
}

/// One SATB entry, decoded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceSprite {
    /// SATB words.
    pub words: [u16; 4],
    /// Screen position of the top left pixel.
    pub x: i16,
    pub y: i16,
    /// The 11-bit pattern code. Bit 0 picks the plane pair in 2-bit mode.
    pub pattern: u16,
    pub palette: u8,
    /// Above the background of the same VDC.
    pub foreground: bool,
    pub width: u8,
    pub height: u8,
    pub flip_x: bool,
    pub flip_y: bool,
}

impl PceSprite {
    #[must_use]
    pub fn decode(words: [u16; 4]) -> Self {
        let [y, x, pattern, attribute] = words;
        let coordinate =
            |word: u16, bias: i16| i16::from_le_bytes((word & 1023).to_le_bytes()) - bias;
        Self {
            words,
            x: coordinate(x, 32),
            y: coordinate(y, 64),
            pattern: pattern & 0x07ff,
            palette: attribute.to_le_bytes()[0] & 15,
            foreground: attribute & 0x80 != 0,
            width: if attribute & 0x100 == 0 { 16 } else { 32 },
            height: [16, 32, 64, 64][usize::from((attribute >> 12) & 3)],
            flip_x: attribute & 0x800 != 0,
            flip_y: attribute & 0x8000 != 0,
        }
    }

    /// The first 16×16 cell of the sprite, after the size bits mask the code.
    #[must_use]
    pub const fn base_cell(&self) -> u16 {
        let height = match self.height {
            16 => 0,
            32 => 2,
            _ => 6,
        };
        let wide = if self.width == 32 { 1 } else { 0 };
        (self.pattern >> 1) & !(wide | height)
    }

    /// Cells of 16 pixels the sprite takes on a line it covers.
    #[must_use]
    pub const fn cells(&self) -> u8 {
        self.width / 16
    }

    /// Whether the sprite covers display line `line`.
    #[must_use]
    pub fn covers(&self, line: u16) -> bool {
        let row = i32::from(line) - i32::from(self.y);
        (0..i32::from(self.height)).contains(&row)
    }
}

/// What the sprite search does on one display line.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PceLineLoad {
    /// Sprites with a cell on the line, one bit per SATB entry.
    pub sprites: u64,
    /// Entries that lost at least one cell to the 16-cell limit.
    pub dropped: u64,
    /// Cells wanted, including the dropped ones.
    pub cells: u8,
}

impl PceLineLoad {
    #[must_use]
    pub const fn overflow(&self) -> bool {
        self.dropped != 0
    }
}

/// One VDC and the shared VCE at the debugger cut.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PceVideoDebug {
    /// The VDC shown, 0 or 1.
    pub chip: u8,
    /// VDCs fitted: 2 on a `SuperGrafx`.
    pub chips: u8,
    pub registers: [u16; 32],
    pub selected_register: u8,
    pub status: u8,
    pub vram: Box<[u16]>,
    pub satb: Box<[u16]>,
    pub palette: Box<[u16]>,
    pub vce_control: u8,
    pub palette_address: u16,
    pub beam: PceVideoBeam,
    pub vpc: Option<PceVpcRegisters>,
}

impl PceVideoDebug {
    fn register(&self, index: usize) -> u16 {
        self.registers[index]
    }

    /// Programmed BAT size in tiles.
    #[must_use]
    pub fn bat_size(&self) -> (u16, u16) {
        let mwr = self.register(9);
        (
            [32, 64, 128, 128][usize::from((mwr >> 4) & 3)],
            if mwr & 0x40 == 0 { 32 } else { 64 },
        )
    }

    /// Tile number and palette of BAT cell `(x, y)`.
    #[must_use]
    pub fn bat_entry(&self, x: u16, y: u16) -> Option<(u16, u8)> {
        let (width, height) = self.bat_size();
        if x >= width || y >= height {
            return None;
        }
        let word = *self
            .vram
            .get(usize::from(y) * usize::from(width) + usize::from(x))?;
        Some((word & 0x0fff, word.to_be_bytes()[0] >> 4))
    }

    /// The background fetches only one plane pair.
    #[must_use]
    pub fn background_two_bit(&self) -> bool {
        self.register(9) & 3 == 3
    }

    /// Sprites fetch only the plane pair chosen by pattern bit 0.
    #[must_use]
    pub fn sprites_two_bit(&self) -> bool {
        (self.register(9) >> 2) & 3 == 1
    }

    fn word(&self, address: usize) -> u16 {
        self.vram.get(address).copied().unwrap_or(0)
    }

    /// Color indices of one background tile row, or `None` past the VRAM.
    #[must_use]
    pub fn tile_row(&self, tile: u16, row: u8) -> Option<[u8; 8]> {
        let offset = usize::from(tile) * 16 + usize::from(row & 7);
        let [p0, p1] = self.vram.get(offset)?.to_le_bytes();
        let [p2, p3] = if self.background_two_bit() {
            [0, 0]
        } else {
            self.vram.get(offset + 8)?.to_le_bytes()
        };
        Some(core::array::from_fn(|x| {
            let shift = 7 - x;
            ((p0 >> shift) & 1)
                | (((p1 >> shift) & 1) << 1)
                | (((p2 >> shift) & 1) << 2)
                | (((p3 >> shift) & 1) << 3)
        }))
    }

    /// Color indices of one 16×16 sprite cell row. `pair` picks the second
    /// plane pair and applies in 2-bit mode only.
    #[must_use]
    pub fn sprite_cell_row(&self, cell: u16, row: u8, pair: bool) -> [u8; 16] {
        let base = usize::from(cell) * 64 + usize::from(row & 15);
        let planes = if self.sprites_two_bit() {
            let base = base + if pair { 32 } else { 0 };
            [self.word(base), self.word(base + 16), 0, 0]
        } else {
            core::array::from_fn(|plane| self.word(base + 16 * plane))
        };
        core::array::from_fn(|x| {
            let shift = 15 - x;
            planes.iter().enumerate().fold(0, |color, (plane, word)| {
                color | ((((word >> shift) & 1).to_le_bytes()[0]) << plane)
            })
        })
    }

    #[must_use]
    pub fn sprite(&self, index: usize) -> Option<PceSprite> {
        let start = index.checked_mul(4)?;
        Some(PceSprite::decode(
            self.satb.get(start..start + 4)?.try_into().ok()?,
        ))
    }

    /// Color index of a sprite's pixel at `(x, y)` inside its own box.
    #[must_use]
    pub fn sprite_pixel(&self, sprite: &PceSprite, x: u8, y: u8) -> u8 {
        if x >= sprite.width || y >= sprite.height {
            return 0;
        }
        let x = if sprite.flip_x {
            sprite.width - 1 - x
        } else {
            x
        };
        let y = if sprite.flip_y {
            sprite.height - 1 - y
        } else {
            y
        };
        let cell = sprite.base_cell() + 2 * u16::from(y >> 4) + u16::from(x >> 4);
        self.sprite_cell_row(cell, y & 15, sprite.pattern & 1 != 0)[usize::from(x & 15)]
    }

    /// Lines the programmed vertical display covers.
    #[must_use]
    pub fn display_lines(&self) -> u16 {
        ((self.register(13) & 0x1ff) + 1).min(PCE_VIDEO_MAX_LINES)
    }

    /// Visible dots per line.
    #[must_use]
    pub fn display_width(&self) -> u16 {
        ((self.register(11) & 0x7f) + 1) * 8
    }

    /// Sprite cell selection on display line `line`, in SATB order. The fetch
    /// budget of a short blanking period can drop more cells than this.
    #[must_use]
    pub fn line_load(&self, line: u16) -> PceLineLoad {
        let mut load = PceLineLoad::default();
        for index in 0..PCE_VIDEO_SPRITES {
            let Some(sprite) = self.sprite(index).filter(|sprite| sprite.covers(line)) else {
                continue;
            };
            for _ in 0..sprite.cells() {
                if load.cells < PCE_VIDEO_CELLS_PER_LINE {
                    load.sprites |= 1 << index;
                } else {
                    load.dropped |= 1 << index;
                }
                load.cells = load.cells.saturating_add(1);
            }
        }
        load
    }

    /// The 9-bit GRB color of palette entry `index` as RGB.
    #[must_use]
    pub fn rgb(&self, index: usize) -> [u8; 3] {
        pce_rgb(self.palette.get(index).copied().unwrap_or(0))
    }
}

/// Expand a VCE `G:R:B` 3-3-3 color.
#[must_use]
pub fn pce_rgb(word: u16) -> [u8; 3] {
    let expand = |shift: u16| {
        let v = ((word >> shift) & 7).to_le_bytes()[0];
        (v << 5) | (v << 2) | (v >> 1)
    };
    [expand(3), expand(6), expand(0)]
}

/// One line of the raster log.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PceRasterLine {
    /// VCE line.
    pub line: u16,
    /// Registers at the start of the line.
    pub rcr: u16,
    pub cr: u16,
    pub bxr: u16,
    pub byr: u16,
    pub relative_line: u16,
    pub display: bool,
    pub burst: bool,
    /// Status bits raised during the line. Only enabled sources raise.
    pub status: u8,
    /// Master clocks into the line when the raster compare raised.
    pub rcr_dot: Option<u16>,
    /// Words written by the SATB transfer, VRAM DMA and the CPU port.
    pub satb_words: u16,
    pub vram_dma_words: u16,
    pub cpu_words: u16,
}

/// The lines of one field for both VDCs. The second list is empty without a
/// second VDC.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PceRasterField {
    pub field: u64,
    pub lines: [Vec<PceRasterLine>; 2],
}

/// The opt-in raster log: the preceding field and the one in progress.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PceRasterLog {
    /// Oldest first.
    pub fields: Vec<PceRasterField>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn view() -> PceVideoDebug {
        PceVideoDebug {
            chip: 0,
            chips: 1,
            registers: [0; 32],
            selected_register: 0,
            status: 0,
            vram: vec![0; PCE_VIDEO_VRAM_WORDS].into_boxed_slice(),
            satb: vec![0; 256].into_boxed_slice(),
            palette: vec![0; 512].into_boxed_slice(),
            vce_control: 0,
            palette_address: 0,
            beam: PceVideoBeam {
                field: 0,
                line: 0,
                h: 0,
                relative_line: 0,
                vertical_display: false,
                burst: false,
                divider: 4,
                frame_lines: 262,
            },
            vpc: None,
        }
    }

    #[test]
    fn the_seventeenth_cell_on_a_line_is_dropped_in_satb_order() {
        let mut view = view();
        // Nine 32-wide sprites on display line 0: 18 cells.
        for index in 0..9 {
            view.satb[index * 4] = 64;
            view.satb[index * 4 + 3] = 0x100;
        }
        let load = view.line_load(0);
        assert_eq!(load.cells, 18);
        assert_eq!(load.sprites, 0xff);
        assert_eq!(load.dropped, 0x100);
        assert!(load.overflow());
        assert_eq!(view.line_load(16), PceLineLoad::default());
    }

    #[test]
    fn a_sprite_decodes_position_size_and_flips() {
        let sprite = PceSprite::decode([64 + 8, 32 + 4, 0x7ff, 0xb985]);
        assert_eq!((sprite.x, sprite.y), (4, 8));
        assert_eq!((sprite.width, sprite.height), (32, 64));
        assert!(sprite.flip_x && sprite.flip_y && sprite.foreground);
        assert_eq!(sprite.palette, 5);
        assert_eq!(sprite.base_cell(), 0x3f8);
    }

    #[test]
    fn tiles_and_colors_follow_the_planar_layout() {
        let mut view = view();
        view.vram[16] = 0x0180;
        view.vram[24] = 0x0001;
        assert_eq!(view.tile_row(1, 0), Some([1, 0, 0, 0, 0, 0, 0, 6]));
        // G=7, R=0, B=1.
        assert_eq!(pce_rgb(0x1c1), [0, 255, 36]);
    }
}
