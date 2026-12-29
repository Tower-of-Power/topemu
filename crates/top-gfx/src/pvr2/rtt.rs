// SPDX-License-Identifier: MPL-2.0
//! # `PowerVR2` render-to-texture (RTT) and framebuffer readback (`GPU-06`)
//!
//! ## Overview
//!
//! Packs rendered [`crate::draw3d::ReadbackFrame`] output back into `PowerVR2`
//! VRAM bytes (`64`-bit wide RTT path when `FB_W_SOF[24]` is set, or `32`-bit
//! narrow display path when clear) matching `top-pvr2` byte-for-byte, and
//! immediately invalidates the written VRAM span in
//! [`super::atlas::GpuTextureAtlas`] so subsequent passes sampling the rendered
//! texture decode fresh pixels.
//!
//! Also provides deterministic `FB_R_CTRL` (`fb_concat`) display framebuffer
//! readout matching `top_pvr2::readout::read_line_with`.
//!
//! ## Register map
//!
//! | CORE register | Bits | Meaning |
//! |---|---|---|
//! | `FB_W_CTRL` | `2:0` | Target pack format (`0555`, `565`, `4444`, `1555`, `888`, `0888`, `8888`) |
//! | | `3` | `fb_dither`: 4×4 Bayer dither on 16-bit RGB channels |
//! | | `15:8` | `fb_kval`: constant alpha/key byte for `0555` (bit 7) and `0888` |
//! | | `23:16` | `fb_alpha_threshold`: 1-bit alpha threshold (`alpha >= ref`) for `1555` |
//! | `FB_W_LINESTRIDE` | `8:0` | Row stride in 8-byte units |
//! | `FB_W_SOF1` / `FB_W_SOF2` | `23:2` | Word-aligned base address (`SOF2` used for interlace type B field 2) |
//! | | `24` | Path bit (`1` = 64-bit wide RTT path, `0` = 32-bit narrow display path) |
//! | `FB_X_CLIP` / `FB_Y_CLIP` | `26:16`, `10:0` | Post-scaler inclusive destination clip window |
//! | `SCALER_CTL` | `15:0` | Vertical step in unsigned 6.10 fixed point (`0` or `0x400` = 1:1) |
//! | | `16` | Horizontal half-scale (truncating average of adjacent pixel pairs) |
//! | | `17`, `18` | Type B interlace enable and second-field select |
//! | `Y_COEFF` | `15:8`, `7:0` | Vertical reduction filter weights (middle, outer) in 1/256ths |
//! | `FB_R_CTRL` | `6:4`, `3:2` | Display readout `fb_concat` low bits and pixel depth |
//!
//! ## Behaviour and quirks
//!
//! 1. **Exact `top-pvr2` packing & 4×4 Bayer dithering.** Channel truncation,
//!    `fb_dither` pattern [`DITHER_PATTERN`], `fb_kval`, `fb_alpha_threshold`,
//!    and byte-by-byte `RGB888` writes match `crates/top-pvr2/src/frame.rs`.
//! 2. **Exact horizontal & vertical scaling.** `SCALER_CTL` horizontal
//!    half-scale, `Y_COEFF` 3-tap reduction filter, 10-bit fractional linear
//!    resampling, and type-B interlace field phase match
//!    `crates/top-pvr2/src/scale.rs`.
//! 3. **`Play`-only internal scale resolution.** When `scale > 1x` (`ADR-0096`
//!    §3.3), the upscaled `ReadbackFrame` is box-downsampled back to native
//!    resolution before packing into guest VRAM. At `1x`, no resampling runs.
//! 4. **Surgical texture atlas invalidation.** Touched 4 KiB wide-VRAM pages
//!    are coalesced into minimal contiguous `(offset, len)` ranges and passed
//!    directly to [`GpuTextureAtlas::invalidate_vram_range`], leaving unrelated
//!    resident textures intact.
//!
//! ## Known unknowns
//!
//! - `U-5227` (dither pattern and scaler rounding on silicon)
//! - `U-5242` (`fb_concat` bits for 6-bit green on `FB_R_CTRL`)
//! - `U-5841` (16 MiB NAOMI narrow-view page/bank layout)
//!
//! ## References
//!
//! 1. `docs/adr/0096-gpu-3d-draw-path-and-frame-comparison.md` (§§2–3)
//! 2. `crates/top-pvr2/src/frame.rs:1-258`
//! 3. `crates/top-pvr2/src/scale.rs:1-215`
//! 4. `crates/top-pvr2/src/readout.rs:1-122`

#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::fmt;

use top_pvr2::scene::Registers;
use top_pvr2_format::{VramGeometry, bit, bits};

use crate::draw3d::{InternalScale, ReadbackFrame};
use crate::pvr2::atlas::GpuTextureAtlas;

/// Fixed-point unity (`1.0` in unsigned 6.10) for `SCALER_CTL[15:0]`.
const SCALER_ONE: u32 = 1 << 10;

/// 4 KiB VRAM page shift matching `top_pvr2::cache::TextureCache`.
const PAGE_SHIFT: u32 = 12;
const PAGE_BYTES: u32 = 1 << PAGE_SHIFT;

/// 4×4 Bayer dither offsets in sixteenths of a step (`crates/top-pvr2/src/frame.rs:64`).
const DITHER_PATTERN: [[u32; 4]; 4] =
    [[5, 13, 7, 15], [9, 1, 11, 3], [6, 14, 4, 12], [10, 2, 8, 0]];

/// `PowerVR2` `FB_W_CTRL[2:0]` target pixel packing format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RttPackFormat {
    /// Code 0: 16-bit `0555` KRGB (`bit 15 = fb_kval[7]`).
    Rgb0555,
    /// Code 1: 16-bit `565` RGB.
    Rgb565,
    /// Code 2: 16-bit `4444` ARGB (alpha not dithered).
    Argb4444,
    /// Code 3: 16-bit `1555` ARGB (`bit 15 = alpha >= fb_alpha_threshold`).
    Argb1555,
    /// Code 4: 24-bit packed `888` RGB.
    Rgb888,
    /// Code 5: 32-bit `0888` KRGB (`alpha = fb_kval`).
    Argb0888,
    /// Code 6: 32-bit `8888` ARGB.
    Argb8888,
    /// Code 7: reserved (writes nothing).
    Reserved,
}

impl RttPackFormat {
    /// Decode `FB_W_CTRL[2:0]`.
    #[must_use]
    pub const fn from_bits(code: u32) -> Self {
        match code & 7 {
            0 => Self::Rgb0555,
            1 => Self::Rgb565,
            2 => Self::Argb4444,
            3 => Self::Argb1555,
            4 => Self::Rgb888,
            5 => Self::Argb0888,
            6 => Self::Argb8888,
            _ => Self::Reserved,
        }
    }

    /// Bytes stored per pixel in VRAM, or `None` for [`Self::Reserved`].
    #[must_use]
    pub const fn bytes_per_pixel(self) -> Option<u32> {
        match self {
            Self::Rgb0555 | Self::Rgb565 | Self::Argb4444 | Self::Argb1555 => Some(2),
            Self::Rgb888 => Some(3),
            Self::Argb0888 | Self::Argb8888 => Some(4),
            Self::Reserved => None,
        }
    }
}

/// Decoded `PowerVR2` framebuffer writeback and scaler configuration.
#[allow(clippy::struct_excessive_bools)] // Independent PowerVR2 register flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RttConfig {
    pub format: RttPackFormat,
    pub dither: bool,
    pub kval: u8,
    pub alpha_threshold: u8,
    pub stride_bytes: u32,
    pub wide_path: bool,
    pub base_address: u32,
    pub second_field: bool,
    pub half_x: bool,
    pub vertical_step: u32,
    pub y_coeff_outer: u32,
    pub y_coeff_middle: u32,
    pub clip_x_min: u32,
    pub clip_x_max: u32,
    pub clip_y_min: u32,
    pub clip_y_max: u32,
}

impl RttConfig {
    /// Decode writeback parameters from a `PowerVR2` [`Registers`] snapshot.
    #[must_use]
    pub const fn from_registers(registers: &Registers) -> Self {
        let control = registers.write_control;
        let second_field = bit(registers.scaler, 17) && bit(registers.scaler, 18);
        let start = registers.write_start[second_field as usize] & 0x01FF_FFFC;
        Self {
            format: RttPackFormat::from_bits(bits(control, 0, 3)),
            dither: bit(control, 3),
            kval: bits(control, 8, 8).to_le_bytes()[0],
            alpha_threshold: bits(control, 16, 8).to_le_bytes()[0],
            stride_bytes: 8 * bits(registers.write_stride, 0, 9),
            wide_path: bit(start, 24),
            base_address: start & 0x00FF_FFFC,
            second_field,
            half_x: bit(registers.scaler, 16),
            vertical_step: bits(registers.scaler, 0, 16),
            y_coeff_outer: bits(registers.y_coeff, 0, 8),
            y_coeff_middle: bits(registers.y_coeff, 8, 8),
            clip_x_min: bits(registers.clip_x, 0, 11),
            clip_x_max: bits(registers.clip_x, 16, 11),
            clip_y_min: bits(registers.clip_y, 0, 10),
            clip_y_max: bits(registers.clip_y, 16, 10),
        }
    }

    /// Return `true` when both horizontal and vertical scalers are 1:1
    /// (`!half_x` and `vertical_step` is `0` or `0x400`).
    #[must_use]
    pub const fn is_scaler_identity(self) -> bool {
        !self.half_x && (self.vertical_step == 0 || self.vertical_step == SCALER_ONE)
    }

    /// Validate that explicit register fields lie within `PowerVR2` hardware
    /// bounds and alignment requirements so VRAM writes cannot overflow or
    /// straddle the end of backing memory.
    ///
    /// # Errors
    ///
    /// Returns [`RttReadbackError::InvalidConfig`] when `base_address`,
    /// `stride_bytes`, `vertical_step`, `y_coeff_middle`, `y_coeff_outer`, or
    /// clip bounds violate hardware limits.
    pub const fn validate(self) -> Result<(), RttReadbackError> {
        if self.base_address % 4 != 0 || self.base_address > 0x00FF_FFFC {
            return Err(RttReadbackError::InvalidConfig(
                "base_address must be 4-byte aligned within 16 MiB",
            ));
        }
        if self.stride_bytes % 8 != 0 || self.stride_bytes > 8 * 511 {
            return Err(RttReadbackError::InvalidConfig(
                "stride_bytes must be a multiple of 8 in 0..=4088",
            ));
        }
        if self.vertical_step > 0xFFFF {
            return Err(RttReadbackError::InvalidConfig(
                "vertical_step exceeds 16-bit SCALER_CTL range",
            ));
        }
        if self.y_coeff_middle > 0xFF || self.y_coeff_outer > 0xFF {
            return Err(RttReadbackError::InvalidConfig(
                "y_coeff weights exceed 8-bit Y_COEFF range",
            ));
        }
        if self.clip_x_max > 0x07FF || self.clip_y_max > 0x03FF {
            return Err(RttReadbackError::InvalidConfig(
                "clip bounds exceed hardware register range",
            ));
        }
        Ok(())
    }
}

/// Errors returned by [`RttReadback`] VRAM writeback or readout operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RttReadbackError {
    /// Backing VRAM buffer is shorter than `geometry.bytes()`.
    MemoryTooShort { expected: usize, actual: usize },
    /// Frame dimensions are zero or overflow buffer bounds.
    InvalidFrameDimensions { width: u32, height: u32 },
    /// Frame RGBA8 buffer length does not match `width * height * 4`.
    InvalidFrameBufferLength { expected: usize, actual: usize },
    /// Frame dimensions are not evenly divisible by `scale`.
    ScaleMismatch { width: u32, height: u32, scale: u8 },
    /// Explicit [`RttConfig`] violates hardware alignment or range constraints.
    InvalidConfig(&'static str),
}

impl fmt::Display for RttReadbackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::MemoryTooShort { expected, actual } => {
                write!(
                    f,
                    "VRAM buffer has {actual} bytes, need at least {expected}"
                )
            }
            Self::InvalidFrameDimensions { width, height } => {
                write!(f, "invalid RTT frame dimensions {width}x{height}")
            }
            Self::InvalidFrameBufferLength { expected, actual } => {
                write!(
                    f,
                    "frame RGBA8 buffer has {actual} bytes, expected {expected}"
                )
            }
            Self::ScaleMismatch {
                width,
                height,
                scale,
            } => write!(
                f,
                "frame {width}x{height} is not evenly divisible by internal scale {scale}x"
            ),
            Self::InvalidConfig(reason) => write!(f, "invalid RTT config: {reason}"),
        }
    }
}

impl std::error::Error for RttReadbackError {}

/// Summary of one deterministic [`RttReadback`] write into guest VRAM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RttWritebackReport {
    pub format: RttPackFormat,
    pub wide_path: bool,
    pub base_address: u32,
    pub stride_bytes: u32,
    pub pixels_written: u64,
    pub bytes_written: u64,
    /// Coalesced 64-bit wide-VRAM `(offset, len)` spans touched and invalidated.
    pub invalidated_ranges: Vec<(u32, u32)>,
}

/// Deterministic `PowerVR2` render-to-texture & framebuffer writeback helper
/// (`GPU-06`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RttReadback {
    config: RttConfig,
}

impl RttReadback {
    /// Build an [`RttReadback`] helper from `PowerVR2` `Registers`.
    #[must_use]
    pub const fn from_registers(registers: &Registers) -> Self {
        Self {
            config: RttConfig::from_registers(registers),
        }
    }

    /// Build an [`RttReadback`] helper from an explicit [`RttConfig`].
    #[must_use]
    pub const fn from_config(config: RttConfig) -> Self {
        Self { config }
    }

    /// Return the decoded [`RttConfig`].
    #[must_use]
    pub const fn config(&self) -> RttConfig {
        self.config
    }

    /// Pack one RGBA8 pixel at post-scaler destination `(x, y)` into its
    /// little-endian VRAM word and byte width, matching
    /// `crates/top-pvr2/src/frame.rs:212-258` bit-for-bit.
    ///
    /// Returns `None` for [`RttPackFormat::Reserved`].
    #[must_use]
    pub fn pack_pixel(&self, rgba: [u8; 4], x: u32, y: u32) -> Option<(u32, u32)> {
        let added = if self.config.dither {
            DITHER_PATTERN[(y % 4) as usize][(x % 4) as usize]
        } else {
            0
        };
        let extra = u32::from(self.config.kval);
        let [red, green, blue, alpha] = rgba.map(u32::from);

        let r5 = dither_quantize(red, 5, added);
        let g5 = dither_quantize(green, 5, added);
        let g6 = dither_quantize(green, 6, added);
        let b5 = dither_quantize(blue, 5, added);
        let rgb555 = (r5 << 10) | (g5 << 5) | b5;
        let rgb565 = (r5 << 11) | (g6 << 5) | b5;
        let full = (red << 16) | (green << 8) | blue;

        match self.config.format {
            RttPackFormat::Rgb0555 => Some((((extra >> 7) << 15) | rgb555, 2)),
            RttPackFormat::Rgb565 => Some((rgb565, 2)),
            RttPackFormat::Argb4444 => {
                let a4 = alpha >> 4;
                let r4 = dither_quantize(red, 4, added);
                let g4 = dither_quantize(green, 4, added);
                let b4 = dither_quantize(blue, 4, added);
                Some(((a4 << 12) | (r4 << 8) | (g4 << 4) | b4, 2))
            }
            RttPackFormat::Argb1555 => {
                let opaque = u32::from(alpha >= u32::from(self.config.alpha_threshold));
                Some(((opaque << 15) | rgb555, 2))
            }
            RttPackFormat::Rgb888 => Some((full, 3)),
            RttPackFormat::Argb0888 => Some(((extra << 24) | full, 4)),
            RttPackFormat::Argb8888 => Some(((alpha << 24) | full, 4)),
            RttPackFormat::Reserved => None,
        }
    }

    /// Resolve an upscaled `Play` [`ReadbackFrame`] back to native dimensions
    /// via deterministic `scale × scale` box averaging (`ADR-0096` §3.3).
    ///
    /// At [`InternalScale::NATIVE`] (`1x`), validates and clones `frame`
    /// without resampling.
    ///
    /// # Errors
    ///
    /// Returns [`RttReadbackError::InvalidFrameDimensions`],
    /// [`RttReadbackError::InvalidFrameBufferLength`], or
    /// [`RttReadbackError::ScaleMismatch`].
    pub fn downsample_to_native(
        frame: &ReadbackFrame,
        scale: InternalScale,
    ) -> Result<ReadbackFrame, RttReadbackError> {
        let (native_w, native_h, native_pixels) = resolve_native_pixels(frame, scale)?;
        let mut rgba8 = Vec::with_capacity(native_pixels.len() * 4);
        for px in &native_pixels {
            rgba8.extend_from_slice(px);
        }
        Ok(ReadbackFrame {
            width: native_w,
            height: native_h,
            rgba8,
        })
    }

    /// Pack `frame` (resolving back to native resolution if `scale > 1x`) into
    /// guest `memory` under `geometry`.
    ///
    /// # Errors
    ///
    /// Returns [`RttReadbackError`] if `memory` is shorter than
    /// `geometry.bytes()`, `frame` has zero dimensions, or `frame` dimensions
    /// are not divisible by `scale`.
    pub fn write_to_vram(
        &self,
        frame: &ReadbackFrame,
        scale: InternalScale,
        geometry: VramGeometry,
        memory: &mut [u8],
    ) -> Result<RttWritebackReport, RttReadbackError> {
        self.config.validate()?;
        let required = geometry.bytes_usize();
        if memory.len() < required {
            return Err(RttReadbackError::MemoryTooShort {
                expected: required,
                actual: memory.len(),
            });
        }
        let (native_w, native_h, native_pixels) = resolve_native_pixels(frame, scale)?;

        let mut sink = VramWriteSink {
            config: self.config,
            packer: *self,
            geometry,
            memory,
            pixels_written: 0,
            bytes_written: 0,
            touched_pages: BTreeSet::new(),
        };

        let step = self.config.vertical_step;
        if step == 0 || step == SCALER_ONE {
            for row_y in 0..native_h {
                let row = row_slice(&native_pixels, native_w, row_y);
                let line = horizontal_scale_line(row, self.config.half_x);
                sink.store_line(row_y, &line);
            }
        } else {
            run_vertical_scaler(&self.config, &native_pixels, native_w, native_h, &mut sink);
        }

        let invalidated_ranges = coalesce_page_ranges(&sink.touched_pages, geometry);
        Ok(RttWritebackReport {
            format: self.config.format,
            wide_path: self.config.wide_path,
            base_address: self.config.base_address,
            stride_bytes: self.config.stride_bytes,
            pixels_written: sink.pixels_written,
            bytes_written: sink.bytes_written,
            invalidated_ranges,
        })
    }

    /// Pack `frame` into guest `memory` and immediately invalidate every
    /// written VRAM span in `atlas` via
    /// [`GpuTextureAtlas::invalidate_vram_range`].
    ///
    /// # Errors
    ///
    /// Returns any [`RttReadbackError`] from [`Self::write_to_vram`].
    pub fn write_to_vram_and_invalidate(
        &self,
        frame: &ReadbackFrame,
        scale: InternalScale,
        geometry: VramGeometry,
        memory: &mut [u8],
        atlas: &mut GpuTextureAtlas,
    ) -> Result<RttWritebackReport, RttReadbackError> {
        let report = self.write_to_vram(frame, scale, geometry, memory)?;
        for &(offset, len) in &report.invalidated_ranges {
            atlas.invalidate_vram_range(offset, len);
        }
        Ok(report)
    }

    /// Read a display framebuffer region from 32-bit narrow VRAM into tightly
    /// packed RGBA8 using `FB_R_CTRL` (including `fb_concat` low-bit fill),
    /// matching `crates/top-pvr2/src/readout.rs:95-122`.
    ///
    /// # Errors
    ///
    /// Returns [`RttReadbackError::MemoryTooShort`] or
    /// [`RttReadbackError::InvalidFrameDimensions`].
    pub fn read_framebuffer_rgba8(
        memory: &[u8],
        fb_r_ctrl: u32,
        start_address: u32,
        stride_bytes: u32,
        width: u32,
        height: u32,
        geometry: VramGeometry,
    ) -> Result<Vec<u8>, RttReadbackError> {
        let required = geometry.bytes_usize();
        if memory.len() < required {
            return Err(RttReadbackError::MemoryTooShort {
                expected: required,
                actual: memory.len(),
            });
        }
        let total = checked_rgba8_len(width, height)?;
        let depth_code = bits(fb_r_ctrl, 2, 2);
        let concat = bits(fb_r_ctrl, 4, 3);
        let bpp = match depth_code {
            0 | 1 => 2_u32,
            2 => 3_u32,
            _ => 4_u32,
        };
        let mut rgba8 = Vec::with_capacity(total);

        for row in 0..height {
            let mut addr = start_address.wrapping_add(row.wrapping_mul(stride_bytes));
            for _ in 0..width {
                let mut raw = [0_u8; 4];
                for (offset, slot) in (0..bpp).zip(&mut raw) {
                    *slot = memory[geometry.place_narrow(addr.wrapping_add(offset))];
                }
                let word = u32::from_le_bytes(raw);
                let px = unpack_fb_read_pixel(depth_code, concat, word);
                rgba8.extend_from_slice(&px);
                addr = addr.wrapping_add(bpp);
            }
        }
        Ok(rgba8)
    }
}

const fn dither_quantize(part: u32, width: u32, added: u32) -> u32 {
    let shifted = part + (added >> (width - 4));
    let clamped = if shifted > 0xFF { 0xFF } else { shifted };
    clamped >> (8 - width)
}

fn unpack_fb_read_pixel(depth_code: u32, concat: u32, pixel: u32) -> [u8; 4] {
    let five = |shift: u32| ((bits(pixel, shift, 5) << 3) | concat).to_le_bytes()[0];
    let byte = |shift: u32| bits(pixel, shift, 8).to_le_bytes()[0];
    match depth_code {
        0 => [five(10), five(5), five(0), 255],
        1 => [
            five(11),
            ((bits(pixel, 5, 6) << 2) | (concat & 3)).to_le_bytes()[0],
            five(0),
            255,
        ],
        2 => [byte(16), byte(8), byte(0), 255],
        _ => [byte(16), byte(8), byte(0), byte(24)],
    }
}

fn checked_rgba8_len(width: u32, height: u32) -> Result<usize, RttReadbackError> {
    if width == 0 || height == 0 {
        return Err(RttReadbackError::InvalidFrameDimensions { width, height });
    }
    let bytes = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|px| px.checked_mul(4))
        .ok_or(RttReadbackError::InvalidFrameDimensions { width, height })?;
    isize::try_from(bytes)
        .map_err(|_| RttReadbackError::InvalidFrameDimensions { width, height })?;
    usize::try_from(bytes).map_err(|_| RttReadbackError::InvalidFrameDimensions { width, height })
}

fn resolve_native_pixels(
    frame: &ReadbackFrame,
    scale: InternalScale,
) -> Result<(u32, u32, Vec<[u8; 4]>), RttReadbackError> {
    let expected_bytes = checked_rgba8_len(frame.width, frame.height)?;
    if frame.rgba8.len() != expected_bytes {
        return Err(RttReadbackError::InvalidFrameBufferLength {
            expected: expected_bytes,
            actual: frame.rgba8.len(),
        });
    }
    let factor = u32::from(scale.factor());
    if frame.width % factor != 0 || frame.height % factor != 0 {
        return Err(RttReadbackError::ScaleMismatch {
            width: frame.width,
            height: frame.height,
            scale: scale.factor(),
        });
    }
    let native_w = frame.width / factor;
    let native_h = frame.height / factor;
    let mut pixels = Vec::with_capacity((native_w as usize) * (native_h as usize));

    if factor == 1 {
        for chunk in frame.rgba8.chunks_exact(4) {
            pixels.push([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        return Ok((native_w, native_h, pixels));
    }

    let area = factor * factor;
    let half_area = area / 2;
    let src_stride = frame.width as usize;
    for ny in 0..native_h {
        for nx in 0..native_w {
            let mut sums = [0_u32; 4];
            for sy in 0..factor {
                let row_idx = ((ny * factor + sy) as usize) * src_stride;
                for sx in 0..factor {
                    let byte_idx = (row_idx + ((nx * factor + sx) as usize)) * 4;
                    for (slot, &val) in sums.iter_mut().zip(&frame.rgba8[byte_idx..byte_idx + 4]) {
                        *slot += u32::from(val);
                    }
                }
            }
            pixels.push(sums.map(|sum| ((sum + half_area) / area).to_le_bytes()[0]));
        }
    }
    Ok((native_w, native_h, pixels))
}

fn row_slice(pixels: &[[u8; 4]], width: u32, row_y: u32) -> &[[u8; 4]] {
    let start = (row_y as usize) * (width as usize);
    &pixels[start..start + (width as usize)]
}

fn horizontal_scale_line(row: &[[u8; 4]], half_x: bool) -> Vec<[u8; 4]> {
    if !half_x {
        return row.to_vec();
    }
    row.chunks_exact(2)
        .map(|pair| std::array::from_fn(|ch| u8::midpoint(pair[0][ch], pair[1][ch])))
        .collect()
}

struct VramWriteSink<'a> {
    config: RttConfig,
    packer: RttReadback,
    geometry: VramGeometry,
    memory: &'a mut [u8],
    pixels_written: u64,
    bytes_written: u64,
    touched_pages: BTreeSet<u32>,
}

impl VramWriteSink<'_> {
    fn store_line(&mut self, dst_y: u32, line: &[[u8; 4]]) {
        if dst_y < self.config.clip_y_min || dst_y > self.config.clip_y_max {
            return;
        }
        let base = self.config.base_address;
        let stride = self.config.stride_bytes;
        let wide = self.config.wide_path;

        for (x_idx, &rgba) in line.iter().enumerate() {
            let dst_x = u32::try_from(x_idx).unwrap_or(u32::MAX);
            if dst_x < self.config.clip_x_min || dst_x > self.config.clip_x_max {
                continue;
            }
            let Some((word, byte_len)) = self.packer.pack_pixel(rgba, dst_x, dst_y) else {
                return;
            };
            let row_offset = dst_y.wrapping_mul(stride);
            let col_offset = dst_x.wrapping_mul(byte_len);
            let address = base.wrapping_add(row_offset.wrapping_add(col_offset));
            let encoded = word.to_le_bytes();
            if byte_len == 3 {
                for (offset, byte) in (0..3_u32).zip(encoded) {
                    let place = self
                        .geometry
                        .place_fb_write(address.wrapping_add(offset), wide);
                    self.memory[place] = byte;
                    self.record_touched_span(place, 1);
                }
            } else {
                let len = byte_len as usize;
                let place = self.geometry.place_fb_write(address, wide);
                self.memory[place..place + len].copy_from_slice(&encoded[..len]);
                self.record_touched_span(place, len);
            }
            self.pixels_written += 1;
            self.bytes_written += u64::from(byte_len);
        }
    }

    fn record_touched_span(&mut self, place: usize, len: usize) {
        if len == 0 {
            return;
        }
        let first_page = u32::try_from(place >> PAGE_SHIFT).unwrap_or(0);
        let last_page = u32::try_from((place + len - 1) >> PAGE_SHIFT).unwrap_or(first_page);
        for page in first_page..=last_page {
            self.touched_pages.insert(page);
        }
    }
}

struct VerticalScalerState {
    above: Vec<[u8; 4]>,
    centre: Vec<[u8; 4]>,
    filtered: Vec<[u8; 4]>,
    destination: u32,
    pending: Option<Vec<[u8; 4]>>,
}

impl VerticalScalerState {
    fn filter(&self, config: &RttConfig, below: &[[u8; 4]]) -> Vec<[u8; 4]> {
        if config.vertical_step <= SCALER_ONE {
            return self.centre.clone();
        }
        let outer = config.y_coeff_outer;
        let middle = config.y_coeff_middle;
        self.centre
            .iter()
            .enumerate()
            .map(|(col, centre_px)| {
                let above_px = self.above[col];
                let below_px = below[col];
                std::array::from_fn(|ch| {
                    let edges = u32::from(above_px[ch]) + u32::from(below_px[ch]);
                    let sum = edges * outer + u32::from(centre_px[ch]) * middle;
                    u8::try_from(sum >> 8).unwrap_or(0xFF)
                })
            })
            .collect()
    }

    fn interpolate(
        &mut self,
        config: &RttConfig,
        end: u32,
        lower: Vec<[u8; 4]>,
        sink: &mut VramWriteSink<'_>,
    ) {
        let step = u64::from(config.vertical_step);
        let phase = if config.second_field {
            u64::from(SCALER_ONE)
        } else {
            0
        };
        let end_scaled = u64::from(end) * u64::from(SCALER_ONE);
        while self.destination <= config.clip_y_max {
            let position = u64::from(self.destination) * step + phase;
            if position >= end_scaled {
                break;
            }
            if let Some(ref line) = self.pending {
                sink.store_line(self.destination - 1, line);
            }
            let frac = u32::try_from(position % u64::from(SCALER_ONE)).unwrap_or(0);
            let blended: Vec<[u8; 4]> = self
                .filtered
                .iter()
                .zip(&lower)
                .map(|(upper_px, lower_px)| {
                    std::array::from_fn(|ch| {
                        let a = u32::from(upper_px[ch]);
                        let b = u32::from(lower_px[ch]);
                        ((a * (SCALER_ONE - frac) + b * frac) / SCALER_ONE).to_le_bytes()[0]
                    })
                })
                .collect();
            self.pending = Some(blended);
            self.destination += 1;
        }
        self.filtered = lower;
    }
}

fn run_vertical_scaler(
    config: &RttConfig,
    native_pixels: &[[u8; 4]],
    native_w: u32,
    native_h: u32,
    sink: &mut VramWriteSink<'_>,
) {
    let mut state: Option<VerticalScalerState> = None;
    for row_y in 0..native_h {
        let below = horizontal_scale_line(row_slice(native_pixels, native_w, row_y), config.half_x);
        if let Some(scaler) = &mut state {
            let filt = scaler.filter(config, &below);
            scaler.interpolate(config, row_y - 1, filt, sink);
            scaler.above = std::mem::replace(&mut scaler.centre, below);
        } else {
            state = Some(VerticalScalerState {
                above: below.clone(),
                centre: below,
                filtered: Vec::new(),
                destination: config.clip_y_min,
                pending: None,
            });
        }
    }
    if let Some(mut scaler) = state {
        let last = scaler.filter(config, &scaler.centre);
        scaler.interpolate(config, native_h - 1, last.clone(), sink);
        scaler.interpolate(config, native_h, last, sink);
        if let Some(line) = scaler.pending.take() {
            if u64::from(scaler.destination) * u64::from(config.vertical_step)
                <= u64::from(native_h) * u64::from(SCALER_ONE)
            {
                sink.store_line(scaler.destination - 1, &line);
            }
        }
    }
}

fn coalesce_page_ranges(pages: &BTreeSet<u32>, geometry: VramGeometry) -> Vec<(u32, u32)> {
    let mut ranges = Vec::new();
    let max_bytes = geometry.bytes();
    let mut iter = pages.iter().copied();
    let Some(mut run_start) = iter.next() else {
        return ranges;
    };
    let mut run_end = run_start;
    for page in iter {
        if page == run_end + 1 {
            run_end = page;
        } else {
            push_page_span(&mut ranges, run_start, run_end, max_bytes);
            run_start = page;
            run_end = page;
        }
    }
    push_page_span(&mut ranges, run_start, run_end, max_bytes);
    ranges
}

fn push_page_span(out: &mut Vec<(u32, u32)>, first_page: u32, last_page: u32, max_bytes: u32) {
    let offset = first_page.saturating_mul(PAGE_BYTES);
    if offset >= max_bytes {
        return;
    }
    let page_count = last_page.saturating_sub(first_page).saturating_add(1);
    let len = page_count
        .saturating_mul(PAGE_BYTES)
        .min(max_bytes - offset);
    if len > 0 {
        out.push((offset, len));
    }
}
