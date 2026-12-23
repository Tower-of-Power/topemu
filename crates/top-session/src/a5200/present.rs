// SPDX-License-Identifier: MPL-2.0
//! Downstream presentation of the two GTIA samples per colour clock.

use alloc::{boxed::Box, vec::Vec};
use top_core::av::{Field, PixelCode};
use top_host_api::{FieldInfo, FrameRef, PixelFormat, Ratio};

use super::{palette, ratio};

const WIDTH: usize = 456;
const HEIGHT: usize = 262;
const BLACK: u32 = PixelCode::SOURCE_BLANK;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum A5200Palette {
    /// Measured 800XL luminance ladder and calibrated NTSC colour correction.
    #[default]
    Measured,
    /// The uncorrected reference YIQ-to-RGB signal.
    Reference,
    /// Caller-supplied XRGB8888 entries in hue-major, luma-minor order.
    Custom(Box<[u32; 256]>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum A5200Artifact {
    #[default]
    Off,
    Normal,
    Reversed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum A5200Crop {
    /// Displayable GTIA window, excluding horizontal and vertical blanking.
    #[default]
    Active,
    FullRaster,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum A5200Aspect {
    #[default]
    Television,
    SquarePixels,
}

/// Setting keys the session takes while it runs, as `HostEventKind::Option`.
pub const A5200_PALETTE_KEY: &str = "a5200.palette";
pub const A5200_ARTIFACT_KEY: &str = "a5200.artifact";
pub const A5200_CROP_KEY: &str = "a5200.crop";
pub const A5200_ASPECT_KEY: &str = "a5200.aspect";

impl A5200Presentation {
    /// Change one picture setting. An unknown key returns false; an unknown
    /// value selects the default.
    pub fn set_option(&mut self, key: &str, value: &str) -> bool {
        match key {
            A5200_PALETTE_KEY => {
                self.palette = match value {
                    "reference" => A5200Palette::Reference,
                    _ => A5200Palette::Measured,
                };
            }
            A5200_ARTIFACT_KEY => {
                self.artifact = match value {
                    "normal" => A5200Artifact::Normal,
                    "reversed" => A5200Artifact::Reversed,
                    _ => A5200Artifact::Off,
                };
            }
            A5200_CROP_KEY => {
                self.crop = match value {
                    "full" => A5200Crop::FullRaster,
                    _ => A5200Crop::Active,
                };
            }
            A5200_ASPECT_KEY => {
                self.aspect = match value {
                    "square" => A5200Aspect::SquarePixels,
                    _ => A5200Aspect::Television,
                };
            }
            _ => return false,
        }
        true
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct A5200Presentation {
    pub palette: A5200Palette,
    pub artifact: A5200Artifact,
    pub crop: A5200Crop,
    pub aspect: A5200Aspect,
}

impl A5200Presentation {
    fn bounds(&self) -> (core::ops::Range<usize>, core::ops::Range<usize>) {
        match self.crop {
            A5200Crop::Active => (68..444, 8..248),
            A5200Crop::FullRaster => (0..WIDTH, 0..HEIGHT),
        }
    }

    pub(super) fn geometry(&self) -> (u32, u32, Ratio) {
        let (x, y) = self.bounds();
        let width = u32::try_from(x.len()).unwrap_or_default();
        let height = u32::try_from(y.len()).unwrap_or_default();
        let aspect = match self.aspect {
            A5200Aspect::Television => ratio(4, 3),
            A5200Aspect::SquarePixels => ratio(u64::from(width), u64::from(height)),
        };
        (width, height, aspect)
    }
}

#[derive(Default)]
pub(super) struct Picture {
    pub(super) info: Option<FieldInfo>,
    pixels: Vec<u8>,
}

impl Picture {
    pub(super) fn frame(&self, options: &A5200Presentation) -> Option<FrameRef<'_>> {
        let (width, height, aspect) = options.geometry();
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

    pub(super) fn digest(&self) -> crate::SurfaceDigest {
        use top_state::{Put, Xxh64};
        let mut hash = Xxh64::new(0);
        if self.info.is_some() {
            for word in self.pixels.chunks_exact(4) {
                let pixel = u32::from_ne_bytes([word[0], word[1], word[2], word[3]]);
                hash.put(&pixel.to_be_bytes());
            }
        }
        crate::SurfaceDigest {
            profile: "a5200/1",
            value: hash.finish(),
        }
    }

    pub(super) fn render(&mut self, field: &Field<'_>, options: &A5200Presentation) {
        let (x, y) = options.bounds();
        let row_width = x.len() * 4;
        self.pixels.resize(row_width * y.len(), 0);
        self.pixels.fill(0);
        let colours = core::array::from_fn::<_, 256, _>(|index| colour(&options.palette, index));
        for line in field.lines {
            let raster = usize::from(line.raster);
            if !y.contains(&raster) {
                continue;
            }
            let mut row = [BLACK; WIDTH];
            let spans = line.first_span..line.first_span + line.span_count;
            for span in &field.spans[spans.start as usize..spans.end as usize] {
                let first = span.first as usize;
                let start = usize::try_from(span.start / super::COLOUR_TICKS)
                    .unwrap_or(WIDTH)
                    .saturating_mul(2);
                for (n, code) in field.codes[first..first + usize::from(span.count)]
                    .iter()
                    .enumerate()
                {
                    let half = |shift| ((code.0 >> shift) & 15_u32) | (code.0 & (BLACK | 0xf00));
                    if let Some(pair) = row.get_mut(start + 2 * n..start + 2 * n + 2) {
                        pair.copy_from_slice(&[half(0), half(4)]);
                    }
                }
            }
            let dst = (raster - y.start) * row_width;
            for (column, pixel) in x
                .clone()
                .zip(self.pixels[dst..dst + row_width].chunks_exact_mut(4))
            {
                let sample = row[column];
                let pixel_word = if sample & BLACK != 0 {
                    0
                } else {
                    let base = colours[index(sample)];
                    let artifact = match options.artifact {
                        A5200Artifact::Off => 0,
                        A5200Artifact::Normal => 1,
                        A5200Artifact::Reversed => -1,
                    };
                    if artifact == 0 {
                        base
                    } else {
                        // Demodulate the half-clock luma alternation. Removing the
                        // local DC term keeps uniform fields at the palette colour.
                        let adjacent = |x: usize| row.get(x).copied().unwrap_or(BLACK);
                        let y = 2 * ladder(sample)
                            - ladder(adjacent(column.wrapping_sub(1)))
                            - ladder(adjacent(column + 1));
                        let phase = if column & 1 == 0 { 1 } else { -1 };
                        let chroma = artifact * phase * y / 128;
                        rgb([
                            channel(base, 16) + chroma,
                            channel(base, 8) - chroma / 3,
                            channel(base, 0) - chroma,
                        ])
                    }
                };
                pixel.copy_from_slice(&pixel_word.to_ne_bytes());
            }
        }
        self.info = Some(crate::project_info(field.info));
    }
}

fn index(sample: u32) -> usize {
    (((sample >> 4) & 0xf0) | (sample & 15)) as usize
}

fn ladder(sample: u32) -> i32 {
    if sample & BLACK != 0 {
        return 0;
    }
    [1808, 3941, 7553, 14161]
        .into_iter()
        .enumerate()
        .filter_map(|(bit, weight)| (sample & (1 << bit) != 0).then_some(weight))
        .sum()
}

pub(crate) fn colour(palette: &A5200Palette, index: usize) -> u32 {
    if let A5200Palette::Custom(entries) = palette {
        return entries[index] & 0xff_ffff;
    }
    let (y, chroma) = signal(index);
    let components = matrix(y, chroma);
    if matches!(palette, A5200Palette::Reference) {
        return uncorrected(components);
    }
    let [r, g, b] = components.map(|c| palette::CRT[table_index(c, 384)]);
    let corrected = [
        15_071 * r - 3724 * g - 832 * b,
        -275 * r + 9350 * g + 670 * b,
        -272 * r - 401 * g + 11_679 * b,
    ];
    rgb(corrected.map(|linear| i32::from(palette::SRGB[table_index(linear / 10_000, 256)])))
}

/// Luminance and `[I, Q]` colour difference of a hue-major GTIA colour code
/// below 256, in Q12 (GTIA note 30).
pub(crate) fn signal(index: usize) -> (i32, [i32; 2]) {
    let level = u32::try_from(index & 15).unwrap_or_default();
    let full_scale = 104 * 4096 * i64::from(ladder(level)) / 27_463;
    let y = i32::try_from((full_scale - 4 * 4096) / 100).unwrap_or_default();
    (y, palette::CHROMA[index >> 4])
}

/// The `R'G'B'` components of a luminance and colour difference, in Q12.
pub(crate) fn matrix(y: i32, [in_phase, quadrature]: [i32; 2]) -> [i32; 3] {
    [
        y + (956 * in_phase + 621 * quadrature) / 1000,
        y - (272 * in_phase + 647 * quadrature) / 1000,
        y + (-1107 * in_phase + 1704 * quadrature) / 1000,
    ]
}

/// XRGB8888 of Q12 `R'G'B'` components with no display correction.
pub(crate) fn uncorrected(components: [i32; 3]) -> u32 {
    rgb(components.map(|c| (c * 255 + 2048) / 4096))
}

fn table_index(value: i32, max: i32) -> usize {
    usize::try_from(((value + 8) / 16).clamp(0, max)).unwrap_or_default()
}

fn channel(colour: u32, shift: u32) -> i32 {
    i32::from((colour >> shift).to_le_bytes()[0])
}

fn rgb(components: [i32; 3]) -> u32 {
    let [r, g, b] =
        components.map(|channel| u8::try_from(channel.clamp(0, 255)).unwrap_or_default());
    u32::from_be_bytes([0, r, g, b])
}

#[cfg(test)]
mod option_tests {
    use super::*;

    #[test]
    fn grey_levels_rise_from_black_to_white() {
        for palette in [A5200Palette::Measured, A5200Palette::Reference] {
            let greys: Vec<_> = (0..16).map(|level| colour(&palette, level)).collect();
            assert!(greys.is_sorted(), "{palette:?}: {greys:x?}");
            assert_eq!(greys[0], 0);
            assert!(channel(greys[15], 8) >= 250, "{palette:?}: {greys:x?}");
        }
    }

    #[test]
    fn a_video_setting_changes_only_its_own_field() {
        let mut presentation = A5200Presentation::default();
        assert!(presentation.set_option(A5200_CROP_KEY, "full"));
        assert_eq!(presentation.crop, A5200Crop::FullRaster);
        assert_eq!(presentation.palette, A5200Presentation::default().palette);
        assert!(presentation.set_option(A5200_CROP_KEY, "active"));
        assert_eq!(presentation, A5200Presentation::default());
        assert!(!presentation.set_option("a5200.unknown", "full"));
    }
}
