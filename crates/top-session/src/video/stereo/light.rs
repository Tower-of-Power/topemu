// SPDX-License-Identifier: MPL-2.0
//! Pictures made of light without colour (ADR-0063 §2.4 and §6).
//!
//! A source with [`PixelLayout::Light`] delivers an amount of light in its
//! own unit. The profile says which amount is full brightness. Both eyes of
//! one frame arrive together, so nothing here keeps a history.
use alloc::{boxed::Box, vec::Vec};

use top_core::av::{Field, PixelCode, PixelLayout};

use super::{Anaglyph, Colour, EyeOrder};

/// Versioned presentation policy for light. The relation to linear light is
/// a straight line up to `full` and flat above it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LightProfile {
    pub id: &'static str,
    /// Amount shown at full brightness. Not the largest code of the source.
    pub full: u32,
}

/// Virtual Boy (ADR-0046 §4.1), in units of 5 ns. The limit is documented as
/// approximate and the curve below it is unmeasured (U-4126).
pub(crate) const VB_LIGHT: LightProfile = LightProfile {
    id: "vb-light-v1",
    full: 128,
};

/// First 16-bit linear light of each 8-bit level from 1 to 255, from the
/// inverse of the sRGB transfer function (IEC 61966-2-1) half a level lower.
#[rustfmt::skip]
const DISPLAY_LEVELS: [u16; 255] = [
    10, 30, 50, 70, 90, 110, 130, 150, 170, 189,
    209, 230, 253, 276, 301, 327, 354, 382, 412, 443,
    475, 509, 544, 580, 618, 657, 698, 740, 783, 828,
    875, 923, 972, 1023, 1075, 1129, 1185, 1242, 1300, 1360,
    1422, 1486, 1551, 1617, 1685, 1755, 1827, 1900, 1975, 2052,
    2130, 2210, 2292, 2376, 2461, 2548, 2637, 2727, 2820, 2914,
    3010, 3108, 3208, 3309, 3412, 3518, 3625, 3734, 3844, 3957,
    4072, 4188, 4307, 4427, 4550, 4674, 4800, 4928, 5059, 5191,
    5325, 5461, 5599, 5740, 5882, 6026, 6173, 6321, 6471, 6624,
    6778, 6935, 7094, 7255, 7418, 7583, 7750, 7919, 8091, 8265,
    8440, 8618, 8798, 8981, 9165, 9352, 9541, 9732, 9925, 10_121,
    10_318, 10_518, 10_720, 10_925, 11_132, 11_341, 11_552, 11_765, 11_981, 12_199,
    12_420, 12_643, 12_868, 13_095, 13_325, 13_557, 13_791, 14_028, 14_267, 14_508,
    14_752, 14_998, 15_247, 15_498, 15_751, 16_007, 16_265, 16_525, 16_788, 17_054,
    17_321, 17_592, 17_864, 18_139, 18_417, 18_697, 18_980, 19_264, 19_552, 19_842,
    20_134, 20_429, 20_727, 21_027, 21_329, 21_634, 21_942, 22_252, 22_564, 22_880,
    23_197, 23_518, 23_840, 24_166, 24_494, 24_824, 25_158, 25_493, 25_832, 26_173,
    26_516, 26_862, 27_211, 27_563, 27_917, 28_273, 28_633, 28_995, 29_359, 29_727,
    30_097, 30_469, 30_845, 31_223, 31_603, 31_987, 32_373, 32_762, 33_153, 33_547,
    33_944, 34_344, 34_747, 35_152, 35_560, 35_970, 36_384, 36_800, 37_219, 37_640,
    38_065, 38_492, 38_922, 39_355, 39_790, 40_229, 40_670, 41_114, 41_561, 42_011,
    42_463, 42_918, 43_377, 43_838, 44_301, 44_768, 45_238, 45_710, 46_185, 46_663,
    47_144, 47_628, 48_115, 48_605, 49_097, 49_593, 50_091, 50_592, 51_096, 51_604,
    52_114, 52_627, 53_142, 53_661, 54_183, 54_708, 55_235, 55_766, 56_300, 56_836,
    57_376, 57_918, 58_464, 59_012, 59_564, 60_118, 60_675, 61_236, 61_799, 62_366,
    62_935, 63_508, 64_083, 64_662, 65_244,
];

impl LightProfile {
    /// Linear light of an amount, with 65,535 as full brightness.
    fn linear(self, amount: u32) -> u16 {
        let full = u64::from(self.full.max(1));
        let light = u64::from(amount).min(full) * u64::from(u16::MAX) + full / 2;
        u16::try_from(light / full).unwrap_or(u16::MAX)
    }

    /// Display levels of the amounts from 0 to `full`.
    pub(crate) fn shades(self) -> Shades {
        Shades(
            (0..=self.full)
                .map(|amount| {
                    let light = self.linear(amount);
                    let level = DISPLAY_LEVELS.partition_point(|&first| first <= light);
                    u8::try_from(level).unwrap_or(u8::MAX)
                })
                .collect(),
        )
    }
}

/// A profile resolved to 8-bit display levels. Amounts past the end are full.
pub(crate) struct Shades(Box<[u8]>);

impl Shades {
    /// A blank sample and one from another source are dark.
    fn level(&self, code: PixelCode, field: &Field<'_>) -> u8 {
        self.of(code.light_amount(field.source).unwrap_or(0))
    }

    /// The display level of an amount of light.
    pub(crate) fn of(&self, amount: u32) -> u8 {
        let level = self.0.get(amount as usize).or(self.0.last());
        level.copied().unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LightTint {
    Red,
    White,
}

#[derive(Clone, Copy)]
pub(crate) enum LightView {
    Left,
    Right,
    SideBySide,
    Anaglyph(Anaglyph),
}

impl LightView {
    /// Width of the composed picture for eyes of `width` dots.
    pub(crate) const fn width(self, width: usize) -> usize {
        match self {
            Self::SideBySide => 2 * width,
            Self::Left | Self::Right | Self::Anaglyph(_) => width,
        }
    }
}

/// Compose the two eyes of one frame as XRGB8888 rows, tightly packed.
///
/// `eyes` holds view 0 and view 1. Each row is a snapshot: a span starts at
/// the index of its first dot and its period is one (ADR-0063 §3). Dots that
/// no span covers are dark. An anaglyph takes the light of each eye for its
/// own lens and ignores `tint`: a red picture seen through a cyan lens would
/// be black.
pub(crate) fn compose(
    eyes: [&Field<'_>; 2],
    (width, height): (usize, usize),
    shades: &Shades,
    view: LightView,
    order: EyeOrder,
    tint: LightTint,
    pixels: &mut Vec<u32>,
) {
    let [left, right] = match order {
        EyeOrder::Normal => eyes,
        EyeOrder::Swapped => [eyes[1], eyes[0]],
    };
    let row_width = view.width(width);
    pixels.clear();
    pixels.resize(row_width * height, 0);
    let tinted = |level: u8| match tint {
        LightTint::Red => u32::from(level) << 16,
        LightTint::White => grey(level),
    };
    let mut draw = |field: &Field<'_>, column: usize, paint: &dyn Fn(u32, u8) -> u32| {
        debug_assert_eq!(field.source.layout(), PixelLayout::Light);
        for line in field.lines {
            let row = usize::from(line.raster);
            if row >= height {
                continue;
            }
            let start = row * row_width + column;
            let row = &mut pixels[start..start + width];
            let first = line.first_span as usize;
            for span in &field.spans[first..first + line.span_count as usize] {
                debug_assert_eq!(span.period, 1, "a snapshot row has an index step");
                let at = usize::try_from(span.start).unwrap_or(width).min(width);
                let first = span.first as usize;
                let codes = &field.codes[first..first + usize::from(span.count)];
                for (pixel, &code) in row[at..].iter_mut().zip(codes) {
                    *pixel = paint(*pixel, shades.level(code, field));
                }
            }
        }
    };
    match view {
        LightView::Left => draw(left, 0, &|_, level| tinted(level)),
        LightView::Right => draw(right, 0, &|_, level| tinted(level)),
        LightView::SideBySide => {
            draw(left, 0, &|_, level| tinted(level));
            draw(right, width, &|_, level| tinted(level));
        }
        LightView::Anaglyph(mode) => {
            draw(left, 0, &|_, level| {
                mode.combine(grey(level), 0, Colour::Original)
            });
            draw(right, 0, &|left, level| {
                mode.combine(left, grey(level), Colour::Original)
            });
        }
    }
}

/// Put two coloured eyes of `width` dots a row together as XRGB8888 rows. An
/// anaglyph takes the brightness of the left eye for its lens, because its hue
/// would leave one of the eyes in the dark.
pub(crate) fn join(
    eyes: [&[u32]; 2],
    width: usize,
    view: LightView,
    order: EyeOrder,
    pixels: &mut Vec<u32>,
) {
    let [left, right] = match order {
        EyeOrder::Normal => eyes,
        EyeOrder::Swapped => [eyes[1], eyes[0]],
    };
    pixels.clear();
    match view {
        LightView::Left => pixels.extend_from_slice(left),
        LightView::Right => pixels.extend_from_slice(right),
        LightView::SideBySide => {
            for (left, right) in left.chunks_exact(width).zip(right.chunks_exact(width)) {
                pixels.extend_from_slice(left);
                pixels.extend_from_slice(right);
            }
        }
        LightView::Anaglyph(mode) => {
            let eyes = left.iter().zip(right);
            pixels.extend(eyes.map(|(&left, &right)| mode.combine(left, right, Colour::Half)));
        }
    }
}

fn grey(level: u8) -> u32 {
    u32::from(level) * 0x01_0101
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use top_core::av::{
        Aperture, FieldInfo, FieldWriter, FrameSink, Parity, SourceId, SourceLine, SourceSpan,
        Span, VideoStandard, ViewId, ViewWriter,
    };

    const LEFT: [[u32; 2]; 2] = [[128, 0], [10_240, 64]];
    const RIGHT: [[u32; 2]; 2] = [[0, 128], [64, 0]];

    fn composed(view: LightView, order: EyeOrder, tint: LightTint) -> Vec<u32> {
        let mut lines = [[SourceLine::default(); 2]; 2];
        let mut spans = [[SourceSpan::default(); 2]; 2];
        let mut codes = [[PixelCode(0); 4]; 2];
        let [l0, l1] = &mut lines;
        let [s0, s1] = &mut spans;
        let [c0, c1] = &mut codes;
        let mut writer =
            ViewWriter::new([FieldWriter::new(l0, s0, c0), FieldWriter::new(l1, s1, c1)]);
        for (view, origin, rows) in [(ViewId::LEFT, 500, LEFT), (ViewId::RIGHT, 900, RIGHT)] {
            for (raster, row) in (0..).zip(rows) {
                let span = Span {
                    raster,
                    start: origin,
                    period: 1,
                };
                let row = row.map(|amount| PixelCode::light(SourceId::VbVip, Some(amount)));
                writer.view_span(view, origin, span, &row);
            }
        }
        let info = FieldInfo {
            index: 0,
            complete: true,
            aperture: Aperture::FullRaster,
            standard: VideoStandard::Ntsc,
            start: 0,
            end: 1_000,
            parity: Parity::Progressive,
            aligned: true,
            start_cut: None,
        };
        let [left, right] = writer.finish(info, SourceId::VbVip);
        let mut pixels = vec![0xdead_beef; 3];
        let shades = VB_LIGHT.shades();
        compose(
            [&left, &right],
            (2, 2),
            &shades,
            view,
            order,
            tint,
            &mut pixels,
        );
        pixels
    }

    #[test]
    fn the_virtual_boy_profile_saturates() {
        // Recorded pictures name the profile, so a new curve needs a new id.
        assert_eq!(VB_LIGHT.id, "vb-light-v1");
        let light = |amount| VB_LIGHT.linear(amount);
        assert_eq!(light(0), 0);
        assert_eq!(light(64), 32_768);
        assert_eq!(light(128), u16::MAX);
        assert_eq!(light(10_240), u16::MAX);
        let shades = VB_LIGHT.shades().0;
        assert_eq!(shades.len(), 129);
        assert_eq!([shades[0], shades[64], shades[128]], [0, 188, 255]);
        // Two amounts near full light can share one of the 255 levels.
        assert!(shades.windows(2).all(|pair| pair[0] <= pair[1]));
    }

    #[test]
    fn single_views_use_the_tint_and_the_eye_order() {
        use EyeOrder::{Normal, Swapped};
        use LightTint::{Red, White};
        let left = [0x00ff_0000, 0, 0x00ff_0000, 0x00bc_0000];
        let right = [0, 0x00ff_0000, 0x00bc_0000, 0];
        assert_eq!(composed(LightView::Left, Normal, Red), left);
        assert_eq!(composed(LightView::Right, Normal, Red), right);
        assert_eq!(composed(LightView::Left, Swapped, Red), right);
        assert_eq!(composed(LightView::Right, Swapped, Red), left);
        assert_eq!(
            composed(LightView::Left, Normal, White),
            [0x00ff_ffff, 0, 0x00ff_ffff, 0x00bc_bcbc]
        );
        assert_eq!(
            composed(LightView::SideBySide, Normal, Red),
            [
                left[0], left[1], right[0], right[1], left[2], left[3], right[2], right[3]
            ]
        );
    }

    #[test]
    fn coloured_eyes_are_joined_in_every_view() {
        use EyeOrder::{Normal, Swapped};

        let eyes = [&[0xff_0000, 1][..], &[0x00_ff00, 2][..]];
        let joined = |view, order| {
            let mut pixels = vec![9; 5];
            join(eyes, 1, view, order, &mut pixels);
            pixels
        };
        assert_eq!(joined(LightView::Left, Normal), eyes[0]);
        assert_eq!(joined(LightView::Left, Swapped), eyes[1]);
        assert_eq!(joined(LightView::Right, Normal), eyes[1]);
        assert_eq!(
            joined(LightView::SideBySide, Normal),
            [0xff_0000, 0x00_ff00, 1, 2]
        );
        // 76 is the brightness of full red.
        let glasses = LightView::Anaglyph(Anaglyph::RedCyan);
        assert_eq!(joined(glasses, Normal)[0], 76 << 16 | 0xff00);
    }

    #[test]
    fn an_anaglyph_has_light_for_both_eyes_with_either_tint() {
        for tint in [LightTint::Red, LightTint::White] {
            let picture = |mode| composed(LightView::Anaglyph(mode), EyeOrder::Normal, tint);
            assert_eq!(
                picture(Anaglyph::RedCyan),
                [0x00ff_0000, 0x0000_ffff, 0x00ff_bcbc, 0x00bc_0000]
            );
            assert_eq!(
                picture(Anaglyph::RedBlue),
                [0x00ff_0000, 0x0000_00ff, 0x00ff_00bc, 0x00bc_0000]
            );
            assert_eq!(
                picture(Anaglyph::GreenMagenta),
                [0x0000_ff00, 0x00ff_00ff, 0x00bc_ffbc, 0x0000_bc00]
            );
        }
    }
}
