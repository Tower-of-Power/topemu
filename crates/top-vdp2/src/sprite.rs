// SPDX-License-Identifier: MPL-2.0
//! The sprite layer: VDP1 frame buffer data as VDP2 reads it. The rules and
//! their sources are in the crate header, quirks 16 and 17.

use super::{Colour, Registers, Vdp2, reg};

/// What a sprite dot does to the picture.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SpriteKind {
    /// Nothing.
    #[default]
    Transparent,
    /// It shows its colour.
    Colour,
    /// The dot code of the normal shadow: it darkens what is below it.
    NormalShadow,
    /// Only the shadow bit is set. Whether it darkens anything is up to
    /// SDCTL bit 8.
    BitShadow,
}

/// One dot of the sprite layer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SpriteDot {
    pub kind: SpriteKind,
    pub colour: Colour,
    /// The colour comes from the frame buffer and not from colour RAM.
    pub direct: bool,
    /// Which of the eight priority registers applies.
    pub priority_register: u8,
    /// Which of the eight colour calculation ratio registers applies.
    pub ratio_register: u8,
    /// The shadow bit, or the sprite window bit, of types 2 to 7.
    pub shadow: bool,
}

/// Bit fields of one sprite type: position and length.
#[derive(Clone, Copy)]
struct Fields {
    shadow: bool,
    priority: (u8, u8),
    ratio: (u8, u8),
    code: u8,
}

const fn fields(shadow: bool, priority: (u8, u8), ratio: (u8, u8), code: u8) -> Fields {
    Fields {
        shadow,
        priority,
        ratio,
        code,
    }
}

/// Sprite types 0 to F. Official \[1] pp. 201 and 202, figure 9.1.
const TYPES: [Fields; 16] = [
    fields(false, (14, 2), (11, 3), 11),
    fields(false, (13, 3), (11, 2), 11),
    fields(true, (14, 1), (11, 3), 11),
    fields(true, (13, 2), (11, 2), 11),
    fields(true, (13, 2), (10, 3), 10),
    fields(true, (12, 3), (11, 1), 11),
    fields(true, (12, 3), (10, 2), 10),
    fields(true, (12, 3), (9, 3), 9),
    fields(false, (7, 1), (0, 0), 7),
    fields(false, (7, 1), (6, 1), 6),
    fields(false, (6, 2), (0, 0), 6),
    fields(false, (0, 0), (6, 2), 6),
    fields(false, (7, 1), (0, 0), 8),
    fields(false, (7, 1), (6, 1), 8),
    fields(false, (6, 2), (0, 0), 8),
    fields(false, (0, 0), (6, 2), 8),
];

/// The field of `length` bits at `position`, at most three bits long.
const fn field(word: u16, (position, length): (u8, u8)) -> u8 {
    let [_, low] = (word >> position & ((1 << length) - 1)).to_be_bytes();
    low
}

impl Registers {
    /// The priority number of a sprite dot, 0 for a dot that is not shown.
    #[must_use]
    pub const fn sprite_priority(&self, register: u8) -> u8 {
        let word = self.get(reg::PRISA + (register as u32 & 6));
        field(word, (8 * (register & 1), 3))
    }
}

impl Vdp2 {
    /// Decode a frame buffer pixel. `word` is a 16-bit pixel, or an 8-bit one
    /// with the top byte set.
    #[must_use]
    pub fn sprite_dot(&self, word: u16) -> SpriteDot {
        let registers = &self.state.registers;
        let control = registers.get(reg::SPCTL);
        let number = control & 0xF;
        let fields = TYPES[usize::from(number)];
        let bytes = number >= 8;
        let window = control & 0x10 != 0;
        if control & 0x20 != 0 && word & 0x8000 != 0 {
            let [low, rest] = [word & 0xFF, word & 0x7FFF];
            let transparent = (bytes && low == 0) || (fields.shadow && window && rest == 0);
            return SpriteDot {
                kind: if transparent {
                    SpriteKind::Transparent
                } else {
                    SpriteKind::Colour
                },
                colour: Colour::from_rgb555(word),
                direct: true,
                ..SpriteDot::default()
            };
        }
        let word = if bytes { word & 0xFF } else { word };
        let mask = (1 << fields.code) - 1;
        let code = word & mask;
        let shadow = fields.shadow && word & 0x8000 != 0;
        let rest = if fields.shadow { word & 0x7FFF } else { word };
        let kind = if code == mask - 1 {
            SpriteKind::NormalShadow
        } else if rest != 0 {
            SpriteKind::Colour
        } else if shadow && !window {
            SpriteKind::BitShadow
        } else {
            SpriteKind::Transparent
        };
        let offset = registers.get(reg::CRAOFB) >> 4 & 7;
        SpriteDot {
            kind,
            colour: self.colour(code + (offset << 8)),
            direct: false,
            priority_register: field(word, fields.priority),
            ratio_register: field(word, fields.ratio),
            shadow,
        }
    }

    /// Decode one line of the VDP1 frame buffer. `words` holds one word per
    /// dot of the normal dot clock; with `bytes` each word holds two 8-bit
    /// pixels. The high-resolution modes show both of them, or a 16-bit pixel
    /// twice; the normal modes show the first one.
    pub fn draw_sprites(&self, words: &[u16], bytes: bool, line: &mut [SpriteDot]) {
        let high = self.state.registers.high_resolution();
        for (x, dot) in line.iter_mut().enumerate() {
            let word = words
                .get(if high { x / 2 } else { x })
                .copied()
                .unwrap_or_default();
            let [first, second] = word.to_be_bytes();
            let pixel = match (bytes, high && x % 2 == 1) {
                (false, _) => word,
                (true, false) => 0xFF00 | u16::from(first),
                (true, true) => 0xFF00 | u16::from(second),
            };
            *dot = self.sprite_dot(pixel);
        }
    }
}
