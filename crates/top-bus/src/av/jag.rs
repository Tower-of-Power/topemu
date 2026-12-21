// SPDX-License-Identifier: MPL-2.0
//! Atari Jaguar native pixel codec (ADR-0035, "Native video and audio").
//!
//! # Used in
//! Jaguar and Jaguar CD fields, whose source is [`SourceId::JagTom`]. Tom
//! video produces these samples. Consumers dispatch on the field source
//! before they inspect any bit of a sample.
//!
//! # Overview
//! Each dot is one [`PixelCode`] tapped before colour conversion. RGB24 and
//! the driven border carry expanded components. The 16-bit modes carry the
//! native word, so border and active dots, and a mode change, can share one
//! span. `VID2` and `VID3` hash the complete word.
//!
//! # Layout
//!
//! | Sample | 31 | 30:24 | 23:18 | 17:16 | 15:0 |
//! | --- | --- | --- | --- | --- | --- |
//! | RGB24 or driven border | 0 | 16 | red high six bits | red low two bits | G in 15:8, B in 7:0 |
//! | CRY16 | 0 | 17 | 0 | 0 | C:R:Y word |
//! | RGB16 | 0 | 17 | 0 | 1 | R5:B5:G6 word |
//! | Mixed (VARMOD) | 0 | 17 | 0 | 2 | native word, bit 0 included |
//! | Blank or disabled output | 1 | 16 | 0 | 0 | 0 |
//!
//! # Quirks
//! 1. In mixed mode bit 0 of the word selects the format per dot: 0 is CRY,
//!    1 is RGB, which then has G in bits 5:1. The word is kept whole.
//!    Confidence: medium (green's treatment of bit 0 is U-2840). \[1\]
//! 2. RGB24 takes Tom's G,R,spare,B slot as `0xRRGGBB`; the spare byte is
//!    discarded. Confidence: medium. \[1\]
//! 3. Bit 18 is red data in an RGB24 sample. Blanking is bit 31 only.
//!    Confidence: fixed by this ABI. \[1\]\[2\]
//! 4. A zero word is not a sample. Mode 3 is reserved. Confidence: fixed by
//!    this ABI. \[1\]
//!
//! # Known unknowns
//! - U-2840: CRY coefficients, rounding and mixed-mode output bits. They
//!   affect presentation after this tap, not the stored word.
//! - VMODE 2 (external direct output) has no sample form here. A field that
//!   samples it is marked incomplete by the producer.
//!
//! # References
//! 1. `docs/adr/0035-atari-jaguar-family.md`, "Native video and audio".
//! 2. `docs/adr/0030-pixelcode-and-source-id.md`.

use super::{PixelCode, SourceId};

const CRY16: u8 = 0;
const RGB16: u8 = 1;
const MIXED: u8 = 2;

/// One decoded dot of a [`SourceId::JagTom`] field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JagSample {
    /// RGB24 active video or the driven RGB border, as `[r, g, b]`.
    Rgb([u8; 3]),
    Cry16(u16),
    Rgb16(u16),
    /// VARMOD: bit 0 of the word selects CRY (0) or RGB (1).
    Mixed(u16),
    /// Raster blanking or disabled output.
    Blank,
}

impl JagSample {
    #[must_use]
    pub const fn encode(self) -> PixelCode {
        match self {
            Self::Rgb(rgb) => PixelCode::rgb888(SourceId::JagTom, Some(rgb)),
            Self::Blank => PixelCode::rgb888(SourceId::JagTom, None),
            Self::Cry16(word) => native(CRY16, word),
            Self::Rgb16(word) => native(RGB16, word),
            Self::Mixed(word) => native(MIXED, word),
        }
    }

    /// Decode a sample from a [`SourceId::JagTom`] field. Returns `None` for
    /// a foreign tag, nonzero reserved bits or noncanonical blank.
    #[must_use]
    pub const fn decode(code: PixelCode) -> Option<Self> {
        let [top, mode, hi, lo] = code.0.to_be_bytes();
        let word = u16::from_be_bytes([hi, lo]);
        if code.source_tag() == SourceId::JagTom as u8 {
            return if !code.is_blank(SourceId::JagTom) {
                Some(Self::Rgb([mode, hi, lo]))
            } else if mode == 0 && word == 0 {
                Some(Self::Blank)
            } else {
                None
            };
        }
        // The full top byte also rejects bit 31 on a native word.
        if top != SourceId::JagTomNative as u8 {
            return None;
        }
        match mode {
            CRY16 => Some(Self::Cry16(word)),
            RGB16 => Some(Self::Rgb16(word)),
            MIXED => Some(Self::Mixed(word)),
            _ => None,
        }
    }
}

const fn native(mode: u8, word: u16) -> PixelCode {
    let [hi, lo] = word.to_be_bytes();
    PixelCode(SourceId::JagTomNative.pixel_tag() | u32::from_be_bytes([0, mode, hi, lo]))
}

#[cfg(test)]
mod tests {
    use super::super::{Aperture, Field, FieldInfo, FieldWriter, FrameSink, Parity, SourceLine};
    use super::super::{SourceSpan, Span, VideoStandard};
    use super::*;
    use top_state::{Put, Xxh64};

    /// ADR-0035's layout table, with one word for every row and mode.
    const VECTORS: [(JagSample, u32); 9] = [
        (JagSample::Rgb([0, 0, 0]), 0x1000_0000),
        (JagSample::Rgb([0x04, 0, 0]), 0x1004_0000),
        (JagSample::Rgb([0x12, 0x34, 0x56]), 0x1012_3456),
        (JagSample::Rgb([0xff, 0xff, 0xff]), 0x10ff_ffff),
        (JagSample::Blank, 0x9000_0000),
        (JagSample::Cry16(0xabcd), 0x1100_abcd),
        (JagSample::Rgb16(0xffff), 0x1101_ffff),
        (JagSample::Mixed(0x0001), 0x1102_0001),
        (JagSample::Mixed(0xfffe), 0x1102_fffe),
    ];

    #[test]
    fn every_native_mode_round_trips() {
        for (sample, word) in VECTORS {
            assert_eq!(sample.encode(), PixelCode(word));
            assert_eq!(JagSample::decode(PixelCode(word)), Some(sample));
        }
        assert!(PixelCode(0x9000_0000).is_blank(SourceId::JagTom));
        assert!(!PixelCode(0x1004_0000).is_blank(SourceId::JagTom));
        assert_eq!(
            PixelCode(0x1102_0001).rgb_components(SourceId::JagTom),
            None
        );
    }

    #[test]
    fn invalid_samples_are_rejected() {
        for word in [
            0,
            0x9000_0001, // blank with a payload
            0x9001_0000,
            0x9100_0000, // blank bit on a native word
            0x1103_0000, // reserved mode
            0x1104_0000, // reserved bit 18
            0x1180_0000, // reserved bit 23
            0x0e00_0000, // another RGB888 source
            0x1200_0000,
        ] {
            assert_eq!(JagSample::decode(PixelCode(word)), None, "{word:#010x}");
        }
    }

    const INFO: FieldInfo = FieldInfo {
        index: 0,
        complete: true,
        aperture: Aperture::FullRaster,
        standard: VideoStandard::Ntsc,
        start: 0,
        end: 1 << 40,
        parity: Parity::Progressive,
        aligned: true,
        start_cut: None,
    };

    #[test]
    fn mixed_field_hashes_the_complete_words() {
        let codes = VECTORS.map(|(sample, _)| sample.encode());
        for wide in [false, true] {
            let period = if wide { 1u64 << 32 } else { 4 };
            let mut lines = [SourceLine::default(); 1];
            let mut spans = [SourceSpan::default(); 1];
            let mut arena = [PixelCode(0); 9];
            let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut arena);
            writer.span(
                Span {
                    raster: 3,
                    start: 8,
                    period,
                },
                &codes,
            );
            let field: Field<'_> = writer.finish_source(INFO, SourceId::JagTom, 8);

            let mut expected = Xxh64::new(0);
            expected.put(if wide { b"VID3" } else { b"VID2" });
            // Parity, aligned, line count, source, raster, span count.
            expected.put(&[0, 1, 0, 0, 0, 1, 16, 0, 3, 0, 0, 0, 1]);
            if wide {
                expected.put(&[0; 8]);
                expected.put(&[0, 0, 0, 1, 0, 0, 0, 0]);
            } else {
                expected.put(&[0, 0, 0, 0, 0, 0, 0, 4]);
            }
            expected.put(&[0, 0, 0, 9]);
            for (_, word) in VECTORS {
                expected.put(&word.to_be_bytes());
            }
            expected.put(&[0; 4]); // Empty select stream.
            assert_eq!(field.digest(), Some(expected.finish()));
        }
    }

    #[test]
    fn a_short_arena_has_no_digest() {
        let mut lines = [SourceLine::default(); 1];
        let mut spans = [SourceSpan::default(); 1];
        let mut arena = [PixelCode(0); 1];
        let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut arena);
        let span = Span {
            raster: 0,
            start: 0,
            period: 4,
        };
        writer.span(span, &[JagSample::Blank.encode(); 2]);
        assert_eq!(
            writer.finish_source(INFO, SourceId::JagTom, 0).digest(),
            None
        );
    }
}
