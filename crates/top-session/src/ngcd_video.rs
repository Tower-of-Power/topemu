// SPDX-License-Identifier: MPL-2.0
//! Versioned integer RGB projection of the retained Neo Geo CD aperture.
//! Revision 1 uses uncited presentation placeholders of 3/4 for dark and
//! 1/2 for shadow. Changing either factor bumps `NGCD_RGB_REVISION`.
use top_core::ngcd::{Pixel, Surface};

/// Revision of the presentation table. The digital surface carries the full
/// palette word and both attenuation controls independently.
pub const NGCD_RGB_REVISION: u8 = 1;

const RGB: [[u32; 32]; 4] = color_table();

const fn color_table() -> [[u32; 32]; 4] {
    let mut table = [[0; 32]; 4];
    let mut mode = 0;
    while mode < 4 {
        let dark = if mode & 1 == 0 { 4 } else { 3 };
        let shadow = if mode & 2 == 0 { 2 } else { 1 };
        let mut channel = 0_u32;
        while channel < 32 {
            table[mode][channel as usize] = channel * 255 * dark * shadow / (31 * 8);
            channel += 1;
        }
        mode += 1;
    }
    table
}

/// Both the digital aperture and its XRGB8888 projection refer to the same
/// retained machine cut. Cropping belongs to the caller.
pub struct NgcdPresentation<'a> {
    pub digital: Surface<'a>,
}

impl NgcdPresentation<'_> {
    /// Writes row-major XRGB8888 pixels. Returns false if the buffer is too short.
    pub fn write_xrgb8888(&self, output: &mut [u32]) -> bool {
        let len = self.digital.width() * self.digital.height();
        let Some(output) = output.get_mut(..len) else {
            return false;
        };
        for (dst, pixel) in output.iter_mut().zip(self.colors()) {
            *dst = pixel;
        }
        true
    }

    pub(crate) fn colors(&self) -> impl Iterator<Item = u32> + '_ {
        self.digital.pixels().map(|pixel| pixel.map_or(0, convert))
    }
}

fn convert(pixel: Pixel) -> u32 {
    let mode = usize::from(pixel.dark()) | (usize::from(pixel.shadow) << 1);
    let [red, green, blue] = pixel.rgb5().map(|channel| RGB[mode][usize::from(channel)]);
    (red << 16) | (green << 8) | blue
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_color_dark_and_shadow_use_independent_inputs() {
        let mut pixel = Pixel {
            bank: true,
            index: 0xfff,
            word: 0x4f00,
            shadow: false,
        };
        assert_eq!(convert(pixel), 0xff_0000);
        pixel.word |= 0x8000;
        assert_eq!(convert(pixel), 0xbf_0000);
        pixel.shadow = true;
        assert_eq!(convert(pixel), 0x5f_0000);
        pixel.word = 0x20f0;
        assert_eq!(convert(pixel), 0x00_7f00);
    }
}
