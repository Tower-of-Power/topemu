// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS pictures from the native GTIA field.
//!
//! Every colour clock holds two half-clock luminances and one hue. A visible
//! pixel keeps its own luminance and takes the mean chroma of itself and the
//! pixel at the same position on the previous raster line (see the palette
//! module). A blank or missing neighbour, including above raster 0, leaves the
//! pixel with its own chroma. A blank pixel is black.
//!
//! The picture is a function of the field alone: nothing carries over from an
//! earlier field, and no machine state is read or written (ADR-0005 final
//! presentation).
//!
//! The television aspect uses a square-pixel rate of 7.375 MHz (Rec. 601 /
//! ITU-R BT.470, as in ADR-0029 §5.1) over the half-clock rate of
//! 159,610,272 * 2 / 45 Hz.

use alloc::vec::Vec;
use core::num::NonZeroU64;

use top_core::av::{Field, PixelCode, SourceId, VideoStandard};
use top_host_api::{FieldInfo, FrameRef, PixelFormat, Ratio};

use super::palette::mixed;

/// Ticks of one colour clock (ADR-0039 §2).
const COLOUR_TICKS: u64 = 45;
/// Half-clock pixels on a line.
const WIDTH: usize = 456;
/// Raster lines of a PAL field.
const HEIGHT: usize = 312;
const NTSC_HEIGHT: usize = 262;
/// A blank sample. Colour codes occupy the low eight bits.
const BLANK: u16 = 0x100;

/// Part of the raster a picture shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum A8Crop {
    /// Displayable GTIA window, excluding horizontal and vertical blanking.
    #[default]
    Active,
    FullRaster,
}

impl A8Crop {
    fn bounds(self, height: usize) -> (core::ops::Range<usize>, core::ops::Range<usize>) {
        match self {
            Self::Active => (68..444, 8..248),
            Self::FullRaster => (0..WIDTH, 0..height),
        }
    }
}

/// The retained picture and its scratch raster.
#[derive(Default)]
pub struct A8PalPicture {
    info: Option<FieldInfo>,
    crop: A8Crop,
    samples: Vec<u16>,
    pixels: Vec<u8>,
}

impl A8PalPicture {
    pub(super) const fn clear(&mut self) {
        self.info = None;
    }

    /// Colour one PAL field as XRGB8888, replacing the retained picture.
    /// Returns false, leaving no picture, for a field of another source or
    /// television standard. An incomplete field shows its missing parts black.
    pub fn render(&mut self, field: &Field<'_>, crop: A8Crop) -> bool {
        self.info = None;
        if field.source != SourceId::A8Gtia || field.info.standard != VideoStandard::Pal {
            return false;
        }
        sample(&mut self.samples, field, HEIGHT);
        let (x, y) = crop.bounds(HEIGHT);
        self.pixels.clear();
        self.pixels.reserve(x.len() * y.len() * 4);
        for raster in y {
            for column in x.clone() {
                let at = raster * WIDTH + column;
                let current = self.samples[at];
                let pixel = if current == BLANK {
                    0
                } else {
                    let previous = at
                        .checked_sub(WIDTH)
                        .map(|above| self.samples[above])
                        .filter(|&sample| sample != BLANK)
                        .unwrap_or(current);
                    mixed(current.to_le_bytes()[0], previous.to_le_bytes()[0])
                };
                self.pixels.extend_from_slice(&pixel.to_ne_bytes());
            }
        }
        self.crop = crop;
        self.info = Some(crate::project_info(field.info));
        true
    }

    /// The last rendered picture.
    #[must_use]
    pub fn frame(&self) -> Option<FrameRef<'_>> {
        let (x, y) = self.crop.bounds(HEIGHT);
        let width = u32::try_from(x.len()).unwrap_or_default();
        let height = u32::try_from(y.len()).unwrap_or_default();
        Some(FrameRef {
            pixels: &self.pixels,
            width,
            height,
            pitch: width * 4,
            format: PixelFormat::Xrgb8888,
            aspect: Ratio {
                numerator: u64::from(width) * 13_828_125,
                denominator: NonZeroU64::new(u64::from(height) * 13_300_856)?,
            },
            field: Some(self.info.as_ref()?),
        })
    }
}

/// The retained NTSC picture and its scratch raster.
#[derive(Default)]
pub struct A8NtscPicture {
    info: Option<FieldInfo>,
    crop: A8Crop,
    samples: Vec<u16>,
    pixels: Vec<u8>,
}

impl A8NtscPicture {
    pub(super) const fn clear(&mut self) {
        self.info = None;
    }

    /// Render an NTSC field with the shared uncorrected Reference colours (U-3367).
    pub fn render(&mut self, field: &Field<'_>, crop: A8Crop) -> bool {
        self.info = None;
        if field.source != SourceId::A8Gtia || field.info.standard != VideoStandard::Ntsc {
            return false;
        }
        sample(&mut self.samples, field, NTSC_HEIGHT);
        let (x, y) = crop.bounds(NTSC_HEIGHT);
        self.pixels.clear();
        self.pixels.reserve(x.len() * y.len() * 4);
        for raster in y {
            for &sample in &self.samples[raster * WIDTH + x.start..raster * WIDTH + x.end] {
                let pixel = if sample == BLANK {
                    0
                } else {
                    super::palette::a8_pal_colour(sample.to_le_bytes()[0])
                };
                self.pixels.extend_from_slice(&pixel.to_ne_bytes());
            }
        }
        self.crop = crop;
        self.info = Some(crate::project_info(field.info));
        true
    }

    #[must_use]
    pub fn frame(&self) -> Option<FrameRef<'_>> {
        let (width, height, aspect) = geometry(self.crop, VideoStandard::Ntsc);
        Some(FrameRef {
            pixels: &self.pixels,
            width,
            height,
            pitch: width * 4,
            format: PixelFormat::Xrgb8888,
            aspect,
            field: Some(self.info.as_ref()?),
        })
    }
}

pub(super) fn geometry(crop: A8Crop, standard: VideoStandard) -> (u32, u32, Ratio) {
    let (x, y) = crop.bounds(if standard == VideoStandard::Pal {
        HEIGHT
    } else {
        NTSC_HEIGHT
    });
    let width = u32::try_from(x.len()).unwrap_or_default();
    let height = u32::try_from(y.len()).unwrap_or_default();
    let aspect = match standard {
        VideoStandard::Pal => super::ratio(
            u64::from(width) * 13_828_125,
            u64::from(height) * 13_300_856,
        ),
        _ => super::ratio(4, 3),
    };
    (width, height, aspect)
}

/// Lay the field's words out by raster line and half-clock column.
fn sample(samples: &mut Vec<u16>, field: &Field<'_>, height: usize) {
    samples.clear();
    samples.resize(WIDTH * height, BLANK);
    for line in field.lines {
        let Some(row) = samples
            .chunks_exact_mut(WIDTH)
            .nth(usize::from(line.raster))
        else {
            continue;
        };
        let spans = line.first_span..line.first_span + line.span_count;
        for span in &field.spans[spans.start as usize..spans.end as usize] {
            let first = span.first as usize;
            let start = usize::try_from(span.start / COLOUR_TICKS)
                .unwrap_or(WIDTH)
                .saturating_mul(2);
            if start >= WIDTH {
                continue;
            }
            let words = &field.codes[first..first + usize::from(span.count)];
            for (n, &word) in words.iter().enumerate() {
                if let Some(pair) = row.get_mut(start + 2 * n..start + 2 * n + 2) {
                    pair.copy_from_slice(&[half(word, 0), half(word, 4)]);
                }
            }
        }
    }
}
/// The colour code of one half of a native word, whose left and right
/// luminances are at bits 0 and 4 and whose hue is at bits 8–11.
fn half(word: PixelCode, shift: u32) -> u16 {
    if word.0 & PixelCode::SOURCE_BLANK != 0 {
        return BLANK;
    }
    let code = ((word.0 >> 4) & 0xf0) | ((word.0 >> shift) & 0x0f);
    u16::from(code.to_le_bytes()[0])
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use top_core::av::{
        Aperture, FieldInfo, FieldWriter, FrameSink, Parity, SourceLine, SourceSpan, Span,
    };

    use super::*;
    use crate::a8_pal_colour;

    const BLANK_WORD: PixelCode = PixelCode(PixelCode::SOURCE_BLANK);

    fn word(hue: u32, left: u32, right: u32) -> PixelCode {
        PixelCode(SourceId::A8Gtia.pixel_tag() | hue << 8 | right << 4 | left)
    }

    /// Render a field of short runs, each `(raster, colour clock, words)`.
    fn render_into(
        picture: &mut A8PalPicture,
        runs: &[(u16, u64, &[PixelCode])],
        source: SourceId,
        standard: VideoStandard,
        crop: A8Crop,
    ) -> bool {
        let mut lines = vec![SourceLine::default(); 8];
        let mut spans = vec![SourceSpan::default(); 8];
        let mut codes = vec![PixelCode(0); 64];
        let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        for &(raster, x, words) in runs {
            let origin = u64::from(raster) * 228 * COLOUR_TICKS;
            writer.raster_span(
                origin,
                Span {
                    raster,
                    start: origin + x * COLOUR_TICKS,
                    period: COLOUR_TICKS,
                },
                words,
            );
        }
        let mut field = writer.finish(FieldInfo {
            index: 3,
            complete: true,
            aperture: Aperture::FullRaster,
            standard,
            start: 0,
            end: 3_201_120,
            parity: Parity::Progressive,
            aligned: true,
            start_cut: None,
        });
        field.source = source;
        picture.render(&field, crop)
    }

    fn render(
        runs: &[(u16, u64, &[PixelCode])],
        source: SourceId,
        standard: VideoStandard,
        crop: A8Crop,
    ) -> A8PalPicture {
        let mut picture = A8PalPicture::default();
        render_into(&mut picture, runs, source, standard, crop);
        picture
    }

    fn pal(runs: &[(u16, u64, &[PixelCode])]) -> A8PalPicture {
        render(
            runs,
            SourceId::A8Gtia,
            VideoStandard::Pal,
            A8Crop::FullRaster,
        )
    }

    fn pixel(picture: &A8PalPicture, x: usize, y: usize) -> u32 {
        let frame = picture.frame().unwrap();
        let at = y * frame.pitch as usize + x * 4;
        u32::from_ne_bytes(frame.pixels[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn neighbouring_lines_share_chroma_and_keep_their_luminance() {
        // Colour clock 40 is half-clock columns 80 and 81. Rasters 20 to 23
        // hold grey 8, hue 1, hue 1 and grey 8 again.
        let grey = [word(0, 8, 8)];
        let hue = [word(1, 8, 8)];
        let picture = pal(&[
            (20, 40, &grey),
            (21, 40, &hue),
            (22, 40, &hue),
            (23, 40, &grey),
        ]);
        // Expected values are worked out in the palette tests.
        for x in [80, 81] {
            // Nothing above, so grey stays grey.
            assert_eq!(pixel(&picture, x, 20), 0x7f_7f_7f);
            assert_eq!(pixel(&picture, x, 21), 0x7f_89_4b);
            assert_eq!(pixel(&picture, x, 22), 0x7f_93_17);
            assert_eq!(pixel(&picture, x, 23), 0x7f_89_4b);
        }
        assert_eq!(pixel(&picture, 79, 21), 0);
        assert_eq!(pixel(&picture, 82, 21), 0);
    }

    #[test]
    fn two_halves_keep_their_own_luminance() {
        // Above: hue 1. Below: grey with levels 10 and 6, which take half of
        // the chroma, I = 223 and Q = -343.
        let picture = pal(&[(30, 40, &[word(1, 8, 8)]), (31, 40, &[word(0, 10, 6)])]);
        // Y' = 2643: R' = 2643, G' = 2804, B' = 1812.
        assert_eq!(pixel(&picture, 80, 31), 0xa5_af_71);
        // Y' = 1619: R' = 1619, G' = 1780, B' = 788.
        assert_eq!(pixel(&picture, 81, 31), 0x65_6f_31);
    }

    #[test]
    fn the_first_line_and_blank_neighbours_leave_a_colour_unmixed() {
        let hue = [word(1, 8, 8)];
        let picture = pal(&[
            (0, 40, &hue),
            (7, 40, &[BLANK_WORD]),
            (8, 40, &hue),
            // Raster 9 has no line at all above raster 10.
            (10, 40, &hue),
            (11, 40, &[BLANK_WORD]),
        ]);
        for y in [0, 8, 10] {
            assert_eq!(pixel(&picture, 80, y), 0x7f_93_17);
        }
        for y in [7, 9, 11] {
            assert_eq!(pixel(&picture, 80, y), 0);
        }
    }

    #[test]
    fn the_active_crop_uses_the_same_neighbours() {
        // Raster 8 is the first active row and column 68 the first active
        // column, colour clock 34.
        let picture = render(
            &[(8, 34, &[word(1, 8, 8)]), (9, 34, &[word(0, 8, 8)])],
            SourceId::A8Gtia,
            VideoStandard::Pal,
            A8Crop::Active,
        );
        assert_eq!(pixel(&picture, 0, 0), 0x7f_93_17);
        assert_eq!(pixel(&picture, 0, 1), 0x7f_89_4b);
        let frame = picture.frame().unwrap();
        assert_eq!((frame.width, frame.height, frame.pitch), (376, 240, 1504));
        assert_eq!(frame.pixels.len(), 376 * 240 * 4);
        assert_eq!(frame.aspect.numerator, 376 * 13_828_125);
        assert_eq!(frame.aspect.denominator.get(), 240 * 13_300_856);
        assert_eq!(frame.field.unwrap().index, 3);
    }

    #[test]
    fn a_full_raster_has_every_pal_line() {
        let picture = pal(&[(311, 227, &[word(0, 15, 15)])]);
        let frame = picture.frame().unwrap();
        assert_eq!((frame.width, frame.height), (456, 312));
        assert_eq!(pixel(&picture, 455, 311), 0xff_ff_ff);
        assert_eq!(a8_pal_colour(0x0f), 0xff_ff_ff);
    }

    #[test]
    fn a_reused_picture_keeps_nothing_from_the_previous_field() {
        let hue = [word(1, 8, 8)];
        let grey = [word(0, 8, 8)];
        let mut picture = pal(&[(20, 40, &hue), (21, 40, &hue)]);
        assert!(render_into(
            &mut picture,
            &[(22, 40, &grey)],
            SourceId::A8Gtia,
            VideoStandard::Pal,
            A8Crop::Active,
        ));
        let frame = picture.frame().unwrap();
        assert_eq!((frame.width, frame.height), (376, 240));
        // Colour clock 40 and rasters 20 to 22 in the active crop. A stale
        // raster 21 would also tint the grey below it.
        assert_eq!(pixel(&picture, 12, 12), 0);
        assert_eq!(pixel(&picture, 12, 13), 0);
        assert_eq!(pixel(&picture, 12, 14), 0x7f_7f_7f);
    }

    #[test]
    fn an_empty_field_and_runs_outside_the_raster_stay_black() {
        let empty = pal(&[]);
        let frame = empty.frame().unwrap();
        assert_eq!((frame.width, frame.height), (456, 312));
        assert!(frame.pixels.iter().all(|&byte| byte == 0));

        // Raster 312 and colour clocks from 228 do not exist. A run starting
        // on the last clock keeps only its first word.
        let white = word(0, 15, 15);
        let picture = pal(&[
            (312, 40, &[white]),
            (40, 228, &[white]),
            (41, 1_000, &[white]),
            (50, 227, &[white, white, white]),
        ]);
        assert_eq!(pixel(&picture, 454, 50), 0xff_ff_ff);
        assert_eq!(pixel(&picture, 455, 50), 0xff_ff_ff);
        let lit = picture
            .frame()
            .unwrap()
            .pixels
            .chunks_exact(4)
            .filter(|pixel| pixel.iter().any(|&byte| byte != 0))
            .count();
        assert_eq!(lit, 2);
    }

    #[test]
    fn other_fields_leave_no_picture() {
        let grey = [word(0, 8, 8)];
        for (source, standard) in [
            (SourceId::A5200Gtia, VideoStandard::Pal),
            (SourceId::A8Gtia, VideoStandard::Ntsc),
        ] {
            let mut picture = pal(&[(8, 40, &grey)]);
            assert!(picture.frame().is_some());
            assert!(!render_into(
                &mut picture,
                &[(8, 40, &grey)],
                source,
                standard,
                A8Crop::Active,
            ));
            assert!(picture.frame().is_none());
        }
    }
}
