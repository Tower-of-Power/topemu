// SPDX-License-Identifier: MPL-2.0

use super::{C12M, COLOR, DRAW_MASK, FLASH, IC_MASK, PIXEL_CONTROL, PixelEngine};

pub(super) const FORCE_DEPTH: u16 = 1 << 9;
pub(super) const SHADOW: u16 = 1 << 12;

const C: u16 = 0x003f;
const I: u16 = 0x0fc0;
const SHADOW_SHIFT: u16 = 1 << 15;
const FOG_WITHOUT_Z: u16 = 1 << 14;
const REVERSE_SHADOW: u16 = 1 << 13;
const DISABLE_DITHER: u16 = 1 << 6;
const TEXTURE_LIGHT: u16 = 1 << 5;
const REPLACE_TEXTURE_LIGHT: u16 = 1 << 4;
const FOG: u16 = 1 << 3;
const REVERSE_FOG: u16 = 1 << 2;
const FLASH_I: u16 = 1 << 1;
const FLASH_C: u16 = 1;

pub(super) fn pack(color: u16, mask: u16) -> u16 {
    // The mask selects source positions. Pack is also defined for reserved
    // masks so a diagnostic write cannot cause an out-of-range shift.
    let mut result = 0;
    let mut selected = mask & COLOR;
    let mut out = 1;
    while selected != 0 {
        let bit = 1 << selected.trailing_zeros();
        if color & bit != 0 {
            result |= out;
        }
        selected &= !bit;
        out <<= 1;
    }
    result
}

pub(super) fn unpack(color: u16, mask: u16) -> u16 {
    let mut result = 0;
    let mut selected = mask & COLOR;
    let mut input = 1;
    while selected != 0 {
        let bit = 1 << selected.trailing_zeros();
        if color & input != 0 {
            result |= bit;
        }
        selected &= !bit;
        input <<= 1;
    }
    result
}

impl PixelEngine {
    pub(super) fn texture_color(&self, texel: u16) -> u16 {
        if self.state.active_pixel & C12M != 0 {
            texel & COLOR
        } else {
            unpack(texel, self.state.regs[IC_MASK])
        }
    }

    pub(super) fn display_to_texture(&self, word: u16) -> u16 {
        if self.state.active_pixel & C12M != 0 {
            word & COLOR
        } else {
            pack(word, self.state.regs[IC_MASK])
        }
    }

    pub(super) fn shadow_color(&self, stored: u16) -> u16 {
        let flags = self.state.regs[PIXEL_CONTROL];
        let shift = 1 + u32::from(flags & SHADOW_SHIFT != 0);
        let intensity = (stored & I) >> 6;
        let intensity = if flags & REVERSE_SHADOW != 0 {
            (intensity << shift).min(63)
        } else {
            intensity >> shift
        };
        (stored & !I) | (intensity << 6)
    }

    /// `light` holds the vertex intensity and lit multiplier of a texel.
    pub(super) fn primitive_color(
        &self,
        color: u16,
        light: Option<[u16; 2]>,
        index: bool,
        stored: u16,
        depth: u16,
    ) -> u16 {
        let flags = self.state.regs[PIXEL_CONTROL];
        let flash = self.state.regs[FLASH];
        if index {
            let output = if flags & (FLASH_I | FLASH_C) == (FLASH_I | FLASH_C) {
                flash
            } else {
                color
            };
            return 0xf000 | (output & COLOR);
        }
        let mut intensity = (color & I) >> 6;
        let mut chroma = color & C;
        if let Some([vertex, response]) = light.filter(|_| flags & TEXTURE_LIGHT != 0) {
            intensity = if flags & REPLACE_TEXTURE_LIGHT != 0 {
                vertex
            } else if response != 0 {
                let lit = (u32::from(intensity) * u32::from(response)) >> 15;
                u16::try_from(lit.min(63)).unwrap_or_default()
            } else {
                (intensity * vertex) / 63
            };
        }
        // Drawing leaves ones in the dither bits, so an unfogged primitive must
        // not read them.
        let dither = if flags & (FOG | DISABLE_DITHER) == FOG {
            i32::from(stored >> 13)
        } else {
            0
        };
        let fog = if flags & FOG != 0 && flags & FOG_WITHOUT_Z == 0 {
            i32::from(!depth >> 10)
        } else {
            0
        };
        let fog = if flags & REVERSE_FOG != 0 { -fog } else { fog };
        intensity =
            u16::try_from((i32::from(intensity) + fog + dither).clamp(0, 63)).unwrap_or_default();
        if flags & FLASH_I != 0 {
            intensity = (flash & I) >> 6;
        }
        if flags & FLASH_C != 0 {
            chroma = flash & C;
        }
        let mask = if self.state.active_pixel & C12M != 0 {
            COLOR
        } else {
            self.state.regs[IC_MASK]
        };
        0xf000 | (((intensity << 6) | chroma) & mask)
    }

    pub(super) fn shadow_mask(&self) -> u16 {
        self.state.regs[DRAW_MASK] & I
    }
}
