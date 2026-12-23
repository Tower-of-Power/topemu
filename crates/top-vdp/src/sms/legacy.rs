// SPDX-License-Identifier: MPL-2.0
//! The four standard TMS9918 picture modes on Sega's native 8-bit VDPs.
//!
//! Legacy graphics (M4 clear) and the GG legacy palette. Citations refer to the numbered references in `crates/top-vdp/src/sms/mod.rs`.
//!
//! #### Legacy graphics (M4 clear)
//!
//! Names below follow TI. The numbers follow `MacDonald` (Graphics I = 0, Text = 1). The SMS Power! wiki also uses the MSX numbering Text = 0, Graphics I = 1. Read the bits left to right as **R1.D3, R0.D1, R1.D4**. The SMS register table above uses M3, M2, M1. TI calls the same positions M2, M3, M1 in the `discrete VDP` (`crates/top-vdp/src/ti.rs`). All three Sega families generate the four standard modes. \[5] §§2.2, 2.4 (`official` for the parent chip), \[6] §§6, 14 and \[10] (`single-source` for Sega mode decode).
//!
//! | R1.D3 R0.D1 R1.D4 | Mode | Background and sprite behaviour | Evidence |
//! |---|---|---|---|
//! | 000 | Graphics I | 32 × 24 names. Each selects an 8 × 8 one-bit pattern. Groups of eight pattern numbers share a colour byte, foreground in its high nibble and background in its low nibble. Sprites enabled. | \[5] §2.4.1 (`official`), \[6] §6 (`single-source` on Sega) |
//! | 001 | Text | 40 × 24 names, six leftmost pattern bits on each of eight rows. The 240-pixel text field leaves horizontal margins. R7 high/low nibbles select the global foreground/background. No sprites. | \[5] §2.4.4 (`official`), \[6] §6 (`single-source` on Sega) |
//! | 010 | Graphics II | 32 × 24 names. Each third of the picture (64 lines) can select a separate 256-pattern page. Each eight-pixel pattern row gets its own colour byte. Sprites enabled. | \[5] §2.4.2 (`official`), \[6] §6 (`single-source` on Sega) |
//! | 100 | Multicolour | 32 × 24 names divide into 4 × 4 solid blocks. One byte supplies left/right colour nibbles. Within a pattern, the byte index is (screen line divided by four) modulo eight. Sprites enabled. | \[5] §2.4.3 (`official`), \[6] §6 (`single-source` on Sega) |
//!
//! In standard TI modes, R2 D3–0 select name base A13–10. R3 supplies colour base A13–6 in Graphics I. R4 D2–0 select pattern base A13–11 in Graphics I, Text and Multicolour. In Graphics II, R3 D7 and R4 D2 select A13 independently for the colour and pattern tables. The ordinary full-size layout sets the lower seven R3 bits and lower two R4 bits to one. R5 D6–0 select SAT A13–7, R6 D2–0 select sprite patterns A13–11. R7 low is the backdrop, high is used for text. Scroll registers have no normal TI scroll function. R0.D3 can still shift sprites left eight on Sega. Undocumented masks and mixed modes are tracked in [U-0408]. \[5] §§2.2.3–9, 3.2 (`official`), \[6] §§7, 15 (`single-source` for Sega differences).
//!
//! A legacy SAT has 32 four-byte records (Y, X, pattern, colour/early clock). At most four sprites occupy a line. Stored Y is one less than the first line and $D0 ends the list. The colour nibble is uniform for all set pattern bits. Colour zero is transparent. The record's D7 shifts that sprite left 32, distinct from the Sega global shift. R1.D1 selects 8 × 8 or 16 × 16, D0 doubles the dimensions. In 16 × 16 the aligned four pattern indices run top-left, bottom-left, top-right, bottom-right. On TI silicon, overlapping set pattern bits can flag a collision even for transparent-colour sprites or sprites outside the screen. Whether Sega reproduces those cases in legacy modes is [U-0406]. TI reports the first excluded fifth sprite's number in status D4–0. See the status section for the distinction on Sega. \[5] §§2.3, 2.4.5 (`official`), \[41] (`single-source` on Sega).
//!
//! **Legacy palette.** SMS1 and SMS2 map legacy indices 0–F to the following SMS RGB codes in hex: 00, 00, 08, 0C, 10, 30, 01, 3C, 02, 03, 05, 0F, 04, 33, 15, 3F. Index 0 has transparency/backdrop semantics. CRAM writes can prepare a later Mode 4 palette without changing these fixed colours. On GG, `MacDonald` reports that background and sprites use programmable CRAM entries $10–1F in both cartridge modes and require palette initialization. Thus a black picture is compatible with working legacy rendering. The demo uses the programmable GG palette. The fixed-palette GG model and a distinguishing test are in [U-0404]. \[11], \[45], \[44] (`consensus` for the SMS map), \[6] §14, \[12], \[13] (`single-source` for GG routing).
//!
//! [U-0404]: archived source
//! [U-0406]: archived source
//! [U-0408]: archived source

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

#[derive(Clone, Copy)]
struct Cell {
    bits: u8,
    colours: u8,
}

pod_struct!(Cell { 1 => bits: u8, 2 => colours: u8 });

impl Cell {
    /// No cell fetched yet: every pixel takes the background colour. A line
    /// also starts here, because its first cell is fetched at the first
    /// output dot (U-0400).
    const EMPTY: Self = Self {
        bits: 0,
        colours: 0,
    };
}

impl Default for Cell {
    #[inline]
    fn default() -> Self {
        Self::EMPTY
    }
}

#[derive(Clone, Copy)]
struct Sprite {
    x: i16,
    zoom: bool,
    colour: u8,
    bits: u16,
}

pod_struct!(Sprite { 1 => x: i16, 2 => zoom: bool, 3 => colour: u8 => 0..16, 4 => bits: u16 });

impl Default for Sprite {
    #[inline]
    fn default() -> Self {
        Self::EMPTY
    }
}

impl Sprite {
    /// An unfilled evaluation slot. A clear pattern row covers no pixel and
    /// colour 0 is transparent, so the position and zoom have no effect.
    const EMPTY: Self = Self {
        x: 0,
        zoom: false,
        colour: 0,
        bits: 0,
    };

    fn covers(self, x: i16) -> bool {
        picture::sprite_covers(self.bits, x, self.x, self.zoom)
    }
}

#[derive(Clone, Copy)]
struct SpriteLine {
    rows: [Sprite; SPRITE_LIMIT],
    fifth: Option<u8>,
}

pod_struct!(SpriteLine { 1 => rows: [Sprite; SPRITE_LIMIT], 2 => fifth: Option<u8> });

impl Default for SpriteLine {
    #[inline]
    fn default() -> Self {
        Self::EMPTY
    }
}

impl SpriteLine {
    /// A line with no selected sprite and no fifth-sprite overflow.
    const EMPTY: Self = Self {
        rows: [Sprite::EMPTY; SPRITE_LIMIT],
        fifth: None,
    };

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

#[derive(Clone, Copy)]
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
    /// Cold state. The internal latches have no measured cold value
    /// (U-0403), so these are the deterministic seeds of that entry.
    pub(super) const POWER_ON: Self = Self {
        // Both modes are decoded again before use: `mode` at dot 0 of the
        // first line, `next_mode` at each line event.
        mode: Mode::Mode4,
        next_mode: Mode::Mode4,
        // Mode bits that select the height while M4 is clear, taken when
        // software clears it. Zero is the 192-line picture.
        previous_mode4_bits: 0,
        // Nothing has been evaluated or fetched yet.
        current_sprites: SpriteLine::EMPTY,
        next_sprites: SpriteLine::EMPTY,
        cell: Cell::EMPTY,
    };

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

impl Default for Picture {
    #[inline]
    fn default() -> Self {
        Self::POWER_ON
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
