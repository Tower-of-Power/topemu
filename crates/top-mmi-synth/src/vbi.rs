// SPDX-License-Identifier: MPL-2.0
//! `LaserDisc` VBI 24-bit biphase painter per `crates/top-content/src/mmi/mod.rs` note 12.
//!
//! Only the full `910 × 525` raster carries VBI (`crates/top-content/src/mmi/mod.rs` notes 5-8 and 12).
//! Rows are fixed at array indices `15/16` (Field A, 1-based lines 16/17) and
//! `278/279` (Field B, 1-based lines 279/280), with Field B starting at row
//! `263`. Smaller rasters carry no VBI and never scale row indices.
//!
//! At `W = 910`, a 2 µs biphase cell spans exact rational width
//! `c = 910 * 525 * (30000 / 1001) * (2 / 1_000_000) = 910 * 9 / 286 ≈ 28.636`
//! pixels.
//!
//! Sync trigger scan: smallest `x` in `[floor(0.15 W), floor(0.25 W))` where
//! `x .. x + floor(c / 4)` all have every RGB channel `>= 128`.
//! Origin: `origin = x - floor(c / 2)`.
//! Bit `i` (`0..=23`, MSB first) samples at `origin + floor((i + 1/4) c)` and
//! `origin + floor((i + 3/4) c)` with threshold `>= 192`.
//! Low then high = `1`; high then low = `0`; equal levels invalidate the row.

/// Required picture width for VBI extraction (`crates/top-content/src/mmi/mod.rs` notes 5-8 and 12).
pub const VBI_REQUIRED_WIDTH: u32 = 910;

/// Required picture height for VBI extraction (`crates/top-content/src/mmi/mod.rs` notes 5-8 and 12).
pub const VBI_REQUIRED_HEIGHT: u32 = 525;

/// Fixed first row of Field B on the full `910 × 525` raster (`crates/top-content/src/mmi/mod.rs` notes 5-8).
pub const FIELD_B_START_ROW: u32 = 263;

/// Fixed zero-based VBI array rows on the `910 × 525` raster (`crates/top-content/src/mmi/mod.rs` note 12).
pub const SPEC_VBI_ROWS: VbiRows = VbiRows {
    field_b_start: FIELD_B_START_ROW,
    field_a_primary: 15,
    field_a_secondary: 16,
    field_b_primary: 278,
    field_b_secondary: 279,
};

/// CAV picture-stop VBI code (`$82CFFF`), cited by `crates/top-content/src/mmi/mod.rs` note 12
/// and `crates/top-laseractive/src/transport.rs` §4.
pub const VBI_CAV_STOP: u32 = 0x82_CFFF;

/// Arbitrary valid synthetic 24-bit VBI code for lead-in test pictures
/// (bit 23 set for rising sync key, distinct from `$82CFFF`; not cited by
/// Tower's specs and not a hardware standard claim).
pub const VBI_LEAD_IN: u32 = 0x88_FFFF;

/// Arbitrary valid synthetic 24-bit VBI code for lead-out test pictures
/// (bit 23 set for rising sync key, distinct from `$82CFFF`; not cited by
/// Tower's specs and not a hardware standard claim).
pub const VBI_LEAD_OUT: u32 = 0x80_EEEE;

/// Arbitrary valid synthetic 24-bit VBI code for CLV test pictures
/// (bit 23 set for rising sync key, distinct from `$82CFFF`; not cited by
/// Tower's specs and not a hardware standard claim).
pub const VBI_CLV_CODE: u32 = 0x87_FFFF;

/// Builds an arbitrary valid synthetic 24-bit VBI code carrying a 5-digit
/// BCD-packed picture number (`0..=79_999`) with bit 23 set (`0xF8_0000 | bcd5`).
///
/// This encoding is a synthetic test convenience only (distinct from `$82CFFF`,
/// with bit 23 set for the rising sync key); Tower's specs do not prescribe a
/// non-stop picture-number VBI bit layout.
#[must_use]
pub const fn vbi_cav_picture(picture_number: u32) -> u32 {
    let clamped = if picture_number > 79_999 {
        79_999
    } else {
        picture_number
    };
    let d4 = clamped / 10_000;
    let d3 = (clamped / 1_000) % 10;
    let d2 = (clamped / 100) % 10;
    let d1 = (clamped / 10) % 10;
    let d0 = clamped % 10;
    0xF8_0000 | (d4 << 16) | (d3 << 12) | (d2 << 8) | (d1 << 4) | d0
}

/// Builds an arbitrary valid synthetic 24-bit VBI code carrying `(hours, minutes)`
/// with bit 23 set (`0xF0_0000 | ((hours % 8) << 16) | (bcd(minutes % 60) << 8) | 0xDD`).
///
/// This encoding is a synthetic test convenience only (distinct from `$82CFFF`,
/// with bit 23 set for the rising sync key); Tower's specs do not prescribe a
/// CLV timecode VBI bit layout.
#[must_use]
pub const fn vbi_clv_timecode(hours: u32, minutes: u32) -> u32 {
    let h = hours % 8;
    let m = minutes % 60;
    let m_bcd = ((m / 10) << 4) | (m % 10);
    0xF0_0000 | (h << 16) | (m_bcd << 8) | 0xDD
}

/// Fixed zero-based array row indices for VBI lines on the `910 × 525` raster.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VbiRows {
    /// First row of Field B (`263`).
    pub field_b_start: u32,
    /// Field A primary VBI row (1-based line 16 -> array row `15`).
    pub field_a_primary: u32,
    /// Field A secondary VBI row (1-based line 17 -> array row `16`).
    pub field_a_secondary: u32,
    /// Field B primary VBI row (1-based line 279 -> array row `278`).
    pub field_b_primary: u32,
    /// Field B secondary VBI row (1-based line 280 -> array row `279`).
    pub field_b_secondary: u32,
}

/// Content to paint into one VBI scanline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VbiRowPattern {
    /// Blank black row (no VBI signal; decodes to 0).
    #[default]
    Empty,
    /// Valid 24-bit biphase code. Bit 23 (`0x80_0000`) must be set so bit 0
    /// provides the rising sync key expected by `crates/top-content/src/mmi/mod.rs` note 12.
    Code(u32),
    /// Valid rising sync trigger followed by equal high-high halves on bit 1
    /// (invalidates the row so the reader falls back to the secondary row).
    MalformedEqualLevels,
    /// Rising trigger painted at RGB `(160, 160, 160)` (`>= 128` trigger
    /// threshold, `< 192` bit threshold), causing equal low-low halves.
    SubThreshold,
}

/// Primary and secondary VBI rows for one field (A or B).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FieldVbi {
    /// Primary scanline (1-based line 16 for field A, 279 for field B).
    pub primary: VbiRowPattern,
    /// Secondary fallback scanline (1-based line 17 for field A, 280 for field B).
    pub secondary: VbiRowPattern,
}

impl FieldVbi {
    /// No VBI codes on either row.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            primary: VbiRowPattern::Empty,
            secondary: VbiRowPattern::Empty,
        }
    }

    /// Valid code on primary row, blank secondary row.
    #[must_use]
    pub const fn primary_code(code: u32) -> Self {
        Self {
            primary: VbiRowPattern::Code(code),
            secondary: VbiRowPattern::Empty,
        }
    }

    /// Malformed primary row with a valid fallback code on the secondary row.
    #[must_use]
    pub const fn malformed_with_fallback(code: u32) -> Self {
        Self {
            primary: VbiRowPattern::MalformedEqualLevels,
            secondary: VbiRowPattern::Code(code),
        }
    }

    /// Returns `true` when both primary and secondary rows are [`VbiRowPattern::Empty`].
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        matches!(self.primary, VbiRowPattern::Empty)
            && matches!(self.secondary, VbiRowPattern::Empty)
    }
}

/// Both fields' VBI row patterns for one picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PictureVbi {
    /// Field A (lines 16/17, array rows 15/16).
    pub field_a: FieldVbi,
    /// Field B (lines 279/280, array rows 278/279).
    pub field_b: FieldVbi,
}

impl PictureVbi {
    /// Returns `true` when all four VBI rows are [`VbiRowPattern::Empty`].
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.field_a.is_empty() && self.field_b.is_empty()
    }
}

/// Paints a single VBI scanline into an RGB24 row slice of the full `910`-pixel
/// raster width (`crates/top-content/src/mmi/mod.rs` note 12).
///
/// # Panics
///
/// Panics if `width != 910`, if `row_rgb.len() != 910 * 3`, or if
/// `VbiRowPattern::Code(code)` does not fit in 24 bits with bit 23 set.
pub fn paint_vbi_row(row_rgb: &mut [u8], width: u32, pattern: VbiRowPattern) {
    assert_eq!(
        width, VBI_REQUIRED_WIDTH,
        "VBI biphase painting requires the full {VBI_REQUIRED_WIDTH}-pixel raster width"
    );
    let w = width as usize;
    assert_eq!(row_rgb.len(), w * 3, "row_rgb must have width * 3 bytes");

    // Clear the whole row to black so no stray pixel triggers early sync.
    row_rgb.fill(0);

    match pattern {
        VbiRowPattern::Empty => {}
        VbiRowPattern::Code(code) => {
            assert!(code <= 0x00FF_FFFF, "VBI code must fit in 24 bits");
            assert!(
                (code & 0x80_0000) != 0,
                "VBI code 0x{code:06X} must have bit 23 set for rising sync key"
            );
            paint_biphase_bits(row_rgb, width, code, 255, None);
        }
        VbiRowPattern::MalformedEqualLevels => {
            // Paint a valid rising bit 0 (sync trigger), then force bit 1 to
            // high-high so the decoder rejects the row as equal levels.
            paint_biphase_bits(row_rgb, width, VBI_CAV_STOP, 255, Some(1));
        }
        VbiRowPattern::SubThreshold => {
            // RGB 160 passes the >=128 sync window but fails the >=192 bit level.
            paint_biphase_bits(row_rgb, width, VBI_CAV_STOP, 160, None);
        }
    }
}

fn paint_biphase_bits(
    row_rgb: &mut [u8],
    width: u32,
    code: u32,
    high_level: u8,
    force_equal_high_bit: Option<usize>,
) {
    let w = u64::from(width);
    // Sync trigger position x strictly inside [floor(0.15 W), floor(0.25 W)).
    let x = (w * 18) / 100;
    // Exact half-cell floor(c / 2) where c = w * 9 / 286.
    let half_c = (w * 9) / 572;
    let origin = x - half_c;

    let set_span = |buf: &mut [u8], start: u64, end: u64, level: u8| {
        let s = usize::try_from(start.min(w)).expect("fits usize");
        let e = usize::try_from(end.min(w)).expect("fits usize");
        for px in s..e {
            let base = px * 3;
            buf[base] = level;
            buf[base + 1] = level;
            buf[base + 2] = level;
        }
    };

    for bit_idx in 0..24u64 {
        let cell_start = origin + (bit_idx * w * 9) / 286;
        let cell_mid = if bit_idx == 0 {
            // Ensure bit 0's rising edge sits at the exact chosen sync x.
            x
        } else {
            origin + ((2 * bit_idx + 1) * w * 9) / 572
        };
        let cell_end = origin + ((bit_idx + 1) * w * 9) / 286;

        if force_equal_high_bit == Some(usize::try_from(bit_idx).expect("0..24")) {
            set_span(row_rgb, cell_start, cell_end, high_level);
            continue;
        }

        let bit = (code >> (23 - bit_idx)) & 1;
        if bit == 1 {
            // Low then high = 1.
            set_span(row_rgb, cell_start, cell_mid, 0);
            set_span(row_rgb, cell_mid, cell_end, high_level);
        } else {
            // High then low = 0.
            set_span(row_rgb, cell_start, cell_mid, high_level);
            set_span(row_rgb, cell_mid, cell_end, 0);
        }
    }
}
