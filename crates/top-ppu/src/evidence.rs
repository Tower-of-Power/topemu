// SPDX-License-Identifier: MPL-2.0
//! Canonical NES video evidence encoding (`NESV` v1, ADR-0029 §5.1) and
//! zero-array deterministic colour-subcarrier phase reconstruction (`S-NES-PPU` §10).
//!
//! `NESV` v1 hashes exclusively the PPU's digital dot stream (6-bit post-grayscale
//! palette index, 3 normalized logical R/G/B emphasis bits, and explicit dot class)
//! together with scalar raster timing and carrier-phase metadata. Presentation
//! palettes, `.pal` imports, overscan crops, and composite/artifact filters sit
//! strictly downstream and never alter `NESV` v1 digests.

use top_bus::av::{Field, Parity, PixelCode, SourceId};
use top_state::{Pod, Put, Xxh64};
use top_time::NesTimingProfile;

use crate::bus::PpuRevision;

/// Four-byte tag opening a canonical `NESV` evidence stream (ADR-0029 §5.1).
pub const NESV_MAGIC: [u8; 4] = *b"NESV";
/// Canonical `NESV` format version (`1`).
pub const NESV_VERSION: u8 = 1;

const NES_SOURCE_BITS: u32 = (SourceId::NesPpu as u32) << 24;

/// Explicit 2-bit dot-class tag carried in `NESV` v1 `dot_code` bits `9..=10`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum DotClass {
    /// Active picture sample (`SOURCE_BLANK == 0`, `NES_BACKDROP == 0`).
    ActiveDriven = 0,
    /// Driven backdrop, border, or forced-blank palette sample
    /// (`SOURCE_BLANK == 0`, `NES_BACKDROP == 1`).
    BackdropDriven = 1,
    /// Timed blanking interval (`HSync`, `VSync`, porch, burst, or `RP2C07`
    /// black encoder gate; `SOURCE_BLANK == 1`).
    Blanking = 2,
    /// `RP2C02` dot-326 one-dot grayscale backdrop pulse
    /// (`SOURCE_BLANK == 0`, `NES_BORDER_GRAY == 1`).
    GrayscaleBorderPulse = 3,
}

impl DotClass {
    /// Decode a 2-bit `NESV` dot-class discriminant.
    #[must_use]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::ActiveDriven),
            1 => Some(Self::BackdropDriven),
            2 => Some(Self::Blanking),
            3 => Some(Self::GrayscaleBorderPulse),
            _ => None,
        }
    }
}

/// Scalar raster timing and carrier-phase metadata hashed into `NESV` v1
/// (ADR-0029 §5.1, `S-NES-PPU` §10).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NesVideoMetadata {
    /// Active regional timing profile (`Ntsc`, `Pal`, or `Dendy`).
    pub timing: NesTimingProfile,
    /// Whether this NTSC odd frame omitted pre-render dot 340 (`89,341` dots).
    pub short_frame: bool,
    /// Elapsed half-master ticks modulo 12 at the start of the field interval.
    pub phase_origin_mod12: u8,
    /// PAL alternating V-component polarity at the start of the field interval.
    pub pal_v_polarity: bool,
}

/// Normalize `PPUMASK[7:5]` emphasis bits into canonical logical `(R, G, B)` order
/// (`bit 0 = Red`, `bit 1 = Green`, `bit 2 = Blue`; `S-NES-PPU` §8).
///
/// On `RP2C02G` (NTSC), `PPUMASK[7:5]` is `(B, G, R)`. On `RP2C07` (PAL) and
/// `UA6538` (Dendy), bits 5 and 6 swap so `PPUMASK[7:5]` is `(B, R, G)`.
#[must_use]
pub const fn normalize_emphasis(mask: u8, revision: PpuRevision) -> u8 {
    let raw = (mask >> 5) & 0x07;
    if revision.swaps_rg_emphasis() {
        let green = raw & 0x01;
        let red = (raw >> 1) & 0x01;
        let blue = (raw >> 2) & 0x01;
        red | (green << 1) | (blue << 2)
    } else {
        raw
    }
}

/// Encode a canonical NES PPU dot into a [`PixelCode`] for `FrameSink` / `FieldWriter`
/// (ADR-0029 §5.1).
///
/// Blanking dots clear color and emphasis bits and set [`PixelCode::SOURCE_BLANK`].
/// Driven backdrop, border, and forced-blank samples keep `SOURCE_BLANK` clear.
#[must_use]
#[allow(
    clippy::cast_lossless,
    reason = "From<u8> for u32 is not const on stable Rust"
)]
pub const fn encode_pixel_code(color6: u8, emphasis_rgb: u8, class: DotClass) -> PixelCode {
    let color = (color6 & 0x3f) as u32;
    let emph = ((emphasis_rgb & 0x07) as u32) << 6;
    let raw = match class {
        DotClass::ActiveDriven => NES_SOURCE_BITS | emph | color,
        DotClass::BackdropDriven => NES_SOURCE_BITS | PixelCode::NES_BACKDROP | emph | color,
        DotClass::Blanking => NES_SOURCE_BITS | PixelCode::SOURCE_BLANK,
        DotClass::GrayscaleBorderPulse => {
            NES_SOURCE_BITS
                | PixelCode::NES_BACKDROP
                | PixelCode::NES_BORDER_GRAY
                | emph
                | (color & 0x30)
        }
    };
    PixelCode(raw)
}

/// Convert a [`PixelCode`] emitted by `SourceId::NesPpu` into its canonical 16-bit
/// `NESV` v1 `dot_code` (ADR-0029 §5.1).
///
/// Layout:
/// - `bits 0..=5`: 6-bit post-grayscale colour index (`0..=63`)
/// - `bits 6..=8`: 3 logical R/G/B emphasis bits (`bit 6 = R`, `bit 7 = G`, `bit 8 = B`)
/// - `bits 9..=10`: [`DotClass`] tag (`0..=3`)
/// - `bits 11..=15`: `0` (reserved in v1)
#[must_use]
pub const fn encode_dot_code(code: PixelCode) -> u16 {
    let raw = code.0;
    if (raw & PixelCode::SOURCE_BLANK) != 0 {
        return (DotClass::Blanking as u16) << 9;
    }
    let class = if (raw & PixelCode::NES_BORDER_GRAY) != 0 {
        DotClass::GrayscaleBorderPulse
    } else if (raw & PixelCode::NES_BACKDROP) != 0 {
        DotClass::BackdropDriven
    } else {
        DotClass::ActiveDriven
    };
    #[allow(
        clippy::cast_possible_truncation,
        reason = "masked to low 9 bits (0..=511), always fits in u16"
    )]
    let color_and_emph = (raw & 0x01ff) as u16;
    ((class as u16) << 9) | color_and_emph
}

/// Decode a 16-bit `NESV` v1 `dot_code` into `(color6, emphasis_rgb, class)`.
///
/// Returns `None` if reserved bits `11..=15` are non-zero.
#[must_use]
pub const fn decode_dot_code(dot_code: u16) -> Option<(u8, u8, DotClass)> {
    if (dot_code & !0x07ff) != 0 {
        return None;
    }
    #[allow(
        clippy::cast_possible_truncation,
        reason = "masked to 6 bits, 3 bits, and 2 bits respectively"
    )]
    let color6 = (dot_code & 0x003f) as u8;
    #[allow(clippy::cast_possible_truncation, reason = "masked to 3 bits (0..=7)")]
    let emphasis_rgb = ((dot_code >> 6) & 0x0007) as u8;
    #[allow(clippy::cast_possible_truncation, reason = "masked to 2 bits (0..=3)")]
    let class_bits = ((dot_code >> 9) & 0x0003) as u8;
    let Some(class) = DotClass::from_u8(class_bits) else {
        return None;
    };
    Some((color6, emphasis_rgb, class))
}

/// Reconstruct the exact colour-subcarrier phase modulo 12 at `(line_offset, dot)`
/// relative to the start of a field interval without storing any per-line phase table
/// (`S-NES-PPU` §10, ADR-0029 §5.1).
///
/// - `line_offset`: number of complete scanlines emitted before this line in the field.
/// - `dot`: zero-based dot index within the current line (`0..341`).
/// - `omitted_dots_before`: number of omitted NTSC odd-frame dots (`0` or `1`)
///   that occurred strictly before this dot inside the field.
///
/// Returns `(carrier_phase_mod12, pal_v_polarity_for_line)`.
#[must_use]
#[allow(
    clippy::cast_lossless,
    reason = "From<u8>/From<u16> for u32 are not const on stable Rust"
)]
pub const fn carrier_phase_at_dot(
    meta: NesVideoMetadata,
    line_offset: u16,
    dot: u16,
    omitted_dots_before: u8,
) -> (u8, bool) {
    let rev = PpuRevision::from_timing(meta.timing);
    let line_step = rev.full_line_phase_advance() as u32;
    let dot_step = rev.dot_phase_advance() as u32;
    let base = (meta.phase_origin_mod12 % 12) as u32;
    let lines = line_offset as u32;
    let dots = dot as u32;
    let omitted = omitted_dots_before as u32;
    // An omitted NTSC dot contributes 0 ticks instead of `dot_step` (8 ticks = -4 mod 12).
    // Subtract `omitted * dot_step` mod 12 by adding `omitted * (12 - (dot_step % 12))`.
    let omit_adjust = (omitted * (12 - (dot_step % 12))) % 12;
    let raw_phase = (base + lines * line_step + dots * dot_step + omit_adjust) % 12;

    let pal_v = meta.pal_v_polarity ^ ((line_offset & 1) != 0);
    // RP2C07 / PAL alternating-line phase convention applies -3 (+9 mod 12) ticks
    // on inverted-V scanlines, producing the documented 6-line repeating pattern.
    let adjusted =
        if matches!(meta.timing, NesTimingProfile::Pal | NesTimingProfile::Dendy) && pal_v {
            (raw_phase + 9) % 12
        } else {
            raw_phase
        };
    #[allow(
        clippy::cast_possible_truncation,
        reason = "adjusted is strictly in 0..12"
    )]
    (adjusted as u8, pal_v)
}

/// Append the exact ADR-0029 §5.1 `NESV` v1 big-endian evidence byte stream to `sink`.
///
/// Returns `None` if `field` is incomplete, does not come from [`SourceId::NesPpu`],
/// carries invalid metadata (`phase_origin_mod12 >= 12`), or has out-of-bounds spans.
pub fn write_nesv(field: &Field<'_>, meta: NesVideoMetadata, sink: &mut impl Put) -> Option<()> {
    if !field.info.complete || field.source != SourceId::NesPpu || meta.phase_origin_mod12 >= 12 {
        return None;
    }

    sink.put(&NESV_MAGIC);
    NESV_VERSION.put(sink);
    (meta.timing as u8).put(sink);
    let parity: u8 = match field.info.parity {
        Parity::Progressive => 0,
        Parity::Even => 1,
        Parity::Odd => 2,
    };
    parity.put(sink);
    u8::from(field.info.aligned).put(sink);
    u8::from(meta.short_frame).put(sink);
    meta.phase_origin_mod12.put(sink);
    u8::from(meta.pal_v_polarity).put(sink);

    u32::try_from(field.lines.len()).ok()?.put(sink);
    for line in field.lines {
        line.raster.put(sink);
        line.span_count.put(sink);
        let first_span = usize::try_from(line.first_span).ok()?;
        let end_span = first_span.checked_add(usize::try_from(line.span_count).ok()?)?;
        let spans = field.spans.get(first_span..end_span)?;
        for span in spans {
            let first_code = usize::try_from(span.first).ok()?;
            let end_code = first_code.checked_add(usize::from(span.count))?;
            let codes = field.codes.get(first_code..end_code)?;

            u32::try_from(span.start).ok()?.put(sink);
            u32::try_from(span.period).ok()?.put(sink);
            u32::from(span.count).put(sink);

            let mut buf = [0u8; 256];
            for chunk in codes.chunks(128) {
                for (dst, &code) in buf.chunks_exact_mut(2).zip(chunk) {
                    dst.copy_from_slice(&encode_dot_code(code).to_be_bytes());
                }
                sink.put(&buf[..chunk.len() * 2]);
            }
        }
    }
    Some(())
}

/// Compute the canonical `NESV` v1 `XXH64` (seed `0`) digest for a complete NES field
/// (ADR-0029 §5.1).
///
/// Returns `None` for incomplete, non-`NesPpu`, or malformed fields.
#[must_use]
pub fn nesv_digest(field: &Field<'_>, meta: NesVideoMetadata) -> Option<u64> {
    let mut hasher = Xxh64::new(0);
    write_nesv(field, meta, &mut hasher)?;
    Some(hasher.finish())
}

/// Convenience summary binding a canonical `NESV` v1 digest to its field metadata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NesVideoEvidence {
    /// Canonical `XXH64` (seed `0`) over the `NESV` v1 byte stream.
    pub digest: u64,
    /// Scalar timing and phase metadata bound to the field.
    pub metadata: NesVideoMetadata,
    /// Number of raster lines emitted in the field.
    pub lines: u32,
    /// Total dot count emitted across all spans in the field.
    pub dots: u32,
}

impl NesVideoEvidence {
    /// Compute canonical `NESV` v1 evidence for a complete [`Field`].
    #[must_use]
    pub fn from_field(field: &Field<'_>, metadata: NesVideoMetadata) -> Option<Self> {
        let digest = nesv_digest(field, metadata)?;
        let lines = u32::try_from(field.lines.len()).ok()?;
        let dots = u32::try_from(field.codes.len()).ok()?;
        Some(Self {
            digest,
            metadata,
            lines,
            dots,
        })
    }
}
