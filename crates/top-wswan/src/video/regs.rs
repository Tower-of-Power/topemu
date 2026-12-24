// SPDX-License-Identifier: MPL-2.0
//! Display register file, ports `0x00-0x3F` and `0x70-0x77` (crate header
//! \[7]\[4], `single-source (WSdev)`).

use top_state::Pod;

use super::mono_palette_write_mask;
use crate::{map::port, model::Model};

/// Port `0x00`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DisplayControl(pub u8);

impl DisplayControl {
    /// Bit 0.
    #[must_use]
    pub const fn screen1(self) -> bool {
        self.0 & 0x01 != 0
    }
    /// Bit 1.
    #[must_use]
    pub const fn screen2(self) -> bool {
        self.0 & 0x02 != 0
    }
    /// Bit 2.
    #[must_use]
    pub const fn sprites(self) -> bool {
        self.0 & 0x04 != 0
    }
    /// Bit 3.
    #[must_use]
    pub const fn sprite_window(self) -> bool {
        self.0 & 0x08 != 0
    }
    /// Bit 4: screen 2 is drawn outside its window instead of inside.
    #[must_use]
    pub const fn screen2_window_outside(self) -> bool {
        self.0 & 0x10 != 0
    }
    /// Bit 5.
    #[must_use]
    pub const fn screen2_window(self) -> bool {
        self.0 & 0x20 != 0
    }
}

/// Port `0x14`. Bits 7..2 are writable with no known effect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LcdControl(pub u8);

impl LcdControl {
    /// Bit 0: panel on. Off is sleep; the icon segments keep running.
    #[must_use]
    pub const fn panel_on(self) -> bool {
        self.0 & 0x01 != 0
    }
    /// Bit 1: high contrast (SPHINX).
    #[must_use]
    pub const fn high_contrast(self) -> bool {
        self.0 & 0x02 != 0
    }
}

/// Port `0x15`: the six icon segments software controls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LcdIcons(pub u8);

impl LcdIcons {
    /// Bit 0.
    #[must_use]
    pub const fn sleep(self) -> bool {
        self.0 & 0x01 != 0
    }
    /// Bit 1.
    #[must_use]
    pub const fn vertical(self) -> bool {
        self.0 & 0x02 != 0
    }
    /// Bit 2.
    #[must_use]
    pub const fn horizontal(self) -> bool {
        self.0 & 0x04 != 0
    }
    /// Bits 5..3: large, medium and small circle (bit 3 is the small one).
    #[must_use]
    pub const fn circles(self) -> u8 {
        (self.0 >> 3) & 0x07
    }
}

/// Port `0x1A`. On read: bit 5 cartridge icon, bit 4 speaker, bit 3 and 2 the
/// two volume segments, bit 1 headphones, bit 0 the panel block disable as
/// written. On write: bit 5 and bit 4 latch the cartridge and the sound
/// segments for 128 ticks, bit 0 disables the panel block. The page marks the
/// latch behaviour as unfinished.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IconLatch(pub u8);

impl IconLatch {
    /// Bit 0.
    #[must_use]
    pub const fn panel_block_disabled(self) -> bool {
        self.0 & 0x01 != 0
    }
    /// Bit 4.
    #[must_use]
    pub const fn sound(self) -> bool {
        self.0 & 0x10 != 0
    }
    /// Bit 5.
    #[must_use]
    pub const fn cartridge(self) -> bool {
        self.0 & 0x20 != 0
    }
}

/// The stored display registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Registers {
    /// Port `0x00`.
    #[id(1)]
    pub control: u8,
    /// Port `0x01`: mono bits 2..0 shade-table entry; colour bits 7..4
    /// palette and 3..0 index.
    #[id(2)]
    pub back_colour: u8,
    /// Port `0x02` (read): line being drawn.
    #[id(3)]
    pub line: u8,
    /// Port `0x03`.
    #[id(4)]
    pub line_compare: u8,
    /// Port `0x04`.
    #[id(5)]
    pub sprite_base: u8,
    /// Port `0x05`, 7 bits.
    #[id(6)]
    pub sprite_first: u8,
    /// Port `0x06`.
    #[id(7)]
    pub sprite_count: u8,
    /// Port `0x07`.
    #[id(8)]
    pub screen_base: u8,
    /// Ports `0x08-0x0B`: screen 2 window left, top, right, bottom.
    #[id(9)]
    pub screen2_window: [u8; 4],
    /// Ports `0x0C-0x0F`: sprite window left, top, right, bottom.
    #[id(10)]
    pub sprite_window: [u8; 4],
    /// Ports `0x10-0x13`: screen 1 X, Y, screen 2 X, Y.
    #[id(11)]
    pub scroll: [u8; 4],
    /// Port `0x14`.
    #[id(12)]
    pub lcd_control: u8,
    /// Port `0x15`.
    #[id(13)]
    pub lcd_icons: u8,
    /// Port `0x16`: last line of the frame, 158 by default.
    #[id(14)]
    pub last_line: u8,
    /// Port `0x17`: back porch line (SPHINX only), 155 by default.
    #[id(15)]
    pub back_porch: u8,
    /// Port `0x1A`.
    #[id(16)]
    pub icon_latch: u8,
    /// Ports `0x1C-0x1F`.
    #[id(17)]
    pub shade_table: [u8; 4],
    /// Ports `0x20-0x3F`: sixteen monochrome palette words.
    #[id(18)]
    pub mono_palettes: [u16; 16],
    /// Ports `0x70-0x77` (SPHINX2): panel timing loaded by the boot ROM from
    /// the internal EEPROM; meaning unknown.
    #[id(19)]
    pub panel_timing: [u8; 8],
}

impl Default for Registers {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl Registers {
    /// Every port at zero.
    pub const POWER_ON: Self = Self {
        control: 0,
        back_colour: 0,
        line: 0,
        line_compare: 0,
        sprite_base: 0,
        sprite_first: 0,
        sprite_count: 0,
        screen_base: 0,
        screen2_window: [0; 4],
        sprite_window: [0; 4],
        scroll: [0; 4],
        lcd_control: 0,
        lcd_icons: 0,
        last_line: 0,
        back_porch: 0,
        icon_latch: 0,
        shade_table: [0; 4],
        mono_palettes: [0; 16],
        panel_timing: [0; 8],
    };
}

impl Registers {
    /// Sprite table address: the register counts units of `0x200`, 5 bits on
    /// ASWAN and in monochrome mode, 6 bits in colour mode.
    #[must_use]
    pub const fn sprite_table(&self, colour: bool) -> u16 {
        let mask = if colour { 0x3F } else { 0x1F };
        ((self.sprite_base & mask) as u16) << 9
    }

    /// Screen 1 map address: bits 2..0 (and bit 3 in colour mode) count
    /// units of `0x800`.
    #[must_use]
    pub const fn screen1_map(&self, colour: bool) -> u16 {
        let mask = if colour { 0x0F } else { 0x07 };
        ((self.screen_base & mask) as u16) << 11
    }

    /// Screen 2 map address: bits 6..4 (and bit 7 in colour mode).
    #[must_use]
    pub const fn screen2_map(&self, colour: bool) -> u16 {
        let mask = if colour { 0x0F } else { 0x07 };
        (((self.screen_base >> 4) & mask) as u16) << 11
    }

    /// Lines in a frame as programmed.
    #[must_use]
    pub const fn lines_per_frame(&self) -> u16 {
        self.last_line as u16 + 1
    }
}

/// What the chip keeps of a write to display port `index`, `0x00-0x3F`.
/// `single-source (Mesen2)`: `ref: Mesen2@b9fa69dd:Core/WS/WsPpu.cpp:563-662`.
/// The latches bits 5 and 4 of port `0x1A` start are not modelled.
#[must_use]
pub const fn written(model: Model, index: u8, value: u8) -> u8 {
    let colour = model.is_colour();
    let mask = match index {
        port::DISPLAY_CONTROL | 0x15 => 0x3F,
        port::BACK_COLOUR if !colour => 0x07,
        port::SPRITE_BASE => {
            if colour {
                0x3F
            } else {
                0x1F
            }
        }
        port::SPRITE_FIRST => 0x7F,
        0x07 if !colour => 0x77,
        0x14 => match model {
            Model::Aswan => 0xF1,
            Model::Sphinx => 0xF3,
            Model::Sphinx2 => 0x01,
        },
        // SwanCrystal has no back porch register.
        0x17 if matches!(model, Model::Sphinx2) => 0,
        0x1A => 0x01,
        0x1B => 0,
        0x20..=0x3F => {
            (mono_palette_write_mask((index - 0x20) >> 1) >> ((index as u32 & 1) * 8)) as u8
        }
        _ => 0xFF,
    };
    value & mask
}

/// What a display port reads when it keeps `stored`: outside the colour mode
/// the bits only that mode uses read zero. `single-source (Mesen2)`:
/// `ref: Mesen2@b9fa69dd:Core/WS/WsPpu.cpp:508-520`.
#[must_use]
pub const fn read(colour_mode: bool, index: u8, stored: u8) -> u8 {
    if colour_mode {
        return stored;
    }
    stored
        & match index {
            port::BACK_COLOUR => 0x07,
            port::SPRITE_BASE => 0x1F,
            0x07 => 0x77,
            _ => 0xFF,
        }
}
