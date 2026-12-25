// SPDX-License-Identifier: MPL-2.0
//! Address decode and register bit names. Note numbers refer to the
//! crate header.

/// Control register `$A0`.
pub mod control {
    /// Documented as an interrupt at each horizontal blank; without
    /// effect on the 8244 (note 5).
    pub const LINE_INTERRUPT: u8 = 0x01;
    /// 1 = the beam registers follow the counters; 1→0 latches them.
    pub const BEAM_FOLLOW: u8 = 0x02;
    /// Interrupt when the sound register needs service.
    pub const SOUND_INTERRUPT: u8 = 0x04;
    /// Grid displayed; grid registers locked.
    pub const GRID: u8 = 0x08;
    /// External overlap enable (unused on the base console).
    pub const EXTERNAL: u8 = 0x10;
    /// Sprites, characters and quads displayed; their registers locked.
    pub const FOREGROUND: u8 = 0x20;
    /// Dots at the grid intersections.
    pub const DOT_GRID: u8 = 0x40;
    /// Each lit vertical segment widens to the next grid line.
    pub const GRID_FILL: u8 = 0x80;
}

/// Status register `$A1`.
pub mod status {
    /// 1 from X = `$71` to the line step while the picture is drawn
    /// (note 4).
    pub const ACTIVE: u8 = 0x01;
    /// Mirrors control bit 1.
    pub const BEAM_FOLLOW: u8 = 0x02;
    /// The sound register needs service.
    pub const SOUND: u8 = 0x04;
    /// Vertical blank has started.
    pub const VBLANK: u8 = 0x08;
    /// External overlap.
    pub const EXTERNAL_OVERLAP: u8 = 0x40;
    /// Characters or quads overlap.
    pub const CHARACTER_OVERLAP: u8 = 0x80;
}

/// Collision register `$A2`, the same bits for the mask and the result.
pub mod collision {
    pub const SPRITE0: u8 = 0x01;
    pub const SPRITE1: u8 = 0x02;
    pub const SPRITE2: u8 = 0x04;
    pub const SPRITE3: u8 = 0x08;
    pub const VERTICAL_GRID: u8 = 0x10;
    /// Horizontal grid lines and the dot grid.
    pub const HORIZONTAL_GRID: u8 = 0x20;
    pub const EXTERNAL: u8 = 0x40;
    /// Characters and quads.
    pub const CHARACTERS: u8 = 0x80;
}

/// Colour register `$A3` (note 8).
pub mod colour {
    /// Grid colour: bit 0 blue, bit 1 green, bit 2 red.
    pub const GRID_MASK: u8 = 0x07;
    /// Background colour: bit 3 blue, bit 4 green, bit 5 red.
    pub const BACKGROUND_MASK: u8 = 0x38;
    pub const BACKGROUND_SHIFT: u8 = 3;
    /// Grid luminance: 1 = bright.
    pub const GRID_BRIGHT: u8 = 0x40;
}

/// Sound control register `$AA` (note 7).
pub mod sound {
    pub const VOLUME_MASK: u8 = 0x0f;
    pub const NOISE: u8 = 0x10;
    /// 0 = one shift per 16 lines, 1 = one shift per 4 lines.
    pub const FAST: u8 = 0x20;
    /// Documented as recirculation enable; not stored, the register
    /// always recirculates (note 7).
    pub const RECIRCULATE: u8 = 0x40;
    pub const ENABLE: u8 = 0x80;
    /// Lines per shift with [`FAST`] clear.
    pub const LINES_SLOW: u8 = 16;
    /// Lines per shift with [`FAST`] set.
    pub const LINES_FAST: u8 = 4;
    /// Shifts between two service interrupts.
    pub const SHIFTS_PER_SERVICE: u8 = 24;
    /// Bits of the shift register.
    pub const SHIFT_MASK: u32 = 0x00ff_ffff;
}

/// Sprite attribute byte (offset 2 of a sprite entry) and character
/// colour byte (offset 3 of a character entry).
pub mod sprite {
    /// Shift the sprite right by half a dot.
    pub const HALF_SHIFT: u8 = 0x01;
    /// Shift the even rows right.
    pub const EVEN_SHIFT: u8 = 0x02;
    pub const DOUBLE: u8 = 0x04;
    /// Colour: bit 3 red, bit 4 green, bit 5 blue.
    pub const COLOUR_MASK: u8 = 0x38;
    pub const COLOUR_SHIFT: u8 = 3;
    /// Character entry offset 3: bit 8 of the ROM pointer.
    pub const CHARACTER_POINTER_HIGH: u8 = 0x01;
    /// Character entry offset 3: colour, bit 1 red, bit 2 green, bit 3
    /// blue.
    pub const CHARACTER_COLOUR_MASK: u8 = 0x0e;
    pub const CHARACTER_COLOUR_SHIFT: u8 = 1;
}

/// What an address selects.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Register {
    /// `$00–$0F`: field 0 Y, 1 X, 2 attributes, 3 unused.
    Sprite { sprite: u8, field: u8 },
    /// `$10–$3F`: field 0 Y, 1 X, 2 pointer low, 3 colour and pointer
    /// high.
    Character { character: u8, field: u8 },
    /// `$40–$7F`: one of the four characters of a quad.
    Quad { quad: u8, character: u8, field: u8 },
    /// `$80–$9F`: one row of a sprite shape.
    SpriteShape { sprite: u8, row: u8 },
    /// `$A0`.
    Control,
    /// `$A1`.
    Status,
    /// `$A2`.
    Collision,
    /// `$A3`.
    Colour,
    /// `$A4`.
    BeamY,
    /// `$A5`.
    BeamX,
    /// `$A7–$A9`: byte 0 is `$A7`.
    SoundShift(u8),
    /// `$AA`.
    SoundControl,
    /// `$C0–$C8`: horizontal segments of a column, lines 0–7.
    GridHorizontal(u8),
    /// `$D0–$D8`: horizontal segment of a column on the ninth line.
    GridHorizontalNinth(u8),
    /// `$E0–$E9`: segments of a vertical line.
    GridVertical(u8),
    /// No register is documented at this address.
    Unmapped,
}

impl Register {
    /// Whether control b5 (foreground on) locks this register (note 1).
    #[must_use]
    pub const fn locked_by_foreground(self) -> bool {
        matches!(
            self,
            Self::Sprite { .. } | Self::Character { .. } | Self::Quad { .. }
        )
    }

    /// Whether control b3 (grid on) locks this register (note 1).
    #[must_use]
    pub const fn locked_by_grid(self) -> bool {
        matches!(
            self,
            Self::GridHorizontal(_) | Self::GridHorizontalNinth(_) | Self::GridVertical(_)
        )
    }
}

/// Removes the mirrors: `$B0–$BF` repeats `$A0–$AF`, and the Y and X
/// registers of a quad are one pair seen through all four characters
/// (note 10).
#[must_use]
pub const fn canonical(address: u8) -> u8 {
    match address {
        0x40..=0x7f if address & 2 == 0 => address & !0x0c,
        0xb0..=0xbf => address & !0x10,
        _ => address,
    }
}

/// Decodes an address.
#[must_use]
pub const fn decode(address: u8) -> Register {
    let address = canonical(address);
    let low = address & 0x0f;
    match address {
        0x00..=0x0f => Register::Sprite {
            sprite: address >> 2,
            field: address & 3,
        },
        0x10..=0x3f => Register::Character {
            character: (address - 0x10) >> 2,
            field: address & 3,
        },
        0x40..=0x7f => Register::Quad {
            quad: (address - 0x40) >> 4,
            character: (address >> 2) & 3,
            field: address & 3,
        },
        0x80..=0x9f => Register::SpriteShape {
            sprite: (address - 0x80) >> 3,
            row: address & 7,
        },
        0xa0 => Register::Control,
        0xa1 => Register::Status,
        0xa2 => Register::Collision,
        0xa3 => Register::Colour,
        0xa4 => Register::BeamY,
        0xa5 => Register::BeamX,
        0xa7..=0xa9 => Register::SoundShift(address - 0xa7),
        0xaa => Register::SoundControl,
        0xc0..=0xc8 => Register::GridHorizontal(low),
        0xd0..=0xd8 => Register::GridHorizontalNinth(low),
        0xe0..=0xe9 => Register::GridVertical(low),
        _ => Register::Unmapped,
    }
}
