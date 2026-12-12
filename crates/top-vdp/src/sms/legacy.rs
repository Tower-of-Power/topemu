// SPDX-License-Identifier: MPL-2.0
//! The four standard TMS9918 picture modes on Sega's native 8-bit VDPs.

use top_state::{pod_enum, pod_struct};

use super::raster::STATUS_DOT;
use super::render::{FIRST_X_DOT, VideoSignal, vertical_blank};
use super::{FrameIrq, Revision, Vdp};
use crate::legacy_picture as picture;

const PALETTE: [u8; 16] = [
    0x00, 0x00, 0x08, 0x0c, 0x10, 0x30, 0x01, 0x3c, 0x02, 0x03, 0x05, 0x0f, 0x04, 0x33, 0x15, 0x3f,
];
const HEIGHT: u16 = 192;
const TEXT_MARGIN: u16 = 8;
const SPRITE_LIMIT: usize = 4;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Mode {
    #[default]
    Mode4,
    GraphicsI,
    Text,
    GraphicsII,
    Multicolor,
    Unsupported,
}

pod_enum!(Mode: u8 {
    Mode4 = 0, GraphicsI = 1, Text = 2, GraphicsII = 3, Multicolor = 4, Unsupported = 5,
});

impl Mode {
    pub(super) const fn select(registers: &[u8; 11]) -> Self {
        let [r0, r1, ..] = *registers;
        if r0 & 4 != 0 {
            return Self::Mode4;
        }
        match (r0 & 2, r1 & 0x18) {
            (0, 0) => Self::GraphicsI,
            (0, 0x10) => Self::Text,
            (2, 0) => Self::GraphicsII,
            (0, 8) => Self::Multicolor,
            _ => Self::Unsupported,
        }
    }

    fn has_sprites(self) -> bool {
        matches!(self, Self::GraphicsI | Self::GraphicsII | Self::Multicolor)
    }

    fn cell(self, x: u16) -> Option<(u16, u16)> {
        if self == Self::Text {
            (TEXT_MARGIN..TEXT_MARGIN + 240)
                .contains(&x)
                .then(|| ((x - TEXT_MARGIN) / 6, (x - TEXT_MARGIN) % 6))
        } else {
            Some((x / 8, x % 8))
        }
    }

    fn fetch(self, vram: &[u8], r: &[u8; 11], y: u16, column: u16) -> Cell {
        let columns = if self == Self::Text { 40 } else { 32 };
        let name_base = usize::from(r[2] & 15) << 10;
        let name = vram[picture::name_address(name_base, columns, y, column)];
        let row = y % 8;
        let pattern_base = usize::from(r[4] & 7) << 11;
        let (bits, colours) = match self {
            Self::GraphicsI => (
                vram[picture::pattern_row_address(pattern_base, name, row)],
                vram[picture::graphics_i_colour_address(usize::from(r[3]) << 6, name)],
            ),
            Self::Text => (
                vram[picture::pattern_row_address(pattern_base, name, row)],
                0,
            ),
            Self::GraphicsII => {
                // U-0408: use the TI address gates for nonstandard masks
                // pending per-chip Sega fetch traces.
                let pattern_mask = (usize::from(r[4] & 3) << 11) | 0x7ff;
                let colour_mask = (usize::from(r[3] & 0x7f) << 6) | 0x3f;
                let pattern =
                    picture::graphics_ii_row_address(pattern_base & 0x2000, pattern_mask, name, y);
                let colour_base = usize::from(r[3] & 0x80) << 6;
                let colour = picture::graphics_ii_row_address(colour_base, colour_mask, name, y);
                (vram[pattern], vram[colour])
            }
            Self::Multicolor => (
                picture::MULTICOLOR_BITS,
                vram[picture::multicolor_row_address(pattern_base, name, y)],
            ),
            Self::Mode4 | Self::Unsupported => unreachable!(),
        };
        Cell { bits, colours }
    }
}

#[derive(Clone, Copy, Default)]
struct Cell {
    bits: u8,
    colours: u8,
}

pod_struct!(Cell { 1 => bits: u8, 2 => colours: u8 });

#[derive(Clone, Copy, Default)]
struct Sprite {
    x: i16,
    zoom: bool,
    colour: u8,
    bits: u16,
}

pod_struct!(Sprite { 1 => x: i16, 2 => zoom: bool, 3 => colour: u8 => 0..16, 4 => bits: u16 });

impl Sprite {
    fn covers(self, x: i16) -> bool {
        picture::sprite_covers(self.bits, x, self.x, self.zoom)
    }
}

#[derive(Clone, Copy, Default)]
struct SpriteLine {
    rows: [Sprite; SPRITE_LIMIT],
    fifth: Option<u8>,
}

pod_struct!(SpriteLine { 1 => rows: [Sprite; SPRITE_LIMIT], 2 => fifth: Option<u8> });

impl SpriteLine {
    fn fetch(vram: &[u8], r: &[u8; 11], y: u16) -> Self {
        let sat = usize::from(r[5] & 0x7f) << 7;
        let patterns = usize::from(r[6] & 7) << 11;
        let large = r[1] & 2 != 0;
        let zoom = r[1] & 1 != 0;
        let y = y.to_le_bytes()[0];
        let mut line = Self::default();
        let mut rows = line.rows.iter_mut();
        for index in 0..32_u8 {
            let address = sat + usize::from(index) * 4;
            let [raw_y, x, pattern, attributes] = vram[address..address + 4].try_into().unwrap();
            if raw_y == 0xd0 {
                break;
            }
            let Some(row) = picture::sprite_row(y, raw_y, large, zoom) else {
                continue;
            };
            let Some(sprite) = rows.next() else {
                line.fifth = Some(index);
                break;
            };
            let x = i16::from(x)
                - 32 * i16::from(attributes & 0x80 != 0)
                - 8 * i16::from(r[0] & 8 != 0);
            *sprite = Sprite {
                x,
                zoom,
                colour: attributes & 15,
                bits: picture::sprite_row_bits(
                    |address| vram[address],
                    patterns,
                    pattern,
                    row,
                    large,
                ),
            };
        }
        line
    }

    fn valid(self) -> bool {
        self.fifth.is_none_or(|index| (4..32).contains(&index))
            && self
                .rows
                .iter()
                .all(|sprite| (-40..256).contains(&sprite.x))
    }

    fn collision(self, x: i16) -> bool {
        self.rows
            .iter()
            .filter(|sprite| sprite.covers(x))
            .nth(1)
            .is_some()
    }

    fn pixel(self, x: u16) -> Option<u8> {
        let x = i16::try_from(x).unwrap();
        self.rows
            .iter()
            .find(|sprite| sprite.colour != 0 && sprite.covers(x))
            .map(|sprite| sprite.colour)
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Picture {
    pub(super) mode: Mode,
    pub(super) next_mode: Mode,
    pub(super) previous_mode4_bits: u8,
    current_sprites: SpriteLine,
    next_sprites: SpriteLine,
    cell: Cell,
}

pod_struct!(Picture {
    1 => mode: Mode, 2 => next_mode: Mode, 3 => previous_mode4_bits: u8 => 0..8,
    4 => current_sprites: SpriteLine, 5 => next_sprites: SpriteLine, 6 => cell: Cell,
});

impl Picture {
    pub(super) fn from_v1(registers: &[u8; 11]) -> Self {
        let next_mode = Mode::select(registers);
        // Old states have no legacy cell or row latch. Finish any partial
        // legacy line blank, then start with the decoded mode on the next line.
        let mode = if next_mode == Mode::Mode4 {
            Mode::Mode4
        } else {
            Mode::Unsupported
        };
        Self {
            mode,
            next_mode,
            ..Self::default()
        }
    }

    pub(super) fn valid(self) -> bool {
        self.current_sprites.valid() && self.next_sprites.valid()
    }
}

impl Vdp {
    pub(super) fn mode4_bits(&self) -> u8 {
        let [r0, r1, ..] = self.state.registers;
        if r0 & 4 != 0 {
            (r0 & 2) | ((r1 >> 4) & 1) | ((r1 >> 1) & 4)
        } else {
            self.state.legacy.previous_mode4_bits
        }
    }

    pub(super) fn start_picture_line(&mut self, first: bool) {
        let legacy = &mut self.state.legacy;
        legacy.mode = if first {
            Mode::select(&self.state.registers)
        } else {
            legacy.next_mode
        };
        legacy.current_sprites = core::mem::take(&mut legacy.next_sprites);
        legacy.cell = Cell::default();
    }

    pub(super) fn step_legacy(&mut self, line: u16, dot: u16) {
        let r = &self.state.registers;
        let gg = self.config.revision == Revision::GameGear3155377;
        let display = r[1] & 0x40 != 0;
        let legacy = &mut self.state.legacy;
        // U-0401: use the existing per-chip line event to sample the mode
        // and prepare the following legacy sprite row.
        if dot == self.config.revision.line_event_dot() {
            legacy.next_mode = Mode::select(r);
            let next_line = (line + 1) % self.config.lines_per_field();
            if next_line < HEIGHT && legacy.next_mode.has_sprites() && (!gg || display) {
                legacy.next_sprites = SpriteLine::fetch(self.vram.bytes(), r, next_line);
            }
        }
        let overflow_dot = if gg {
            self.config.revision.line_event_dot()
        } else {
            STATUS_DOT
        };
        if dot == overflow_dot && (!gg || !matches!(self.state.frame_irq, FrameIrq::Visible)) {
            if let Some(index) = legacy.next_sprites.fifth {
                self.flag_overflow(index);
            }
        }

        let r = &self.state.registers;
        let legacy = &mut self.state.legacy;
        let mode = legacy.mode;
        if line >= HEIGHT || matches!(mode, Mode::Mode4 | Mode::Unsupported) {
            return;
        }
        // U-0400: fetch one complete cell at its first output dot, before
        // CPU transfer service. The fetched bits persist through the cell.
        if let Some((column, 0)) = super::source_x(dot).and_then(|x| mode.cell(x)) {
            legacy.cell = mode.fetch(self.vram.bytes(), r, line, column);
        }
        // U-0406: pattern overlap counts even for transparent colours and
        // clipped pixels. Batch the part left of dot zero at dot zero.
        let lead = if gg { 0 } else { 4 };
        let x = i16::try_from(dot + lead).unwrap() - i16::try_from(FIRST_X_DOT).unwrap();
        if display
            && mode.has_sprites()
            && (legacy.current_sprites.collision(x)
                || dot == 0 && (-40..x).any(|x| legacy.current_sprites.collision(x)))
        {
            self.flag_collision();
        }
    }

    pub(super) fn legacy_signal(&self, line: u16, x: u16) -> VideoSignal {
        let legacy = &self.state.legacy;
        let mode = legacy.mode;
        if mode == Mode::Unsupported {
            return VideoSignal::Blank;
        }
        let r = &self.state.registers;
        let backdrop = r[7] & 15;
        if line < HEIGHT {
            let mut index = backdrop;
            if r[1] & 0x40 != 0 {
                if let Some((_, offset)) = mode.cell(x) {
                    let colours = if mode == Mode::Text {
                        r[7]
                    } else {
                        legacy.cell.colours
                    };
                    let background = picture::glyph_pixel(legacy.cell.bits, colours, offset);
                    index = legacy
                        .current_sprites
                        .pixel(x)
                        .unwrap_or(if background == 0 {
                            backdrop
                        } else {
                            background
                        });
                }
            }
            return self.legacy_palette(index, false);
        }
        let blank = vertical_blank(HEIGHT, self.config.pal);
        if (blank.start + 3..blank.start + 6).contains(&line) {
            VideoSignal::Sync
        } else if blank.contains(&line) {
            VideoSignal::Blank
        } else {
            self.legacy_palette(backdrop, true)
        }
    }

    fn legacy_palette(&self, index: u8, border: bool) -> VideoSignal {
        match (self.config.revision, border) {
            (Revision::GameGear3155377, _) => self.palette_signal(16 + index, border),
            (_, false) => VideoSignal::Active(PALETTE[usize::from(index)]),
            (_, true) => VideoSignal::Border(PALETTE[usize::from(index)]),
        }
    }
}
