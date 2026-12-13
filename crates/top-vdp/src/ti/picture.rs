// SPDX-License-Identifier: MPL-2.0
//! TI pattern plane and sprite evaluation for the discrete A family. Citations refer to the numbered references in `crates/top-vdp/src/ti.rs`.
//!
//! ### Pattern plane
//!
//! The mode bits below are in **physical register order R1.D3, R0.D1, R1.D4** (TI M2, M3, M1). Mode numbers follow the project's SMS convention. Name entries are single bytes. Pattern bits run most significant first. Transparent pattern pixels reveal the backdrop. \[1] §§2.2–2.4 (`official`), `crates/top-vdp/src/sms/mod.rs` for numbering.
//!
//! | Mode / bits | Display rule | Evidence |
//! |---|---|---|
//! | 0 Graphics I / 000 | 32 × 24 cells. Index pattern by name × 8 + row within tile. One colour byte per group of eight names, indexed by name ÷ 8 (integer). Set bits use high nibble, clear bits low. Sprites enabled. | \[1] §2.4.1 (`official`) |
//! | 1 Text / 001 | 40 × 24 names. Each row emits the left six bits of the eight-bit glyph, with R7 colours. No sprites. TI timing gives 19 dots left border and 25 right, versus 13 and 15 in graphics, so text starts six dots to the right of graphics. | \[1] §2.4.4, table 3-3 (`official`) |
//! | 2 Graphics II / 010 | 32 × 24 cells. With R3 low seven and R4 low two bits set, each 64-line third adds $800 to the pattern and colour offsets. Within the page add name × 8 + (line modulo 8) to each base. One colour byte per eight horizontal pixels. Sprites enabled. | \[1] §2.4.2 (`official`) |
//! | 3 Multicolour / 100 | 32 × 24 names. At pattern base + name × 8 + ((line ÷ 4) modulo 8), high nibble fills four left pixels, low nibble four right pixels, repeated on four lines. Effective background is 64 × 48 blocks. Sprites enabled. | \[1] §2.4.3, fig. 2-14 (`official`) |
//!
//! For partial Graphics II masks, a model of 99xx gates colour byte address lines A12:6 with R3.D6:0 and pattern A12:11 with R4.D1:0. It additionally gates pattern A10:6 with R3.D4:0 on 99xx but leaves them available on 91xx. Young describes the independent pattern page enables. The ordinary full-size layout is unaffected. Mixed mode bits and cross-table coupling on identified Sega boards require a separate test. \[5] lines 229–235, 443–447, \[3] §§3.3, 3.5–7 (`single-source`), [U-0526].
//!
//!
//! [U-0526]: archived source

use top_state::pod_struct;

use super::{ACTIVE_LINES, COLLISION, Error, Event, FRAME, OVERFLOW, TiVdp};
use crate::legacy_picture::{
    MULTICOLOR_BITS, glyph_pixel, graphics_i_colour_address, graphics_ii_row_address,
    multicolor_row_address, name_address, pattern_row_address, sprite_covers, sprite_row,
    sprite_row_bits,
};
use crate::sms::{VideoSample, VideoSignal};

pub(super) const GRAPHICS_START: u16 = 13;
pub(super) const GRAPHICS_WIDTH: u16 = 256;
pub(super) const TEXT_START: u16 = 19;
const TEXT_WIDTH: u16 = 240;
/// Display and horizontal borders in an active scanline (TI table 3-3).
pub const PICTURE_DOTS: u16 = GRAPHICS_START + GRAPHICS_WIDTH + 15;
const SPRITE_LIMIT: usize = 4;
const SPRITES: u8 = 32;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Mode {
    GraphicsI,
    Text,
    GraphicsII,
    Multicolor,
    Mixed,
}

impl Mode {
    const fn sprites(self) -> bool {
        matches!(self, Self::GraphicsI | Self::GraphicsII | Self::Multicolor)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Sprite {
    x: i16,
    bits: u16,
    colour: u8,
}

pod_struct!(Sprite {
    1 => x: i16, 2 => bits: u16, 3 => colour: u8 => 0..16,
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct SpriteLine {
    entries: [Sprite; SPRITE_LIMIT],
    count: u8,
    zoom: bool,
}

pod_struct!(SpriteLine {
    1 => entries: [Sprite; 4], 2 => count: u8 => 0..5, 3 => zoom: bool,
});

impl SpriteLine {
    pub(super) const EMPTY: Self = Self {
        entries: [Sprite {
            x: 0,
            bits: 0,
            colour: 0,
        }; SPRITE_LIMIT],
        count: 0,
        zoom: false,
    };

    pub(super) fn valid(self) -> bool {
        usize::from(self.count) <= SPRITE_LIMIT
            && self
                .entries
                .iter()
                .all(|s| (-32..=255).contains(&s.x) && s.colour < 16)
    }

    fn selected(&self) -> &[Sprite] {
        &self.entries[..usize::from(self.count)]
    }

    fn collision_at(&self, x: i16) -> bool {
        let covers = |sprite: &&Sprite| sprite_covers(sprite.bits, x, sprite.x, self.zoom);
        self.selected().iter().filter(covers).nth(1).is_some()
    }

    fn pixel(&self, x: u16) -> Option<u8> {
        let x = i16::try_from(x).unwrap();
        self.selected().iter().find_map(|s| {
            (s.colour != 0 && sprite_covers(s.bits, x, s.x, self.zoom)).then_some(s.colour)
        })
    }
}

impl TiVdp {
    pub(super) const fn mode(&self) -> Mode {
        let regs = &self.state.registers;
        let bits = ((regs[1] & 8) >> 1) | (regs[0] & 2) | ((regs[1] & 0x10) >> 4);
        match bits {
            0 => Mode::GraphicsI,
            1 => Mode::Text,
            2 => Mode::GraphicsII,
            4 => Mode::Multicolor,
            _ => Mode::Mixed,
        }
    }

    pub(super) fn step_dot(
        &mut self,
        next: u64,
        emit: &mut impl FnMut(Event),
    ) -> Result<(), Error> {
        let (tick, line, dot) = self.next_dot();
        if line == ACTIVE_LINES && dot == 0 {
            self.require_timing(tick, emit)?;
            self.state.status |= FRAME;
        }
        if line < ACTIVE_LINES {
            let mode = self.mode();
            if dot == 0 {
                self.state.sprites = SpriteLine::EMPTY;
            }
            if dot == GRAPHICS_START && self.display_enabled() && mode.sprites() {
                self.require_timing(tick, emit)?;
                self.evaluate_sprites(line);
            }
            if dot >= GRAPHICS_START && self.display_enabled() && mode.sprites() {
                self.sample_collision(dot);
            }
            if dot < PICTURE_DOTS {
                emit(Event::Video(VideoSample {
                    tick,
                    line,
                    x: dot,
                    signal: self.signal(mode, line, dot),
                }));
            }
        }
        self.state.next_dot = next;
        Ok(())
    }

    fn signal(&self, mode: Mode, line: u16, dot: u16) -> VideoSignal {
        let backdrop = self.state.registers[7] & 15;
        // The modeled chip has no external video connected (TI §3.5).
        let backdrop = if backdrop == 0 { 1 } else { backdrop };
        let output = self.config.part.output();
        let (start, width) = if mode == Mode::Text {
            (TEXT_START, TEXT_WIDTH)
        } else {
            (GRAPHICS_START, GRAPHICS_WIDTH)
        };
        if !self.display_enabled() || mode == Mode::Mixed || !(start..start + width).contains(&dot)
        {
            return VideoSignal::BorderTi(output, backdrop);
        }
        let x = dot - start;
        let index = if mode.sprites() {
            self.state.sprites.pixel(x)
        } else {
            None
        };
        let index = index.unwrap_or_else(|| self.background(mode, line, x));
        VideoSignal::ActiveTi(output, if index == 0 { backdrop } else { index })
    }

    fn background(&self, mode: Mode, y: u16, x: u16) -> u8 {
        let regs = &self.state.registers;
        let (columns, width) = if mode == Mode::Text { (40, 6) } else { (32, 8) };
        let name_base = usize::from(regs[2] & 15) << 10;
        let name = self.read_vram(name_address(name_base, columns, y, x / width));
        let pattern = usize::from(regs[4] & 7) << 11;
        let colours = usize::from(regs[3]) << 6;
        let (bits, colours) = match mode {
            Mode::GraphicsI => (
                self.read_vram(pattern_row_address(pattern, name, y % 8)),
                self.read_vram(graphics_i_colour_address(colours, name)),
            ),
            Mode::Text => (
                self.read_vram(pattern_row_address(pattern, name, y % 8)),
                regs[7],
            ),
            Mode::GraphicsII => {
                // S-SG-VDP's single-source 99xx mask model.
                let pattern_mask =
                    (usize::from(regs[4] & 3) << 11) | (usize::from(regs[3] & 31) << 6) | 63;
                let colour_mask = (usize::from(regs[3] & 127) << 6) | 63;
                (
                    self.read_vram(graphics_ii_row_address(
                        pattern & 0x2000,
                        pattern_mask,
                        name,
                        y,
                    )),
                    self.read_vram(graphics_ii_row_address(
                        colours & 0x2000,
                        colour_mask,
                        name,
                        y,
                    )),
                )
            }
            Mode::Multicolor => (
                MULTICOLOR_BITS,
                self.read_vram(multicolor_row_address(pattern, name, y)),
            ),
            Mode::Mixed => unreachable!(),
        };
        glyph_pixel(bits, colours, x % width)
    }

    fn evaluate_sprites(&mut self, line: u16) {
        let regs = &self.state.registers;
        let attributes = usize::from(regs[5] & 0x7f) << 7;
        let patterns = usize::from(regs[6] & 7) << 11;
        let large = regs[1] & 2 != 0;
        let zoom = regs[1] & 1 != 0;
        let line = u8::try_from(line).unwrap();
        let mut selected = SpriteLine {
            zoom,
            ..SpriteLine::EMPTY
        };
        for index in 0..SPRITES {
            self.state.last_sprite = index;
            let address = attributes + usize::from(index) * 4;
            let y = self.read_vram(address);
            if y == 0xd0 {
                break;
            }
            let Some(row) = sprite_row(line, y, large, zoom) else {
                continue;
            };
            if usize::from(selected.count) == SPRITE_LIMIT {
                if self.state.status & (FRAME | OVERFLOW) == 0 {
                    self.state.status = (self.state.status & COLLISION) | OVERFLOW | index;
                }
                break;
            }
            let attr = self.read_vram(address + 3);
            let x = i16::from(self.read_vram(address + 1)) - if attr & 0x80 != 0 { 32 } else { 0 };
            let pattern = self.read_vram(address + 2);
            selected.entries[usize::from(selected.count)] = Sprite {
                x,
                bits: sprite_row_bits(
                    |address| self.read_vram(address),
                    patterns,
                    pattern,
                    row,
                    large,
                ),
                colour: attr & 15,
            };
            selected.count += 1;
        }
        if self.state.status & OVERFLOW == 0 {
            self.state.status = (self.state.status & !31) | self.state.last_sprite;
        }
        self.state.sprites = selected;
    }

    fn sample_collision(&mut self, dot: u16) {
        let sprites = &self.state.sprites;
        if sprites.count < 2 || self.state.status & COLLISION != 0 {
            return;
        }
        let x = i16::try_from(dot - GRAPHICS_START).unwrap();
        let collision = if x == 0 {
            // Evaluation starts here. Include the elapsed positions of
            // selected sprites with early clock, even if entirely offscreen.
            (-32..=0).any(|x| sprites.collision_at(x))
        } else {
            sprites.collision_at(x)
        };
        if collision {
            self.state.status |= COLLISION;
        }
    }
}
