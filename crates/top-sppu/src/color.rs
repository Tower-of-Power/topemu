// SPDX-License-Identifier: MPL-2.0
//! Canonical SNES 15-bit BGR555 pixel codes and versioned integer presentation LUT.

/// Canonical video source tag matching `top_bus::av::SourceId::SnesPpu` (10).
pub const SNES_PPU_SOURCE_ID: u32 = 10;

/// Bit 18 matches `top_bus::av::PixelCode::SOURCE_BLANK`.
pub const SOURCE_BLANK_BIT: u32 = 1 << 18;

/// Version of the integer-only host RGB8 presentation lookup table.
pub const PRESENTATION_LUT_VERSION: u32 = 1;

/// Scale one 5-bit color channel by 4-bit master brightness (`0..=15`) using
/// integer arithmetic: `floor(channel * brightness / 15)` (spec §7).
#[must_use]
pub const fn brightness_scale_channel(channel: u8, brightness: u8) -> u8 {
    let c = u16::from_le_bytes([channel & 0x1f, 0]);
    let b = u16::from_le_bytes([brightness & 0x0f, 0]);
    ((c * b) / 15).to_le_bytes()[0]
}

const fn build_rgb8_lut_v1() -> [[u8; 32]; 16] {
    let mut table = [[0u8; 32]; 16];
    let mut b = 0usize;
    while b < 16 {
        let mut c = 0usize;
        while c < 32 {
            let scaled = brightness_scale_channel(c.to_le_bytes()[0], b.to_le_bytes()[0]);
            table[b][c] = (scaled << 3) | (scaled >> 2);
            c += 1;
        }
        b += 1;
    }
    table
}

/// Versioned integer-only presentation LUT mapping `[brightness][channel_5bit]`
/// to an 8-bit RGB channel (`0..=255`).
pub const PRESENTATION_RGB8_LUT_V1: [[u8; 32]; 16] = build_rgb8_lut_v1();

/// Pack an active 15-bit BGR555 color and 4-bit master brightness (`0..=15`)
/// into a canonical 32-bit pixel code tagged with `SourceId::SnesPpu`.
#[must_use]
pub const fn canonical_pixel_code(bgr555: u16, brightness: u8) -> u32 {
    let [lo, hi] = (bgr555 & 0x7fff).to_le_bytes();
    let color = u32::from_le_bytes([lo, hi, 0, 0]);
    let bright = u32::from_le_bytes([brightness & 0x0f, 0, 0, 0]);
    (SNES_PPU_SOURCE_ID << 24) | (bright << 19) | color
}

/// Canonical pixel code for a force-blanked dot (`INIDISP.7 = 1`).
#[must_use]
pub const fn force_blank_pixel_code() -> u32 {
    (SNES_PPU_SOURCE_ID << 24) | SOURCE_BLANK_BIT
}

/// Extract the unscaled 15-bit BGR555 color from a canonical pixel code.
#[must_use]
pub const fn pixel_bgr555(code: u32) -> u16 {
    let [lo, hi, _, _] = code.to_le_bytes();
    u16::from_le_bytes([lo, hi & 0x7f])
}

/// Extract the 4-bit master brightness (`0..=15`) from a canonical pixel code.
#[must_use]
pub const fn pixel_brightness(code: u32) -> u8 {
    ((code >> 19) & 0x0f).to_le_bytes()[0]
}

/// Return whether the canonical pixel code was emitted during force blank.
#[must_use]
pub const fn pixel_is_blank(code: u32) -> bool {
    code & SOURCE_BLANK_BIT != 0
}

/// Apply master brightness to a 15-bit BGR555 word and return scaled 5-bit `(r, g, b)`.
#[must_use]
pub const fn scale_bgr555(bgr555: u16, brightness: u8) -> (u8, u8, u8) {
    let r = (bgr555 & 0x1f).to_le_bytes()[0];
    let g = ((bgr555 >> 5) & 0x1f).to_le_bytes()[0];
    let b = ((bgr555 >> 10) & 0x1f).to_le_bytes()[0];
    (
        brightness_scale_channel(r, brightness),
        brightness_scale_channel(g, brightness),
        brightness_scale_channel(b, brightness),
    )
}

/// Convert a canonical SNES pixel code to 8-bit host `[r, g, b]` using
/// [`PRESENTATION_RGB8_LUT_V1`].
///
/// # Panics
/// Never panics by construction; brightness is masked to `0..16` and each
/// color channel is masked to `0..32`.
#[must_use]
pub fn pixel_to_rgb8(code: u32) -> [u8; 3] {
    if pixel_is_blank(code) {
        return [0, 0, 0];
    }
    let bgr = pixel_bgr555(code);
    let bright = usize::from(pixel_brightness(code));
    let r = usize::from(bgr & 0x1f);
    let g = usize::from((bgr >> 5) & 0x1f);
    let b = usize::from((bgr >> 10) & 0x1f);
    let row = &PRESENTATION_RGB8_LUT_V1[bright];
    [row[r], row[g], row[b]]
}
