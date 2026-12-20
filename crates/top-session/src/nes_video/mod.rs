// SPDX-License-Identifier: MPL-2.0
//! NES / Famicom / Dendy presentation pipeline: versioned default palettes,
//! `.pal` import, overscan crop, pixel aspect ratio metadata, and integer
//! fixed-point NTSC/PAL composite filtering (ADR-0005, ADR-0029 §§5.1, 9;
//! `S-NES-PPU` §§8, 10).
//!
//! # Overview
//!
//! This module sits strictly in the ADR-0005 **final presentation** layer
//! downstream of canonical `NESV` v1 video evidence. [`NesPresenter`] consumes
//! a borrowed [`top_core::av::Field`] (`SourceId::NesPpu`) together with its
//! [`top_core::nes::NesVideoMetadata`] read-only and produces cropped RGB888,
//! RGBA8888, or host `XRGB8888` ([`top_host_api::FrameRef`]) buffers without
//! mutating machine state or the input `Field`.
//!
//! - **Built-in palettes ([`NesPaletteVersion::V1`]):** Generated offline by
//!   `tools/nes_palette.py` from documented Ricoh `RP2C02G` / `RP2C07`
//!   composite voltage levels, 12-phase subcarrier geometry, 40 IRE ACC burst
//!   normalization, emphasis attenuation, and Rec. 601 `YIQ`/`YUV` -> `sRGB`
//!   matrices (full `64 * 8 = 512` emphasis-expanded tables).
//! - **User `.pal` import ([`NesCustomPalette`]):** Accepts both 192-byte
//!   (64-entry) and 1,536-byte (512-entry emphasis-expanded) RGB888 `.pal`
//!   files, returning typed [`NesPalError`] on invalid lengths.
//! - **Overscan crop ([`NesOverscanCrop`]):** Active PPU aperture is
//!   `256×240`; default NTSC presentation crop trims 8 top and 8 bottom lines
//!   (`256×224`). Configurable per presentation without affecting `NESV` v1.
//! - **Pixel aspect ratio ([`NesAspectMode`]):** `8:7` on NTSC (`128:105` DAR
//!   at `256×240`, `64:49` DAR at `256×224`), `2,950,000:2,128,137` on PAL and
//!   Dendy (with optional `11:8` PAL preset and `1:1` square mode).
//! - **Composite filter ([`NtscFilter::Composite`]):** Strictly integer Q14/Q15
//!   fixed-point modulator/demodulator using exact raster-derived burst phase
//!   ([`top_core::nes::carrier_phase_at_dot`]) for authentic dot crawl, chroma
//!   crosstalk, and luma/chroma bandwidth separation.
//!
//! # Known unknowns
//!
//! - `U-1117` — Dendy-family composite border and phase geometry (provisional
//!   `RP2C07` composite border/phase profile applies to presentation only and
//!   never alters core PPU fetch, hit, or mapper timing).
//!
//! # References
//!
//! 1. `crates/top-ppu/src/lib.rs:286-380`, `S-NES-PPU` §§8, 10 (palette,
//!    regional emphasis normalization, encoder geometry, and zero-array
//!    carrier-phase reconstruction).
//! 2. `docs/adr/0029-nes-family.md:211-265`, ADR-0029 §5.1 (canonical `NESV`
//!    v1 evidence, overscan crop, PAR ratios, and presentation transforms).
//! 3. `docs/adr/0005-presentation-enhancement-integrity.md:1-85`, ADR-0005
//!    (final presentation classification and canonical digest invariance).

mod ntsc;
mod palette;
mod palette_data;

#[cfg(test)]
mod tests;

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::{
    av::{Field, PixelCode, SourceId},
    nes::{NesVideoMetadata, PpuRevision},
};
use top_host_api::{FieldInfo, FrameRef, PixelFormat, Ratio};

pub use ntsc::NtscFilter;
use ntsc::{ACTIVE_WIDTH, CompositeScratch, LINE_DOTS, PAD_DOTS, filter_scanline};
pub use palette::{
    NesCustomPalette, NesPalError, NesPalette, NesPaletteStandard, NesPaletteVersion,
    PAL_BASE_BYTES, PAL_BASE_ENTRIES, PAL_EXPANDED_BYTES, PAL_EXPANDED_ENTRIES,
};
pub use palette_data::{NTSC_V1_SHA256, PAL_V1_SHA256};

/// Logical active NES PPU picture width in pixels (`dots 1..=256`).
pub const NES_ACTIVE_WIDTH: u32 = 256;
/// Logical active NES PPU picture height in scanlines (`lines 0..=239`).
pub const NES_ACTIVE_HEIGHT: u32 = 240;

const ACTIVE_WIDTH_USIZE: usize = 256;
const ACTIVE_HEIGHT_USIZE: usize = 240;
const DOTS_PER_LINE: usize = 341;
const BLANK_CODE: PixelCode = PixelCode(PixelCode::SOURCE_BLANK);

/// Default NTSC presentation overscan crop: 8 top and 8 bottom lines (`256×224`).
pub const NES_DEFAULT_CROP_NTSC: NesOverscanCrop = NesOverscanCrop {
    left: 0,
    top: 8,
    right: 0,
    bottom: 8,
};

/// Uncropped full `256×240` active PPU aperture.
pub const NES_FULL_APERTURE: NesOverscanCrop = NesOverscanCrop {
    left: 0,
    top: 0,
    right: 0,
    bottom: 0,
};

/// Exact Rec. 601 NTSC pixel aspect ratio (`8:7`; ADR-0029 §5.1).
pub const NES_PAR_NTSC: Ratio = ratio(8, 7);

/// Exact Rec. 601 / ITU-R BT.470 PAL & Dendy pixel aspect ratio
/// (`2,950,000:2,128,137`; ADR-0029 §5.1).
pub const NES_PAR_PAL: Ratio = ratio(2_950_000, 2_128_137);

/// Optional simplified `11:8` PAL presentation pixel aspect ratio preset (ADR-0029 §5.1).
pub const NES_PAR_PAL_APPROX: Ratio = ratio(11, 8);

/// Square `1:1` pixel aspect ratio.
pub const NES_PAR_SQUARE: Ratio = ratio(1, 1);

#[must_use]
const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: match NonZeroU64::new(denominator) {
            Some(value) => value,
            None => NonZeroU64::MIN,
        },
    }
}

#[must_use]
const fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

/// Configurable presentation overscan crop in active-aperture (`256×240`) pixels.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct NesOverscanCrop {
    pub left: u8,
    pub top: u8,
    pub right: u8,
    pub bottom: u8,
}

impl Default for NesOverscanCrop {
    fn default() -> Self {
        NES_DEFAULT_CROP_NTSC
    }
}

impl NesOverscanCrop {
    /// Default NTSC overscan crop (`8` top, `8` bottom -> `256×224`).
    #[must_use]
    pub const fn ntsc_default() -> Self {
        NES_DEFAULT_CROP_NTSC
    }

    /// Uncropped full `256×240` active aperture (default for PAL / Dendy).
    #[must_use]
    pub const fn none() -> Self {
        NES_FULL_APERTURE
    }

    /// Default presentation overscan crop for `revision`.
    #[must_use]
    pub const fn for_revision(revision: PpuRevision) -> Self {
        match revision {
            PpuRevision::Rp2c02g => Self::ntsc_default(),
            PpuRevision::Rp2c07 | PpuRevision::Ua6538 => Self::none(),
        }
    }

    /// Resulting `(width, height)` in pixels, or `None` if the crop removes
    /// the entire active width or height.
    #[must_use]
    #[allow(
        clippy::cast_lossless,
        reason = "From<u8> for u32 is not const on stable Rust"
    )]
    pub const fn dimensions(self) -> Option<(u32, u32)> {
        let h_trim = (self.left as u32) + (self.right as u32);
        let v_trim = (self.top as u32) + (self.bottom as u32);
        if h_trim >= NES_ACTIVE_WIDTH || v_trim >= NES_ACTIVE_HEIGHT {
            return None;
        }
        Some((NES_ACTIVE_WIDTH - h_trim, NES_ACTIVE_HEIGHT - v_trim))
    }

    /// Whether this crop produces a non-empty sub-rectangle of `256×240`.
    #[must_use]
    pub const fn valid(self) -> bool {
        self.dimensions().is_some()
    }
}

/// Presentation pixel aspect ratio mode (ADR-0029 §5.1).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum NesAspectMode {
    /// Exact Rec. 601 PAR for the active timing profile:
    /// `8:7` on NTSC, `2,950,000:2,128,137` on PAL/Dendy.
    #[default]
    NativePar,
    /// Optional `11:8` PAL preset (`8:7` on NTSC).
    Pal11By8,
    /// Square `1:1` pixels.
    Square,
}

/// Exact pixel aspect ratio for `revision` under `mode` (ADR-0029 §5.1).
#[must_use]
pub const fn pixel_aspect_ratio(revision: PpuRevision, mode: NesAspectMode) -> Ratio {
    match mode {
        NesAspectMode::NativePar => match revision {
            PpuRevision::Rp2c02g => NES_PAR_NTSC,
            PpuRevision::Rp2c07 | PpuRevision::Ua6538 => NES_PAR_PAL,
        },
        NesAspectMode::Pal11By8 => match revision {
            PpuRevision::Rp2c02g => NES_PAR_NTSC,
            PpuRevision::Rp2c07 | PpuRevision::Ua6538 => NES_PAR_PAL_APPROX,
        },
        NesAspectMode::Square => NES_PAR_SQUARE,
    }
}

/// Exact reduced display aspect ratio (`(width * par.num) / (height * par.den)`).
///
/// For example, on NTSC (`8:7` PAR), `256×240` yields `128:105` and cropped
/// `256×224` yields `64:49` (ADR-0029 §5.1).
#[must_use]
#[allow(
    clippy::cast_lossless,
    reason = "From<u32> for u64 is not const on stable Rust"
)]
pub const fn display_aspect_ratio(width: u32, height: u32, par: Ratio) -> Ratio {
    if width == 0 || height == 0 {
        return NES_PAR_SQUARE;
    }
    let num = (width as u64).saturating_mul(par.numerator);
    let den = (height as u64).saturating_mul(par.denominator.get());
    let divisor = gcd_u64(num, den);
    if divisor == 0 {
        return NES_PAR_SQUARE;
    }
    ratio(num / divisor, den / divisor)
}

/// Presentation-only NES video settings (ADR-0005 final presentation).
///
/// Changing any setting here alters only host RGB/RGBA presentation and never
/// touches machine state or canonical `NESV` v1 digests.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NesPresentationSettings {
    pub palette: NesPalette,
    pub filter: NtscFilter,
    pub crop: NesOverscanCrop,
    pub aspect: NesAspectMode,
}

impl Default for NesPresentationSettings {
    fn default() -> Self {
        Self::ntsc_default()
    }
}

impl NesPresentationSettings {
    /// Default NTSC presentation (`V1` NTSC palette, filter off, `256×224` crop, `8:7` PAR).
    #[must_use]
    pub const fn ntsc_default() -> Self {
        Self {
            palette: NesPalette::default_ntsc(),
            filter: NtscFilter::Off,
            crop: NesOverscanCrop::ntsc_default(),
            aspect: NesAspectMode::NativePar,
        }
    }

    /// Default PAL/Dendy presentation (`V1` PAL palette, filter off, `256×240`, Rec. 601 PAL PAR).
    #[must_use]
    pub const fn pal_default() -> Self {
        Self {
            palette: NesPalette::default_pal(),
            filter: NtscFilter::Off,
            crop: NesOverscanCrop::none(),
            aspect: NesAspectMode::NativePar,
        }
    }

    /// Default presentation matching `revision`.
    #[must_use]
    pub const fn for_revision(revision: PpuRevision) -> Self {
        match revision {
            PpuRevision::Rp2c02g => Self::ntsc_default(),
            PpuRevision::Rp2c07 | PpuRevision::Ua6538 => Self::pal_default(),
        }
    }
}

/// Borrowed view of the most recently presented NES RGB/XRGB picture.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesPresentedFrame<'a> {
    rgb: &'a [[u8; 3]],
    xrgb: &'a [[u8; 4]],
    width: u32,
    height: u32,
    pixel_aspect: Ratio,
    display_aspect: Ratio,
}

impl<'a> NesPresentedFrame<'a> {
    /// Presented picture width in pixels after overscan crop.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Presented picture height in scanlines after overscan crop.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Pixel aspect ratio metadata for this presentation.
    #[must_use]
    pub const fn pixel_aspect(&self) -> Ratio {
        self.pixel_aspect
    }

    /// Display aspect ratio metadata (`width * PAR / height`, reduced).
    #[must_use]
    pub const fn display_aspect(&self) -> Ratio {
        self.display_aspect
    }

    /// Row-major RGB888 triplets (`width * height` entries).
    #[must_use]
    pub const fn rgb_pixels(&self) -> &'a [[u8; 3]] {
        self.rgb
    }

    /// Packed row-major RGB888 bytes (`width * height * 3` bytes).
    #[must_use]
    pub fn rgb888_bytes(&self) -> &'a [u8] {
        self.rgb.as_flattened()
    }

    /// Packed native-endian `XRGB8888` bytes (`width * height * 4` bytes).
    #[must_use]
    pub fn xrgb8888_bytes(&self) -> &'a [u8] {
        self.xrgb.as_flattened()
    }

    /// Write row-major `RGBA8888` (`[R, G, B, 0xFF]`) bytes into `dst`.
    ///
    /// Returns `false` without modifying `dst` if `dst.len() < width * height * 4`.
    #[must_use]
    pub fn write_rgba8888(&self, dst: &mut [u8]) -> bool {
        let needed = self.rgb.len() * 4;
        let Some(out) = dst.get_mut(..needed) else {
            return false;
        };
        for (chunk, &[r, g, b]) in out.chunks_exact_mut(4).zip(self.rgb) {
            chunk[0] = r;
            chunk[1] = g;
            chunk[2] = b;
            chunk[3] = 0xff;
        }
        true
    }

    /// Materialize a newly allocated row-major `RGBA8888` byte buffer.
    #[must_use]
    pub fn to_rgba8888(&self) -> Vec<u8> {
        let mut out = vec![0u8; self.rgb.len() * 4];
        let _ = self.write_rgba8888(&mut out);
        out
    }

    /// Project the presented picture as a host [`FrameRef`] (`PixelFormat::Xrgb8888`).
    #[must_use]
    pub fn frame_ref(&self, field: Option<&'a FieldInfo>) -> FrameRef<'a> {
        FrameRef {
            pixels: self.xrgb8888_bytes(),
            width: self.width,
            height: self.height,
            pitch: self.width * 4,
            format: PixelFormat::Xrgb8888,
            aspect: self.display_aspect,
            field,
        }
    }
}

/// Reusable, allocation-amortized NES presentation renderer.
///
/// Owns only scratch and presentation output buffers; holds zero machine state
/// and consumes canonical [`Field`]s read-only.
pub struct NesPresenter {
    full_rgb: Box<[[u8; 3]]>,
    rgb: Vec<[u8; 3]>,
    xrgb: Vec<[u8; 4]>,
    scratch: CompositeScratch,
}

impl Default for NesPresenter {
    fn default() -> Self {
        Self::new()
    }
}

impl NesPresenter {
    /// Allocate a fresh presentation renderer with reusable scanline scratch buffers.
    #[must_use]
    pub fn new() -> Self {
        Self {
            full_rgb: vec![[0u8; 3]; ACTIVE_WIDTH_USIZE * ACTIVE_HEIGHT_USIZE].into_boxed_slice(),
            rgb: Vec::new(),
            xrgb: Vec::new(),
            scratch: CompositeScratch::new(),
        }
    }

    /// Present a canonical `SourceId::NesPpu` [`Field`] into cropped RGB888 / `XRGB8888`
    /// output buffers according to `settings`.
    ///
    /// Returns `None` if `field.source != SourceId::NesPpu` or `settings.crop` is invalid.
    /// Never mutates `field`.
    #[must_use]
    pub fn present(
        &mut self,
        field: &Field<'_>,
        meta: NesVideoMetadata,
        settings: &NesPresentationSettings,
    ) -> Option<NesPresentedFrame<'_>> {
        if field.source != SourceId::NesPpu {
            return None;
        }
        let (width, height) = settings.crop.dimensions()?;
        let rev = PpuRevision::from_timing(meta.timing);
        let dot_ticks = rev.dot_ticks();
        let pre_render_line = rev.pre_render_line();
        let first_start_dot = first_line_start_dot(field, dot_ticks);

        self.full_rgb.fill([0u8; 3]);

        let mut line_dots = [BLANK_CODE; DOTS_PER_LINE];
        let mut padded = [BLANK_CODE; LINE_DOTS];
        let mut prev_tail = [BLANK_CODE; 3];
        let mut prev_raster: Option<u16> = None;
        let mut omitted_dots_before = 0u8;
        let mut row_rgb = [[0u8; 3]; ACTIVE_WIDTH];

        for (line_idx, line) in field.lines.iter().enumerate() {
            line_dots.fill(BLANK_CODE);
            unpack_line_dots(field, line, dot_ticks, &mut line_dots);

            if usize::from(line.raster) < ACTIVE_HEIGHT_USIZE {
                let y = usize::from(line.raster);
                let dst_row =
                    &mut self.full_rgb[y * ACTIVE_WIDTH_USIZE..(y + 1) * ACTIVE_WIDTH_USIZE];
                match settings.filter {
                    NtscFilter::Off => {
                        render_palette_row(&line_dots, &settings.palette, dst_row);
                    }
                    NtscFilter::Composite => {
                        fill_padded_row(
                            &line_dots,
                            prev_tail,
                            prev_raster,
                            line.raster,
                            pre_render_line,
                            &mut padded,
                        );
                        let line_offset = u16::try_from(line_idx).unwrap_or(u16::MAX);
                        let eff_omitted = if line_idx == 0 && first_start_dot > 0 {
                            omitted_dots_before.wrapping_add(first_start_dot)
                        } else {
                            omitted_dots_before
                        };
                        filter_scanline(
                            &mut self.scratch,
                            &padded,
                            meta,
                            line_offset,
                            eff_omitted,
                            &mut row_rgb,
                        );
                        dst_row.copy_from_slice(&row_rgb);
                    }
                }
            }

            prev_tail = [line_dots[338], line_dots[339], line_dots[340]];
            prev_raster = Some(line.raster);

            if line_idx == 0 && first_start_dot > 0 {
                omitted_dots_before = omitted_dots_before.wrapping_add(first_start_dot);
            }
            if rev.has_odd_frame_skip() && meta.short_frame && line.raster == pre_render_line {
                omitted_dots_before = omitted_dots_before.wrapping_add(1);
            }
        }

        self.copy_cropped(settings.crop, width, height);
        let par = pixel_aspect_ratio(rev, settings.aspect);
        let dar = display_aspect_ratio(width, height, par);

        Some(NesPresentedFrame {
            rgb: &self.rgb,
            xrgb: &self.xrgb,
            width,
            height,
            pixel_aspect: par,
            display_aspect: dar,
        })
    }

    fn copy_cropped(&mut self, crop: NesOverscanCrop, width: u32, height: u32) {
        let w = usize::try_from(width).unwrap_or(0);
        let h = usize::try_from(height).unwrap_or(0);
        let left = usize::from(crop.left);
        let top = usize::from(crop.top);
        let count = w * h;

        self.rgb.clear();
        self.rgb.reserve(count);
        self.xrgb.clear();
        self.xrgb.reserve(count);

        for row in top..top + h {
            let start = row * ACTIVE_WIDTH_USIZE + left;
            let slice = &self.full_rgb[start..start + w];
            self.rgb.extend_from_slice(slice);
            for &[r, g, b] in slice {
                let word = u32::from_be_bytes([0, r, g, b]);
                self.xrgb.push(word.to_ne_bytes());
            }
        }
    }
}

#[must_use]
fn first_line_start_dot(field: &Field<'_>, dot_ticks: u64) -> u8 {
    let Some(first_line) = field.lines.first() else {
        return 0;
    };
    let Some(first_span) = usize::try_from(first_line.first_span)
        .ok()
        .and_then(|idx| field.spans.get(idx))
    else {
        return 0;
    };
    let dot = u64::from(first_span.start) / dot_ticks;
    u8::try_from(dot).unwrap_or(0)
}

fn unpack_line_dots(
    field: &Field<'_>,
    line: &top_core::av::SourceLine,
    dot_ticks: u64,
    out: &mut [PixelCode; DOTS_PER_LINE],
) {
    let Ok(first_span) = usize::try_from(line.first_span) else {
        return;
    };
    let Ok(span_count) = usize::try_from(line.span_count) else {
        return;
    };
    let Some(end_span) = first_span.checked_add(span_count) else {
        return;
    };
    let Some(spans) = field.spans.get(first_span..end_span) else {
        return;
    };

    for span in spans {
        let Ok(first_code) = usize::try_from(span.first) else {
            continue;
        };
        let Some(end_code) = first_code.checked_add(usize::from(span.count)) else {
            continue;
        };
        let Some(codes) = field.codes.get(first_code..end_code) else {
            continue;
        };
        for (k, &code) in codes.iter().enumerate() {
            let offset = u64::try_from(k).unwrap_or(0);
            let tick = u64::from(span.start) + offset * u64::from(span.period);
            let Ok(dot) = usize::try_from(tick / dot_ticks) else {
                continue;
            };
            if dot < DOTS_PER_LINE {
                out[dot] = code;
            }
        }
    }
}

fn render_palette_row(
    line_dots: &[PixelCode; DOTS_PER_LINE],
    palette: &NesPalette,
    dst: &mut [[u8; 3]],
) {
    let table = palette.table();
    for (out, &code) in dst.iter_mut().zip(&line_dots[1..=ACTIVE_WIDTH_USIZE]) {
        if (code.0 & PixelCode::SOURCE_BLANK) != 0 {
            *out = [0, 0, 0];
        } else {
            let index = usize::try_from(code.0 & 0x01ff).unwrap_or(0);
            *out = table[index];
        }
    }
}

fn fill_padded_row(
    line_dots: &[PixelCode; DOTS_PER_LINE],
    prev_tail: [PixelCode; 3],
    prev_raster: Option<u16>,
    raster: u16,
    pre_render_line: u16,
    padded: &mut [PixelCode; LINE_DOTS],
) {
    let contiguous = match prev_raster {
        Some(prev) if raster == 0 => prev == pre_render_line,
        Some(prev) => prev.wrapping_add(1) == raster,
        None => false,
    };
    if contiguous {
        padded[0..3].copy_from_slice(&prev_tail);
    } else {
        padded[0..3].fill(line_dots[0]);
    }
    padded[3] = line_dots[0];
    padded[PAD_DOTS..PAD_DOTS + ACTIVE_WIDTH].copy_from_slice(&line_dots[1..=ACTIVE_WIDTH]);
    padded[PAD_DOTS + ACTIVE_WIDTH..LINE_DOTS].copy_from_slice(&line_dots[257..=260]);
}
