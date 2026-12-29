// SPDX-License-Identifier: MPL-2.0
//! Deterministic frame comparison tool for GPU-vs-software parity (ADR-0096).
//!
//! ## Overview
//!
//! Under Dreamcast Plan D8 and ADR-0060 §5, a GPU renderer is admissible in
//! `Play` only when its output equals the software reference (`top-pvr2`)
//! pixel for pixel across the PVR-24 fixture corpus. This module provides:
//!
//! - [`compare_rgba8`] and [`compare_rgb565`] for deterministic row-major
//!   `(y, x)` pixel comparison with optional [`CompareMask`] regions.
//! - [`FrameDiff`] and [`PixelMismatch`] reporting exact equality, opt-in
//!   diagnostic channel tolerance, differing pixel counts, maximum channel
//!   delta, and the first mismatched pixel coordinate.
//! - [`render_diff_heatmap`] producing an amplified RGBA8 diagnostic image.
//! - [`ParityReport`] aggregating per-feature corpus results for `GPU-08`.
//!
//! ## References
//!
//! - `docs/adr/0096-gpu-3d-draw-path-and-frame-comparison.md` (§4)
//! - `docs/adr/0060-dreamcast-family.md` (§5)
//! - `docs/research/dc/plan.md` (decision D8, tickets K-07 and GPU-08)

#![forbid(unsafe_code)]

use std::fmt;

use crate::Rect;

/// Errors returned when frame dimensions, buffer sizes, or masks are invalid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompareError {
    /// Frame width or height is zero.
    ZeroDimensions { width: u32, height: u32 },
    /// Frame pixel or byte count overflows integer bounds.
    DimensionsOverflow { width: u32, height: u32 },
    /// Expected pixel buffer length does not match `width * height * bpp`.
    ExpectedBufferLength { expected: usize, actual: usize },
    /// Actual pixel buffer length does not match `width * height * bpp`.
    ActualBufferLength { expected: usize, actual: usize },
    /// Comparison mask rectangle extends outside `(width, height)`.
    MaskOutOfBounds { mask: Rect, width: u32, height: u32 },
    /// Comparison mask selects zero pixels to compare.
    EmptyMask { mask: Rect },
}

impl fmt::Display for CompareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::ZeroDimensions { width, height } => {
                write!(
                    f,
                    "comparison dimensions must be non-zero, got {width}x{height}"
                )
            }
            Self::DimensionsOverflow { width, height } => {
                write!(
                    f,
                    "comparison dimensions {width}x{height} overflow buffer size"
                )
            }
            Self::ExpectedBufferLength { expected, actual } => write!(
                f,
                "expected frame buffer has {actual} elements, need {expected}"
            ),
            Self::ActualBufferLength { expected, actual } => write!(
                f,
                "actual frame buffer has {actual} elements, need {expected}"
            ),
            Self::MaskOutOfBounds {
                mask,
                width,
                height,
            } => write!(
                f,
                "mask ({}, {} + {}x{}) exceeds frame bounds {width}x{height}",
                mask.x, mask.y, mask.width, mask.height
            ),
            Self::EmptyMask { mask } => write!(
                f,
                "mask ({}, {} + {}x{}) leaves zero pixels to compare",
                mask.x, mask.y, mask.width, mask.height
            ),
        }
    }
}

impl std::error::Error for CompareError {}

/// Optional rectangular region filter applied during frame comparison.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CompareMask {
    /// Compare every pixel in `0..width`, `0..height`.
    #[default]
    Full,
    /// Compare only pixels inside `rect` (`x..x+width`, `y..y+height`).
    Include(Rect),
    /// Compare every pixel except those inside `rect`.
    Exclude(Rect),
}

impl CompareMask {
    /// Validate that any mask rectangle lies inside `(width, height)` and
    /// leaves at least one pixel to compare.
    ///
    /// # Errors
    ///
    /// Returns [`CompareError::EmptyMask`] when a mask rectangle has zero area
    /// or excludes the entire frame, or [`CompareError::MaskOutOfBounds`] if
    /// the rectangle extends past the frame dimensions or overflows `u32`.
    pub fn validate(self, width: u32, height: u32) -> Result<(), CompareError> {
        let (rect, is_exclude) = match self {
            Self::Full => return Ok(()),
            Self::Include(rect) => (rect, false),
            Self::Exclude(rect) => (rect, true),
        };
        if rect.width == 0 || rect.height == 0 {
            return Err(CompareError::EmptyMask { mask: rect });
        }
        let right = rect.x.checked_add(rect.width);
        let bottom = rect.y.checked_add(rect.height);
        if !(right.is_some_and(|r| r <= width) && bottom.is_some_and(|b| b <= height)) {
            return Err(CompareError::MaskOutOfBounds {
                mask: rect,
                width,
                height,
            });
        }
        if is_exclude && rect.x == 0 && rect.y == 0 && rect.width == width && rect.height == height
        {
            return Err(CompareError::EmptyMask { mask: rect });
        }
        Ok(())
    }

    /// Return `true` when pixel `(x, y)` participates in the comparison.
    #[must_use]
    pub const fn includes(self, x: u32, y: u32) -> bool {
        match self {
            Self::Full => true,
            Self::Include(rect) => rect_contains(rect, x, y),
            Self::Exclude(rect) => !rect_contains(rect, x, y),
        }
    }
}

const fn rect_contains(rect: Rect, x: u32, y: u32) -> bool {
    x >= rect.x && y >= rect.y && x - rect.x < rect.width && y - rect.y < rect.height
}

/// First mismatched pixel encountered in row-major `(y, x)` scan order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelMismatch {
    pub x: u32,
    pub y: u32,
    pub expected: [u8; 4],
    pub actual: [u8; 4],
    pub max_channel_diff: u8,
}

/// Deterministic summary of comparing two frames pixel by pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameDiff {
    pub width: u32,
    pub height: u32,
    pub total_pixels: u64,
    pub pixels_compared: u64,
    pub full_frame: bool,
    pub differing_pixels: u64,
    pub max_channel_diff: u8,
    pub first_mismatch: Option<PixelMismatch>,
}

impl FrameDiff {
    /// Return `true` when at least one pixel was compared and every compared
    /// pixel matched bit-for-bit.
    #[must_use]
    pub const fn exact_equal(&self) -> bool {
        self.pixels_compared > 0 && self.differing_pixels == 0
    }

    /// Return `true` when the entire frame was compared without masking and
    /// every pixel matched bit-for-bit.
    #[must_use]
    pub const fn is_full_frame_exact(&self) -> bool {
        self.full_frame && self.exact_equal()
    }

    /// Return `true` when at least one pixel was compared and every compared
    /// pixel stayed within an explicit per-channel diagnostic tolerance
    /// (`max_channel_diff <= max_allowed_diff`).
    ///
    /// Note: Plan D8 requires [`Self::is_full_frame_exact`] for acceptance;
    /// tolerance checks are strictly opt-in diagnostic helpers (ADR-0096 §4.2).
    #[must_use]
    pub const fn within_tolerance(&self, max_allowed_diff: u8) -> bool {
        self.pixels_compared > 0 && self.max_channel_diff <= max_allowed_diff
    }
}

/// Unpack one `RGB565` pixel word into RGBA8 using MSB replication, matching
/// `crate::reference::unpack`.
#[must_use]
pub const fn unpack_rgb565(word: u16) -> [u8; 4] {
    let r5 = ((word >> 11) & 0x1F).to_le_bytes()[0];
    let g6 = ((word >> 5) & 0x3F).to_le_bytes()[0];
    let b5 = (word & 0x1F).to_le_bytes()[0];
    let r = (r5 << 3) | (r5 >> 2);
    let g = (g6 << 2) | (g6 >> 4);
    let b = (b5 << 3) | (b5 >> 2);
    [r, g, b, 255]
}

fn validated_element_count(
    width: u32,
    height: u32,
    elements_per_pixel: u64,
) -> Result<usize, CompareError> {
    if width == 0 || height == 0 {
        return Err(CompareError::ZeroDimensions { width, height });
    }
    let total = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|px| px.checked_mul(elements_per_pixel))
        .ok_or(CompareError::DimensionsOverflow { width, height })?;
    isize::try_from(total).map_err(|_| CompareError::DimensionsOverflow { width, height })?;
    usize::try_from(total).map_err(|_| CompareError::DimensionsOverflow { width, height })
}

fn max_rgba_diff(expected: [u8; 4], actual: [u8; 4]) -> u8 {
    let mut best = 0_u8;
    let mut idx = 0;
    while idx < 4 {
        let delta = expected[idx].abs_diff(actual[idx]);
        if delta > best {
            best = delta;
        }
        idx += 1;
    }
    best
}

/// Compare two tightly packed RGBA8 frames in deterministic row-major `(y, x)`
/// order.
///
/// # Errors
///
/// Returns [`CompareError`] when dimensions are zero or overflow, either
/// buffer length does not equal `width * height * 4`, or `mask` lies outside
/// `(width, height)`.
pub fn compare_rgba8(
    expected: &[u8],
    actual: &[u8],
    width: u32,
    height: u32,
    mask: CompareMask,
) -> Result<FrameDiff, CompareError> {
    let needed = validated_element_count(width, height, 4)?;
    if expected.len() != needed {
        return Err(CompareError::ExpectedBufferLength {
            expected: needed,
            actual: expected.len(),
        });
    }
    if actual.len() != needed {
        return Err(CompareError::ActualBufferLength {
            expected: needed,
            actual: actual.len(),
        });
    }
    mask.validate(width, height)?;

    let mut pixels_compared = 0_u64;
    let mut differing_pixels = 0_u64;
    let mut max_channel_diff = 0_u8;
    let mut first_mismatch = None;

    let mut exp_chunks = expected.chunks_exact(4);
    let mut act_chunks = actual.chunks_exact(4);
    for y in 0..height {
        for x in 0..width {
            let Some(exp_px) = exp_chunks.next() else {
                break;
            };
            let Some(act_px) = act_chunks.next() else {
                break;
            };
            if !mask.includes(x, y) {
                continue;
            }
            pixels_compared += 1;
            let exp_rgba = [exp_px[0], exp_px[1], exp_px[2], exp_px[3]];
            let act_rgba = [act_px[0], act_px[1], act_px[2], act_px[3]];
            let delta = max_rgba_diff(exp_rgba, act_rgba);
            if delta > 0 {
                differing_pixels += 1;
                if delta > max_channel_diff {
                    max_channel_diff = delta;
                }
                if first_mismatch.is_none() {
                    first_mismatch = Some(PixelMismatch {
                        x,
                        y,
                        expected: exp_rgba,
                        actual: act_rgba,
                        max_channel_diff: delta,
                    });
                }
            }
        }
    }

    let total_pixels = u64::from(width) * u64::from(height);
    let full_frame = pixels_compared == total_pixels && total_pixels > 0;

    Ok(FrameDiff {
        width,
        height,
        total_pixels,
        pixels_compared,
        full_frame,
        differing_pixels,
        max_channel_diff,
        first_mismatch,
    })
}

/// Compare two tightly packed `RGB565` (`u16`) frames after deterministic
/// expansion to RGBA8 via [`unpack_rgb565`].
///
/// # Errors
///
/// Returns [`CompareError`] when dimensions are zero or overflow, either slice
/// length does not equal `width * height`, or `mask` lies outside
/// `(width, height)`.
pub fn compare_rgb565(
    expected: &[u16],
    actual: &[u16],
    width: u32,
    height: u32,
    mask: CompareMask,
) -> Result<FrameDiff, CompareError> {
    let needed = validated_element_count(width, height, 1)?;
    if expected.len() != needed {
        return Err(CompareError::ExpectedBufferLength {
            expected: needed,
            actual: expected.len(),
        });
    }
    if actual.len() != needed {
        return Err(CompareError::ActualBufferLength {
            expected: needed,
            actual: actual.len(),
        });
    }
    mask.validate(width, height)?;

    let mut pixels_compared = 0_u64;
    let mut differing_pixels = 0_u64;
    let mut max_channel_diff = 0_u8;
    let mut first_mismatch = None;

    let mut exp_iter = expected.iter().copied();
    let mut act_iter = actual.iter().copied();
    for y in 0..height {
        for x in 0..width {
            let (Some(exp_word), Some(act_word)) = (exp_iter.next(), act_iter.next()) else {
                break;
            };
            if !mask.includes(x, y) {
                continue;
            }
            pixels_compared += 1;
            let exp_rgba = unpack_rgb565(exp_word);
            let act_rgba = unpack_rgb565(act_word);
            let delta = max_rgba_diff(exp_rgba, act_rgba);
            if delta > 0 {
                differing_pixels += 1;
                if delta > max_channel_diff {
                    max_channel_diff = delta;
                }
                if first_mismatch.is_none() {
                    first_mismatch = Some(PixelMismatch {
                        x,
                        y,
                        expected: exp_rgba,
                        actual: act_rgba,
                        max_channel_diff: delta,
                    });
                }
            }
        }
    }

    let total_pixels = u64::from(width) * u64::from(height);
    let full_frame = pixels_compared == total_pixels && total_pixels > 0;

    Ok(FrameDiff {
        width,
        height,
        total_pixels,
        pixels_compared,
        full_frame,
        differing_pixels,
        max_channel_diff,
        first_mismatch,
    })
}

/// Produce an amplified RGBA8 diff heatmap highlighting pixel mismatches.
///
/// Exact matches render as opaque black (`[0, 0, 0, 255]`). RGB differences are
/// multiplied by `amplification.max(1)` with saturation to `255`. Alpha-only
/// mismatches render in amplified magenta (`[da * amp, 0, da * amp, 255]`) so
/// they remain visible without inspecting the alpha channel.
///
/// # Errors
///
/// Returns [`CompareError`] when dimensions are zero or overflow, or either
/// input buffer length does not equal `width * height * 4`.
pub fn render_diff_heatmap(
    expected: &[u8],
    actual: &[u8],
    width: u32,
    height: u32,
    amplification: u8,
) -> Result<Vec<u8>, CompareError> {
    let needed = validated_element_count(width, height, 4)?;
    if expected.len() != needed {
        return Err(CompareError::ExpectedBufferLength {
            expected: needed,
            actual: expected.len(),
        });
    }
    if actual.len() != needed {
        return Err(CompareError::ActualBufferLength {
            expected: needed,
            actual: actual.len(),
        });
    }

    let amp = amplification.max(1);
    let mut heatmap = Vec::with_capacity(needed);
    for (exp_px, act_px) in expected.chunks_exact(4).zip(actual.chunks_exact(4)) {
        let dr = exp_px[0].abs_diff(act_px[0]);
        let dg = exp_px[1].abs_diff(act_px[1]);
        let db = exp_px[2].abs_diff(act_px[2]);
        let da = exp_px[3].abs_diff(act_px[3]);
        if dr == 0 && dg == 0 && db == 0 && da == 0 {
            heatmap.extend_from_slice(&[0, 0, 0, 255]);
        } else if dr == 0 && dg == 0 && db == 0 {
            let alpha_vis = da.saturating_mul(amp);
            heatmap.extend_from_slice(&[alpha_vis, 0, alpha_vis, 255]);
        } else {
            heatmap.extend_from_slice(&[
                dr.saturating_mul(amp),
                dg.saturating_mul(amp),
                db.saturating_mul(amp),
                255,
            ]);
        }
    }
    Ok(heatmap)
}

/// One feature's parity verdict inside a [`ParityReport`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParityEntry {
    pub feature: String,
    pub diff: FrameDiff,
}

impl ParityEntry {
    /// Return `true` when this feature compared the full frame without masking
    /// and matched pixel for pixel.
    #[must_use]
    pub const fn exact_match(&self) -> bool {
        self.diff.is_full_frame_exact()
    }
}

/// Per-feature corpus parity report matching `GPU-08` acceptance needs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParityReport {
    entries: Vec<ParityEntry>,
}

impl ParityReport {
    /// Create an empty parity report.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Record the comparison outcome for one named corpus feature.
    pub fn record(&mut self, feature: impl Into<String>, diff: FrameDiff) {
        self.entries.push(ParityEntry {
            feature: feature.into(),
            diff,
        });
    }

    /// Return all recorded feature entries in submission order.
    #[must_use]
    pub fn entries(&self) -> &[ParityEntry] {
        &self.entries
    }

    /// Total number of recorded features.
    #[must_use]
    pub fn total_features(&self) -> usize {
        self.entries.len()
    }

    /// Number of features with an exact pixel-for-pixel match.
    #[must_use]
    pub fn exact_features(&self) -> usize {
        self.entries.iter().filter(|e| e.exact_match()).count()
    }

    /// Number of features with at least one differing pixel.
    #[must_use]
    pub fn failing_features(&self) -> usize {
        self.total_features() - self.exact_features()
    }

    /// Return `true` when at least one feature was recorded and all achieved
    /// full-frame, non-empty pixel-for-pixel equality.
    #[must_use]
    pub fn all_exact(&self) -> bool {
        !self.entries.is_empty() && self.failing_features() == 0
    }

    /// Render a deterministic human-readable multi-line report summary.
    #[must_use]
    pub fn format_summary(&self) -> String {
        self.to_string()
    }
}

impl fmt::Display for ParityReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "ParityReport: {}/{} exact ({} failing)",
            self.exact_features(),
            self.total_features(),
            self.failing_features()
        )?;
        for entry in &self.entries {
            let verdict = if entry.exact_match() { "PASS" } else { "FAIL" };
            let diff = &entry.diff;
            let mask_tag = if diff.full_frame { "" } else { " [masked]" };
            if let Some(first) = diff.first_mismatch {
                writeln!(
                    f,
                    "  [{verdict}] {}{mask_tag}: {}/{} px differ (total {}), max_diff={}, first=({}, {})",
                    entry.feature,
                    diff.differing_pixels,
                    diff.pixels_compared,
                    diff.total_pixels,
                    diff.max_channel_diff,
                    first.x,
                    first.y
                )?;
            } else {
                writeln!(
                    f,
                    "  [{verdict}] {}{mask_tag}: 0/{} px differ (total {}), max_diff=0",
                    entry.feature, diff.pixels_compared, diff.total_pixels
                )?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid_rgba8(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
        let count = usize::try_from(u64::from(width) * u64::from(height)).unwrap();
        let mut buf = Vec::with_capacity(count * 4);
        for _ in 0..count {
            buf.extend_from_slice(&color);
        }
        buf
    }

    #[test]
    fn exact_equality_reports_zero_diff() {
        let frame = solid_rgba8(4, 3, [10, 20, 30, 255]);
        let diff = compare_rgba8(&frame, &frame, 4, 3, CompareMask::Full).unwrap();
        assert!(diff.exact_equal());
        assert!(diff.within_tolerance(0));
        assert_eq!(diff.width, 4);
        assert_eq!(diff.height, 3);
        assert_eq!(diff.pixels_compared, 12);
        assert_eq!(diff.differing_pixels, 0);
        assert_eq!(diff.max_channel_diff, 0);
        assert_eq!(diff.first_mismatch, None);
    }

    #[test]
    fn detects_one_lsb_mismatch_and_first_coordinates() {
        let expected = solid_rgba8(4, 3, [100, 120, 140, 255]);
        let mut actual = expected.clone();
        let offset = |x: usize, y: usize| (y * 4 + x) * 4;
        // Pixel (2, 1): +1 LSB on blue channel.
        let p1 = offset(2, 1);
        actual[p1 + 2] = 141;
        // Pixel (0, 2): +5 on red channel.
        let p2 = offset(0, 2);
        actual[p2] = 105;

        let diff = compare_rgba8(&expected, &actual, 4, 3, CompareMask::Full).unwrap();
        assert!(!diff.exact_equal());
        assert!(!diff.within_tolerance(1));
        assert!(diff.within_tolerance(5));
        assert_eq!(diff.pixels_compared, 12);
        assert_eq!(diff.differing_pixels, 2);
        assert_eq!(diff.max_channel_diff, 5);
        assert_eq!(
            diff.first_mismatch,
            Some(PixelMismatch {
                x: 2,
                y: 1,
                expected: [100, 120, 140, 255],
                actual: [100, 120, 141, 255],
                max_channel_diff: 1,
            })
        );
    }

    #[test]
    fn mask_include_and_exclude_filter_mismatches() {
        let expected = solid_rgba8(4, 4, [50, 50, 50, 255]);
        let mut actual = expected.clone();
        // Mismatch at (3, 3) only.
        let idx = (3 * 4 + 3) * 4;
        actual[idx] = 80;

        let top_left = Rect {
            x: 0,
            y: 0,
            width: 3,
            height: 3,
        };
        let included =
            compare_rgba8(&expected, &actual, 4, 4, CompareMask::Include(top_left)).unwrap();
        assert!(included.exact_equal());
        assert!(!included.full_frame);
        assert!(!included.is_full_frame_exact());
        assert_eq!(included.total_pixels, 16);
        assert_eq!(included.pixels_compared, 9);

        let bottom_right = Rect {
            x: 3,
            y: 3,
            width: 1,
            height: 1,
        };
        let excluded =
            compare_rgba8(&expected, &actual, 4, 4, CompareMask::Exclude(bottom_right)).unwrap();
        assert!(excluded.exact_equal());
        assert!(!excluded.full_frame);
        assert_eq!(excluded.total_pixels, 16);
        assert_eq!(excluded.pixels_compared, 15);
    }

    #[test]
    fn rejects_invalid_dimensions_lengths_and_masks() {
        assert_eq!(
            compare_rgba8(&[], &[], 0, 4, CompareMask::Full),
            Err(CompareError::ZeroDimensions {
                width: 0,
                height: 4,
            })
        );
        assert_eq!(
            compare_rgba8(&[0; 12], &[0; 16], 2, 2, CompareMask::Full),
            Err(CompareError::ExpectedBufferLength {
                expected: 16,
                actual: 12,
            })
        );
        assert_eq!(
            compare_rgba8(&[0; 16], &[0; 8], 2, 2, CompareMask::Full),
            Err(CompareError::ActualBufferLength {
                expected: 16,
                actual: 8,
            })
        );
        let bad_mask = Rect {
            x: 1,
            y: 1,
            width: 2,
            height: 1,
        };
        assert_eq!(
            compare_rgba8(&[0; 16], &[0; 16], 2, 2, CompareMask::Include(bad_mask)),
            Err(CompareError::MaskOutOfBounds {
                mask: bad_mask,
                width: 2,
                height: 2,
            })
        );
        let zero_area = Rect {
            x: 0,
            y: 0,
            width: 0,
            height: 2,
        };
        assert_eq!(
            compare_rgba8(&[0; 16], &[0; 16], 2, 2, CompareMask::Include(zero_area)),
            Err(CompareError::EmptyMask { mask: zero_area })
        );
        let full_exclude = Rect {
            x: 0,
            y: 0,
            width: 2,
            height: 2,
        };
        assert_eq!(
            compare_rgba8(&[0; 16], &[0; 16], 2, 2, CompareMask::Exclude(full_exclude)),
            Err(CompareError::EmptyMask { mask: full_exclude })
        );
    }

    #[test]
    fn compare_rgb565_unpacks_and_detects_diffs() {
        let white = 0xFFFF_u16;
        let almost_white = 0xFFFE_u16;
        assert_eq!(unpack_rgb565(white), [255, 255, 255, 255]);
        assert_eq!(unpack_rgb565(0x0000), [0, 0, 0, 255]);

        let expected = [white, white, white, white];
        let actual = [white, almost_white, white, white];
        let diff = compare_rgb565(&expected, &actual, 2, 2, CompareMask::Full).unwrap();
        assert!(!diff.exact_equal());
        assert_eq!(diff.differing_pixels, 1);
        assert_eq!(diff.first_mismatch.map(|m| (m.x, m.y)), Some((1, 0)));
        assert_eq!(diff.max_channel_diff, 8);
    }

    #[test]
    fn diff_heatmap_amplifies_rgb_and_alpha_only_mismatches() {
        let expected = [
            10, 20, 30, 255, // exact match
            10, 20, 30, 255, // RGB mismatch (+2, 0, +20)
            10, 20, 30, 255, // alpha-only mismatch (-3)
            10, 20, 30, 255, // exact match
        ];
        let actual = [
            10, 20, 30, 255, // exact
            12, 20, 50, 255, // RGB mismatch
            10, 20, 30, 252, // alpha-only
            10, 20, 30, 255, // exact
        ];

        let heatmap = render_diff_heatmap(&expected, &actual, 2, 2, 16).unwrap();
        assert_eq!(&heatmap[0..4], &[0, 0, 0, 255]);
        assert_eq!(&heatmap[4..8], &[32, 0, 255, 255]);
        assert_eq!(&heatmap[8..12], &[48, 0, 48, 255]);
        assert_eq!(&heatmap[12..16], &[0, 0, 0, 255]);

        // Amplification 0 clamps to 1x so mismatches remain visible.
        let unamplified = render_diff_heatmap(&expected, &actual, 2, 2, 0).unwrap();
        assert_eq!(&unamplified[4..8], &[2, 0, 20, 255]);
        assert_eq!(&unamplified[8..12], &[3, 0, 3, 255]);

        assert_eq!(
            render_diff_heatmap(&expected[..8], &actual, 2, 2, 4),
            Err(CompareError::ExpectedBufferLength {
                expected: 16,
                actual: 8,
            })
        );
    }

    #[test]
    fn parity_report_aggregates_and_formats_deterministically() {
        let frame_ok = solid_rgba8(2, 2, [40, 40, 40, 255]);
        let mut frame_bad = frame_ok.clone();
        frame_bad[4] = 43;

        let diff_ok = compare_rgba8(&frame_ok, &frame_ok, 2, 2, CompareMask::Full).unwrap();
        let diff_bad = compare_rgba8(&frame_ok, &frame_bad, 2, 2, CompareMask::Full).unwrap();

        let mut report = ParityReport::new();
        assert!(!report.all_exact());
        report.record("opaque-basic", diff_ok);
        assert!(report.all_exact());

        report.record("translucent-sort", diff_bad);
        assert!(!report.all_exact());
        assert_eq!(report.total_features(), 2);
        assert_eq!(report.exact_features(), 1);
        assert_eq!(report.failing_features(), 1);

        let summary = report.format_summary();
        assert_eq!(
            summary,
            "ParityReport: 1/2 exact (1 failing)\n  [PASS] opaque-basic: 0/4 px differ (total 4), max_diff=0\n  [FAIL] translucent-sort: 1/4 px differ (total 4), max_diff=3, first=(1, 0)\n"
        );
    }

    #[test]
    fn masked_exact_diff_cannot_pass_parity_report() {
        let expected = solid_rgba8(4, 4, [20, 20, 20, 255]);
        let mut actual = expected.clone();
        actual[(3 * 4 + 3) * 4] = 99;
        let mask = CompareMask::Include(Rect {
            x: 0,
            y: 0,
            width: 3,
            height: 3,
        });
        let masked_diff = compare_rgba8(&expected, &actual, 4, 4, mask).unwrap();
        assert!(masked_diff.exact_equal());
        assert!(!masked_diff.is_full_frame_exact());

        let mut report = ParityReport::new();
        report.record("masked-bringup", masked_diff);
        assert!(!report.all_exact());
        assert_eq!(report.exact_features(), 0);
        assert_eq!(report.failing_features(), 1);
        assert_eq!(
            report.format_summary(),
            "ParityReport: 0/1 exact (1 failing)\n  [FAIL] masked-bringup [masked]: 0/9 px differ (total 16), max_diff=0\n"
        );
    }
}
