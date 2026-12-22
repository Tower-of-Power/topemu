// SPDX-License-Identifier: MPL-2.0
//! Native Jaguar palette words mapped directly to the host's XRGB layout.

use super::{cry16, rgb16};
use top_bus::av::{PixelCode, jag::JagSample};

#[expect(
    clippy::large_stack_arrays,
    reason = "The palette is evaluated at compile time"
)]
const fn palette(cry: bool) -> [[u8; 4]; 65_536] {
    let mut pixels = [[0; 4]; 65_536];
    let mut index = 0;
    while index < pixels.len() {
        let bytes = index.to_le_bytes();
        let word = u16::from_le_bytes([bytes[0], bytes[1]]);
        let [red, green, blue] = if cry { cry16(word) } else { rgb16(word) };
        pixels[index] = u32::from_be_bytes([0, red, green, blue]).to_ne_bytes();
        index += 1;
    }
    pixels
}

// Derived from the existing reference profile at build time.
#[allow(long_running_const_eval)]
static CRY: [[u8; 4]; 65_536] = palette(true);
#[allow(long_running_const_eval)]
static RGB: [[u8; 4]; 65_536] = palette(false);

/// Resolve a native dot to bytes in XRGB8888's host order.
#[must_use]
pub fn xrgb8888(code: PixelCode) -> [u8; 4] {
    match JagSample::decode(code) {
        Some(JagSample::Rgb([red, green, blue])) => {
            u32::from_be_bytes([0, red, green, blue]).to_ne_bytes()
        }
        Some(JagSample::Rgb16(word)) => RGB[usize::from(word)],
        Some(JagSample::Mixed(word)) if word & 1 != 0 => RGB[usize::from(word)],
        Some(JagSample::Cry16(word) | JagSample::Mixed(word)) => CRY[usize::from(word)],
        _ => [0; 4],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_words_match_the_reference_colour_function() {
        for word in 0..=u16::MAX {
            for sample in [
                JagSample::Cry16(word),
                JagSample::Rgb16(word),
                JagSample::Mixed(word),
            ] {
                let [r, g, b] = super::super::rgb8(sample);
                assert_eq!(
                    xrgb8888(sample.encode()),
                    u32::from_be_bytes([0, r, g, b]).to_ne_bytes()
                );
            }
        }
    }
}
