// SPDX-License-Identifier: MPL-2.0
//! Canonical SNES 15-bit BGR555 pixel codes and versioned integer presentation LUT.

/// Canonical video source tag matching `top_bus::av::SourceId::SnesPpu` (10).
pub const SNES_PPU_SOURCE_ID: u32 = 10;

/// Bit 18 matches `top_bus::av::PixelCode::SOURCE_BLANK`.
pub const SOURCE_BLANK_BIT: u32 = 1 << 18;

/// Version of the integer-only host RGB8 presentation lookup table.
pub const PRESENTATION_LUT_VERSION: u32 = 1;

/// Presentation buffer width in samples when expanding mixed 256/512 scanlines.
pub const SNES_PRESENT_WIDTH: usize = 512;

/// Maximum visible scanlines in progressive mode (239-line overscan).
pub const SNES_MAX_PROGRESSIVE_HEIGHT: usize = 239;

/// Maximum visible rows in an interlaced 512-wide presentation buffer (`2 * 239`).
pub const SNES_MAX_INTERLACED_HEIGHT: usize = 478;

/// Integer rational pixel aspect ratio (`num : den`) for host presentation metadata.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PixelAspectRatio {
    pub num: u32,
    pub den: u32,
}

/// Native SNES low-resolution (256-dot) pixel aspect ratio (`8:7`).
pub const SNES_PIXEL_ASPECT_RATIO: PixelAspectRatio = PixelAspectRatio { num: 8, den: 7 };

/// SNES 512-wide presentation buffer pixel aspect ratio (`4:7`, matching `8:7` per logical dot).
pub const SNES_HIRES_PIXEL_ASPECT_RATIO: PixelAspectRatio = PixelAspectRatio { num: 4, den: 7 };

/// Convert an 8bpp direct-color pixel index (`BBGGGRRR`) and 3-bit tilemap
/// palette (`bgr`, zero in Mode 7) into 15-bit BGR555 (`RRRr0 GGGg0 BBb00`, spec §5).
#[must_use]
pub const fn direct_color_bgr555(index: u8, palette: u8) -> u16 {
    let r = ((index & 0x07) << 2) | ((palette & 0x01) << 1);
    let g = (((index >> 3) & 0x07) << 2) | (palette & 0x02);
    let b = (((index >> 6) & 0x03) << 3) | (palette & 0x04);
    let r16 = u16::from_le_bytes([r, 0]);
    let g16 = u16::from_le_bytes([g, 0]);
    let b16 = u16::from_le_bytes([b, 0]);
    (b16 << 10) | (g16 << 5) | r16
}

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

/// Expand one native scanline span into a 512-wide RGB8 presentation row using
/// integer-only arithmetic (spec §7, ADR-0028 §5).
///
/// `start_clock` is the master-clock offset from the scanline start (`92` at `H=23`).
/// Low-resolution spans (`period == 4`) duplicate each main sample across both
/// half-dots `(2*x, 2*x + 1)`. Hires and pseudo-hires spans (`period == 2`) write
/// each sub/main sample directly at its native half-dot position.
///
/// # Panics
/// Never panics by construction; output indices are bounds-checked against `512`.
pub fn expand_span_to_row_512(
    row: &mut [[u8; 3]; SNES_PRESENT_WIDTH],
    start_clock: u32,
    period: u32,
    codes: &[u32],
) {
    if period != 2 && period != 4 {
        return;
    }
    let mut clock = start_clock;
    for &code in codes {
        if let Some(rel) = clock.checked_sub(92) {
            let half = usize::try_from(rel / 2).unwrap_or(SNES_PRESENT_WIDTH);
            if half >= SNES_PRESENT_WIDTH {
                break;
            }
            let rgb = pixel_to_rgb8(code);
            row[half] = rgb;
            if period == 4 && half + 1 < SNES_PRESENT_WIDTH {
                row[half + 1] = rgb;
            }
        }
        clock = clock.saturating_add(period);
    }
}
