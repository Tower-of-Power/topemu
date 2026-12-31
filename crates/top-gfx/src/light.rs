// SPDX-License-Identifier: MPL-2.0
//! The light of a picture at a point, for a device that measures light and has
//! no other link to the screen (ADR-0065 §4.2).
//!
//! The measure is in integers and reads the source picture. The size of the
//! window, its scaling and its bars have no part in it: they end in
//! [`crate::gun_aim`], which gives the point.

use top_host_api::{FrameRef, GunGeometry, GunInput, PixelFormat};

use crate::reference::unpack;

/// The surface that a light probe is aimed at: the whole picture, whatever its
/// size in pixels.
pub const LIGHT_SURFACE: GunGeometry = GunGeometry {
    source: [EDGE as u32; 2],
    active: [0, 0, EDGE as u32, EDGE as u32],
    beam: [EDGE; 2],
};
const EDGE: u16 = u16::MAX;

/// Rows and columns that a probe reaches to each side, as a part of the
/// picture. The square is about 3 percent of the height of a 4:3 picture.
const REACH: [u32; 2] = [80, 60];

/// Weights of red, green and blue out of 256 (Rec. 601).
const WEIGHTS: [u32; 3] = [77, 150, 29];

/// The mean level in a small square around `aim`, a point on
/// [`LIGHT_SURFACE`]: 0 for black, 65535 for full white. Off the picture it is
/// 0. At an edge only the part inside the picture counts.
///
/// The level is that of the stored samples. It is not made linear.
#[must_use]
pub fn light_at(frame: FrameRef<'_>, aim: GunInput) -> u16 {
    if aim.offscreen || frame.width == 0 || frame.height == 0 {
        return 0;
    }
    let span = |place: u16, size: u32, parts: u32| {
        let centre = u64::from(place) * u64::from(size) / u64::from(EDGE);
        let centre = u32::try_from(centre).unwrap_or(u32::MAX).min(size - 1);
        let reach = size / parts;
        centre.saturating_sub(reach)..=centre.saturating_add(reach).min(size - 1)
    };
    let bytes: usize = match frame.format {
        PixelFormat::Xrgb8888 => 4,
        PixelFormat::Rgb1555 | PixelFormat::Rgb565 => 2,
    };
    let pixel = |x: u32, y: u32| {
        let row = usize::try_from(y).ok()? * usize::try_from(frame.pitch).ok()?;
        let start = row + usize::try_from(x).ok()? * bytes;
        frame.pixels.get(start..start + bytes)
    };
    let columns = span(aim.x, frame.width, REACH[0]);
    let (mut sum, mut count) = (0_u64, 0_u64);
    for y in span(aim.y, frame.height, REACH[1]) {
        for x in columns.clone() {
            let Some(sample) = pixel(x, y) else {
                continue;
            };
            let level: u32 = unpack(frame.format, sample)
                .iter()
                .zip(WEIGHTS)
                .map(|(&part, weight)| u32::from(part) * weight)
                .sum();
            sum += u64::from(level);
            count += 1;
        }
    }
    let full = count * 255 * 256;
    (sum * u64::from(u16::MAX))
        .checked_div(full)
        .map_or(0, |level| u16::try_from(level).unwrap_or(u16::MAX))
}

#[cfg(test)]
mod tests {
    use top_host_api::Ratio;

    use super::*;
    use crate::{Rect, Rotation, gun_aim};

    const SIZE: [u32; 2] = [320, 240];

    /// A picture with a value for each place, and spare bytes after each row.
    fn frame(pixels: &[u8]) -> FrameRef<'_> {
        FrameRef {
            pixels,
            width: SIZE[0],
            height: SIZE[1],
            pitch: SIZE[0] * 4 + 8,
            format: PixelFormat::Xrgb8888,
            aspect: Ratio {
                numerator: 4,
                denominator: core::num::NonZeroU64::new(3).unwrap(),
            },
            field: None,
        }
    }

    fn paint(level: impl Fn(u32, u32) -> u8) -> Vec<u8> {
        let row = |y| {
            let word = |x| u32::from(level(x, y)) * 0x01_0101;
            (0..SIZE[0])
                .flat_map(move |x| word(x).to_ne_bytes())
                .chain([0xff; 8])
                .collect::<Vec<_>>()
        };
        (0..SIZE[1]).flat_map(row).collect()
    }

    /// The aim at the middle of a source pixel in a window of any size.
    fn aim(image: Rect, [x, y]: [u32; 2]) -> GunInput {
        let along = |start: u32, length: u32, place: u32, size: u32| {
            f64::from(start) + (f64::from(place) + 0.5) * f64::from(length) / f64::from(size)
        };
        let point = [
            along(image.x, image.width, x, SIZE[0]),
            along(image.y, image.height, y, SIZE[1]),
        ];
        gun_aim(point, image, Rotation::R0, LIGHT_SURFACE)
    }

    #[test]
    fn the_same_point_of_a_field_gives_the_same_level_in_every_window() {
        // A bright spot on a ramp, so that a step of one pixel shows.
        let pixels = paint(|x, y| {
            if (100..112).contains(&x) && (60..72).contains(&y) {
                255
            } else {
                u8::try_from((x + y) % 200).unwrap()
            }
        });
        let windows = [
            [0, 0, 320, 240],
            [160, 0, 1440, 1080],
            [3, 47, 1013, 760],
            [0, 0, 200, 150],
        ]
        .map(|[x, y, width, height]| Rect {
            x,
            y,
            width,
            height,
        });
        for point in [[106, 66], [0, 0], [319, 239], [99, 200], [201, 13]] {
            let levels = windows.map(|window| light_at(frame(&pixels), aim(window, point)));
            assert_eq!(levels, [levels[0]; 4], "at {point:?}");
            assert_ne!(levels[0], 0);
        }
        assert_ne!(
            light_at(frame(&pixels), aim(windows[0], [150, 100])),
            light_at(frame(&pixels), aim(windows[0], [151, 100])),
        );
    }

    #[test]
    fn black_and_white_are_the_ends_and_a_bar_is_dark() {
        let window = Rect {
            x: 10,
            y: 10,
            width: 640,
            height: 480,
        };
        let (black, white) = (paint(|_, _| 0), paint(|_, _| 255));
        for point in [[0, 0], [160, 120], [319, 239]] {
            assert_eq!(light_at(frame(&black), aim(window, point)), 0);
            assert_eq!(light_at(frame(&white), aim(window, point)), u16::MAX);
        }
        let bar = gun_aim([9., 100.], window, Rotation::R0, LIGHT_SURFACE);
        assert!(bar.offscreen);
        assert_eq!(light_at(frame(&white), bar), 0);
        // A damaged frame is dark where it has no samples.
        let point = aim(window, [160, 120]);
        assert_eq!(light_at(frame(&white[..64]), point), 0);
    }

    #[test]
    fn only_the_square_around_the_point_counts() {
        let window = Rect {
            x: 0,
            y: 0,
            width: SIZE[0],
            height: SIZE[1],
        };
        // Four pixels to each side, so 81 of them.
        let pixels = paint(|x, y| if x == 104 && y == 104 { 255 } else { 0 });
        let light = |point| light_at(frame(&pixels), aim(window, point));
        for point in [[104, 104], [100, 100], [108, 108]] {
            assert_eq!(light(point), u16::MAX / 81);
        }
        assert_eq!([light([99, 104]), light([104, 109])], [0, 0]);
    }

    #[test]
    fn every_pixel_format_has_the_same_ends() {
        for format in [PixelFormat::Rgb1555, PixelFormat::Rgb565] {
            let word = if format == PixelFormat::Rgb565 {
                0xffff_u16
            } else {
                0x7fff
            };
            let pixels = word.to_ne_bytes().repeat(16);
            let small = FrameRef {
                width: 4,
                height: 4,
                pitch: 8,
                format,
                ..frame(&pixels)
            };
            let middle = GunInput {
                x: 1 << 15,
                y: 1 << 15,
                offscreen: false,
                buttons: 0,
            };
            assert_eq!(light_at(small, middle), u16::MAX);
        }
    }
}
