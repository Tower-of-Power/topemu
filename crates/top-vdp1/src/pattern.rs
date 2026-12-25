// SPDX-License-Identifier: MPL-2.0
//! Character patterns. The rules are in `draw.rs`, rules 4 and 5.

use crate::{ColourMode, Command, VRAM_BYTES, pmod};

/// One pattern pixel after the end code test.
#[derive(Clone, Copy)]
pub enum Texel {
    /// The colour, or `None` for a transparent pixel.
    Pixel(Option<u16>),
    End,
}

/// A character pattern and how to read it.
pub struct Pattern<'a> {
    vram: &'a [u8],
    mode: ColourMode,
    address: u32,
    colour: u16,
    pub width: u32,
    pub height: u32,
    /// The transparent code is not drawn.
    transparent: bool,
    end_codes: bool,
}

impl<'a> Pattern<'a> {
    pub fn new(vram: &'a [u8], command: &Command) -> Self {
        let mode = command.colour_mode();
        let (width, height) = command.character_size();
        let address = command.character_address();
        Self {
            vram,
            mode,
            address: if mode == ColourMode::Rgb {
                address & !0xF
            } else {
                address
            },
            colour: command.colr,
            width,
            height,
            transparent: command.pmod & pmod::TRANSPARENT_OFF == 0,
            end_codes: command.pmod & pmod::END_CODE_OFF == 0,
        }
    }

    pub fn texel(&self, column: u32, row: u32) -> Texel {
        let index = row * self.width + column;
        let nibble = || {
            let byte = read_byte(self.vram, self.address + index / 2);
            u16::from(if index & 1 == 0 {
                byte >> 4
            } else {
                byte & 0xF
            })
        };
        let byte = || u16::from(read_byte(self.vram, self.address + index));
        let bank = |value: u16, mask: u16| self.colour & !mask | value & mask;
        let (raw, end, clear) = match self.mode {
            ColourMode::Bank16 | ColourMode::Lookup16 => {
                let raw = nibble();
                (raw, raw == 0xF, raw == 0)
            }
            ColourMode::Rgb | ColourMode::Undefined(_) => {
                let raw = if self.mode == ColourMode::Rgb {
                    read_word(self.vram, self.address + index * 2)
                } else {
                    read_word(self.vram, 0)
                };
                (raw, raw & 0xC000 == 0x4000, raw < 0x4000)
            }
            ColourMode::Bank64 | ColourMode::Bank128 | ColourMode::Bank256 => {
                let raw = byte();
                (raw, raw == 0xFF, raw == 0)
            }
        };
        if self.end_codes && end {
            return Texel::End;
        }
        if self.transparent && clear {
            return Texel::Pixel(None);
        }
        Texel::Pixel(Some(match self.mode {
            ColourMode::Bank16 => bank(raw, 0xF),
            ColourMode::Lookup16 => {
                let table = u32::from(self.colour & !3) * 8;
                read_word(self.vram, table + u32::from(raw) * 2)
            }
            ColourMode::Bank64 => bank(raw, 0x3F),
            ColourMode::Bank128 => bank(raw, 0x7F),
            ColourMode::Bank256 => bank(raw, 0xFF),
            ColourMode::Rgb | ColourMode::Undefined(_) => raw,
        }))
    }
}

fn read_byte(vram: &[u8], address: u32) -> u8 {
    vram[address as usize & (VRAM_BYTES - 1)]
}

pub fn read_word(vram: &[u8], address: u32) -> u16 {
    u16::from_be_bytes([read_byte(vram, address), read_byte(vram, address + 1)])
}
