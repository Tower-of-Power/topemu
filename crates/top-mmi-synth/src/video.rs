// SPDX-License-Identifier: MPL-2.0
//! Synthetic RGB24 `LaserDisc` picture generator.
//!
//! Produces distinct Field A (top half) and Field B (bottom half) backgrounds,
//! region-coded colour bands, and visible pixel-encoded side/region/picture/field
//! markers. VBI rows (`15/16` and `278/279`, Field B start `263`) are painted
//! exclusively on the full `910 × 525` raster (`crates/top-content/src/mmi/mod.rs` notes 5-8 and 12); smaller
//! rasters such as `160 × 120` carry no VBI.

use crate::vbi::{
    FIELD_B_START_ROW, PictureVbi, SPEC_VBI_ROWS, VBI_REQUIRED_HEIGHT, VBI_REQUIRED_WIDTH,
    paint_vbi_row,
};

/// Video picture dimensions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoDimensions {
    /// Width in pixels (`1..=910`; `910` required for VBI).
    pub width: u32,
    /// Height in pixels (`1..=525`; `525` required for VBI).
    pub height: u32,
}

impl VideoDimensions {
    /// Compact size (`160 × 120`) for fast reader/codec tests **without VBI**.
    pub const COMPACT: Self = Self {
        width: 160,
        height: 120,
    };

    /// Full NTSC `LaserDisc` profile layout (`910 × 525`, `crates/top-content/src/mmi/mod.rs` notes 5-8 and 12).
    /// Required for VBI extraction and display aperture tests.
    pub const NTSC_FULL: Self = Self {
        width: VBI_REQUIRED_WIDTH,
        height: VBI_REQUIRED_HEIGHT,
    };

    /// Returns `true` iff these dimensions are the full `910 × 525` VBI-capable raster.
    #[must_use]
    pub const fn supports_vbi(self) -> bool {
        self.width == VBI_REQUIRED_WIDTH && self.height == VBI_REQUIRED_HEIGHT
    }
}

impl Default for VideoDimensions {
    fn default() -> Self {
        Self::COMPACT
    }
}

/// Picture region inside a QON stream (`crates/top-content/src/mmi/mod.rs` notes 5-8, `crates/top-laseractive/src/transport.rs` §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoRegion {
    /// Lead-in region (`0..lead_in`).
    LeadIn,
    /// Active region (`lead_in..lead_in + active`).
    Active,
    /// Lead-out region (`lead_in + active..total`).
    LeadOut,
}

impl VideoRegion {
    #[must_use]
    const fn tag(self) -> u8 {
        match self {
            Self::LeadIn => 0x10,
            Self::Active => 0x80,
            Self::LeadOut => 0xE0,
        }
    }
}

/// Field A marker magic byte encoded in visible marker block 0.
pub const FIELD_A_MARKER_BYTE: u8 = 0xA5;

/// Field B marker magic byte encoded in visible marker block 0.
pub const FIELD_B_MARKER_BYTE: u8 = 0x5A;

/// Parameters describing one synthetic RGB24 picture.
#[derive(Debug, Clone, Copy)]
pub struct PictureParams {
    /// Output raster dimensions.
    pub dimensions: VideoDimensions,
    /// Side number (`1`, `2`, ...).
    pub side_no: u32,
    /// `true` for CLV, `false` for CAV.
    pub is_clv: bool,
    /// Zero-based QON index in presentation order.
    pub qon_index: u32,
    /// Region containing this picture.
    pub region: VideoRegion,
    /// Region-local zero-based index (`0..region_len`).
    pub region_local_index: u32,
    /// VBI patterns for Field A and Field B (must be empty unless `dimensions == NTSC_FULL`).
    pub vbi: PictureVbi,
}

/// Synthesizes a complete RGB24 picture (`width * height * 3` bytes) with:
/// - Distinct Field A (`0..field_b_start`) and Field B (`field_b_start..height`)
///   backgrounds varying deterministically by region and picture index.
/// - A visible marker strip inside each field encoding field ID, region tag,
///   CAV/CLV flag, side number, QON index, region-local index, and 8 binary
///   high-contrast bit tiles.
/// - On `910 × 525` (`VideoDimensions::NTSC_FULL`), VBI biphase rows painted
///   at the fixed spec array indices `15/16` (Field A) and `278/279` (Field B),
///   with Field B starting at row `263`. Smaller rasters paint no VBI rows.
///
/// # Panics
///
/// Panics if `dimensions` are outside `1..=910` × `1..=525`, if `height < 16`
/// or `width < 16`, or if `vbi` is non-empty on any raster other than `910 × 525`.
#[must_use]
pub fn synthesize_picture_rgb24(params: PictureParams) -> Vec<u8> {
    let w = params.dimensions.width;
    let h = params.dimensions.height;
    assert!(
        (16..=VBI_REQUIRED_WIDTH).contains(&w) && (16..=VBI_REQUIRED_HEIGHT).contains(&h),
        "picture dimensions {w}x{h} out of supported synthetic range"
    );
    assert!(
        params.dimensions.supports_vbi() || params.vbi.is_empty(),
        "VBI painting requires 910x525 (VideoDimensions::NTSC_FULL); {w}x{h} carries no VBI"
    );

    let field_b_start = if params.dimensions.supports_vbi() {
        FIELD_B_START_ROW
    } else {
        h / 2
    };
    let stride = (w as usize) * 3;
    let mut buf = vec![0u8; stride * (h as usize)];

    let step = u8::try_from((params.qon_index * 17) & 0x7F).expect("masked");
    let (bg_a, bg_b) = match params.region {
        VideoRegion::LeadIn => ([16, 48 + step / 2, 128 + step / 2], [96 + step / 2, 32, 48]),
        VideoRegion::Active => ([24, 96 + step / 2, 180], [200, 96 + step / 2, 24]),
        VideoRegion::LeadOut => ([64, 32, 140 + step / 2], [140 + step / 2, 64, 32]),
    };

    // Fill Field A and Field B backgrounds.
    for y in 0..h {
        let color = if y < field_b_start { bg_a } else { bg_b };
        let row = &mut buf[(y as usize) * stride..(y as usize + 1) * stride];
        for px in row.chunks_exact_mut(3) {
            px.copy_from_slice(&color);
        }
    }

    // Paint visible marker strips inside each field. On 910x525 these start
    // past the 118-column display crop and at active rows 30 / 293.
    let (x_start, y_a, y_b, block_w, band_h) = if params.dimensions.supports_vbi() {
        (118 + 4, 30, 293, 22, 16)
    } else {
        let bh = (h / 16).max(4).min(field_b_start.saturating_sub(2));
        let bw = (w / 16).max(4);
        (
            4,
            4.min(field_b_start - bh),
            (field_b_start + 4).min(h - bh),
            bw,
            bh,
        )
    };

    paint_marker_strip(
        &mut buf,
        w,
        x_start,
        y_a,
        block_w,
        band_h,
        FIELD_A_MARKER_BYTE,
        params,
    );
    paint_marker_strip(
        &mut buf,
        w,
        x_start,
        y_b,
        block_w,
        band_h,
        FIELD_B_MARKER_BYTE,
        params,
    );

    // Paint fixed VBI rows only on the full 910x525 raster.
    if params.dimensions.supports_vbi() {
        let paint_row = |buf: &mut [u8], row_idx: u32, pat| {
            let start = (row_idx as usize) * stride;
            paint_vbi_row(&mut buf[start..start + stride], w, pat);
        };
        paint_row(
            &mut buf,
            SPEC_VBI_ROWS.field_a_primary,
            params.vbi.field_a.primary,
        );
        paint_row(
            &mut buf,
            SPEC_VBI_ROWS.field_a_secondary,
            params.vbi.field_a.secondary,
        );
        paint_row(
            &mut buf,
            SPEC_VBI_ROWS.field_b_primary,
            params.vbi.field_b.primary,
        );
        paint_row(
            &mut buf,
            SPEC_VBI_ROWS.field_b_secondary,
            params.vbi.field_b.secondary,
        );
    }

    buf
}

#[allow(clippy::too_many_arguments)]
fn paint_marker_strip(
    buf: &mut [u8],
    width: u32,
    x_start: u32,
    y_start: u32,
    block_w: u32,
    band_h: u32,
    field_magic: u8,
    params: PictureParams,
) {
    let stride = (width as usize) * 3;
    let format_byte = if params.is_clv { 0xC1 } else { 0xCA };
    let side_byte = u8::try_from(params.side_no & 0xFF).expect("masked");
    let q_lo = u8::try_from(params.qon_index & 0xFF).expect("masked");
    let q_hi = u8::try_from((params.qon_index >> 8) & 0xFF).expect("masked");
    let loc = params.region_local_index + 1;
    let loc_lo = u8::try_from(loc & 0xFF).expect("masked");
    let loc_mid = u8::try_from((loc >> 8) & 0xFF).expect("masked");
    let loc_hi = u8::try_from((loc >> 16) & 0xFF).expect("masked");

    let mut blocks = Vec::with_capacity(11);
    blocks.push([field_magic, params.region.tag(), format_byte]);
    blocks.push([side_byte, q_lo, q_hi]);
    blocks.push([loc_lo, loc_mid, loc_hi]);
    for bit in 0..8u32 {
        let on = ((params.qon_index >> bit) & 1) != 0;
        let v = if on { 255 } else { 0 };
        blocks.push([v, v, v]);
    }

    for (idx, color) in blocks.iter().enumerate() {
        let bx0 = x_start + u32::try_from(idx).expect("small") * block_w;
        let bx1 = (bx0 + block_w).min(width);
        if bx0 >= width {
            break;
        }
        for dy in 0..band_h {
            let y = (y_start + dy) as usize;
            let row = &mut buf[y * stride..(y + 1) * stride];
            for x in (bx0 as usize)..(bx1 as usize) {
                let off = x * 3;
                row[off] = color[0];
                row[off + 1] = color[1];
                row[off + 2] = color[2];
            }
        }
    }
}
