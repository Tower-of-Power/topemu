// SPDX-License-Identifier: MPL-2.0
use top_host_api::Ratio;
/// Physical pixels, origin at the top-left corner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}
/// How far the picture is turned, **counter-clockwise**. These are the
/// values 0 to 3 of libretro's `RETRO_ENVIRONMENT_SET_ROTATION`, so a
/// hosted core's request passes through unchanged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rotation {
    #[default]
    R0,
    R90,
    R180,
    R270,
}
/// How [`viewport`] sizes the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scaling {
    /// The largest rectangle of the display aspect.
    #[default]
    Fit,
    /// As `Fit`, with the height rounded down to a whole multiple of this
    /// many source lines. The width follows from the aspect, so it is not
    /// a whole multiple of the source width. A target too small for one
    /// multiple gets `Fit`.
    IntegerLines(u32),
}
/// The centred rectangle that shows a picture of display aspect `aspect`
/// in a target of `target` pixels.
///
/// `aspect` is the width to height ratio of the picture as displayed and
/// before rotation: `FrameRef::aspect`. It is not a pixel aspect, and the
/// source width plays no part (ADR-0005 §3.2), so an H32 and an H40 field
/// share a rectangle. The session supplies the ratio for each video
/// standard. `Scaling` counts source lines before rotation too.
#[must_use]
pub fn viewport(target: [u32; 2], aspect: Ratio, rotation: Rotation, scaling: Scaling) -> Rect {
    let [mut w, mut h] = target.map(u128::from);
    let sideways = matches!(rotation, Rotation::R90 | Rotation::R270);
    if sideways {
        std::mem::swap(&mut w, &mut h);
    }
    let n = u128::from(aspect.numerator);
    let d = u128::from(aspect.denominator.get());
    if w * h * n == 0 {
        return Rect::default();
    }
    let mut height = h.min(w * d / n);
    let mut width = w.min(h * n / d);
    if let Scaling::IntegerLines(lines) = scaling {
        let lines = u128::from(lines);
        if lines != 0 && height >= lines {
            height -= height % lines;
            width = height * n / d;
        }
    }
    let (mut width, mut height) = (
        u32::try_from(width.max(1)).unwrap_or(u32::MAX),
        u32::try_from(height.max(1)).unwrap_or(u32::MAX),
    );
    if sideways {
        std::mem::swap(&mut width, &mut height);
    }
    Rect {
        x: (target[0] - width) / 2,
        y: (target[1] - height) / 2,
        width,
        height,
    }
}
/// Map a physical mouse position through the presented image to active beam
/// coordinates. Half-open edges keep letterboxes and borders offscreen.
/// `image` is the rectangle in the window, `rotation` how far the picture in
/// it is turned, and `geometry` describes the picture before that turn.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn gun_aim(
    pointer: [f64; 2],
    image: Rect,
    rotation: Rotation,
    geometry: top_host_api::GunGeometry,
) -> top_host_api::GunInput {
    let mut aim = top_host_api::GunInput::default();
    if image.width == 0
        || image.height == 0
        || geometry.source.contains(&0)
        || geometry.beam.contains(&0)
        || geometry.active[2..].contains(&0)
    {
        return aim;
    }
    let Some([sx, sy]) = picture_position(pointer, image, rotation, geometry.source) else {
        return aim;
    };
    let [ax, ay, aw, ah] = geometry.active.map(f64::from);
    if sx < ax || sy < ay || sx >= ax + aw || sy >= ay + ah {
        return aim;
    }
    aim.x =
        ((sx - ax) / aw * f64::from(geometry.beam[0])).min(f64::from(geometry.beam[0] - 1)) as u16;
    aim.y =
        ((sy - ay) / ah * f64::from(geometry.beam[1])).min(f64::from(geometry.beam[1] - 1)) as u16;
    aim.offscreen = false;
    aim
}

/// Sample a presented source pixel using the same physical-pixel transform as guns.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn picture_pixel(
    pointer: [f64; 2],
    image: Rect,
    rotation: Rotation,
    source: [u32; 2],
) -> Option<[u32; 2]> {
    picture_position(pointer, image, rotation, source).map(|p| p.map(|v| v as u32))
}
/// Map a physical pointer or touch position through the presented image to
/// 16-bit fractions of the picture: 0 is the left or top edge. For a device
/// that reads an absolute position on its own surface, such as a pen tablet.
/// The same half-open edges as the guns keep letterboxes off the surface.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn picture_fraction(pointer: [f64; 2], image: Rect, rotation: Rotation) -> Option<[u16; 2]> {
    picture_position(pointer, image, rotation, [0x1_0000; 2]).map(|p| p.map(|v| v as u16))
}
/// The one mapping from the window to the picture (ADR-0065 §4.1, P1): the
/// place in `source` units, before rotation, or `None` outside `image`.
///
/// An axis that runs backwards counts whole physical pixels from the far
/// edge. The first pixel then maps as the last one does on a picture that is
/// not turned, and the half-open edges stay half-open.
fn picture_position(
    pointer: [f64; 2],
    image: Rect,
    rotation: Rotation,
    source: [u32; 2],
) -> Option<[f64; 2]> {
    if image.width == 0 || image.height == 0 || source.contains(&0) {
        return None;
    }
    let [x, y] = [
        pointer[0] - f64::from(image.x),
        pointer[1] - f64::from(image.y),
    ];
    if !x.is_finite()
        || !y.is_finite()
        || x < 0.
        || y < 0.
        || x >= f64::from(image.width)
        || y >= f64::from(image.height)
    {
        return None;
    }
    let [across, down] = [(x, image.width), (y, image.height)];
    let back = |(at, length): (f64, u32)| (f64::from(length - 1) - at.floor(), length);
    let place = match rotation {
        Rotation::R0 => [across, down],
        // Counter-clockwise: the picture's right edge is at the top.
        Rotation::R90 => [back(down), across],
        Rotation::R180 => [back(across), back(down)],
        Rotation::R270 => [down, back(across)],
    };
    let [horizontal, vertical] = place;
    let scaled = |(at, length): (f64, u32), size: u32| at * f64::from(size) / f64::from(length);
    Some([scaled(horizontal, source[0]), scaled(vertical, source[1])])
}

#[cfg(test)]
mod tests {
    use super::*;
    const FOUR_THIRDS: Ratio = Ratio {
        numerator: 4,
        denominator: core::num::NonZeroU64::new(3).unwrap(),
    };
    fn rect(x: u32, y: u32, width: u32, height: u32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }
    #[test]
    fn fits_rotates_and_quantizes() {
        let lines = Scaling::IntegerLines(224);
        assert_eq!(
            viewport([1000, 700], FOUR_THIRDS, Rotation::R0, Scaling::Fit),
            rect(33, 0, 933, 700)
        );
        assert_eq!(
            viewport([1000, 700], FOUR_THIRDS, Rotation::R180, lines),
            rect(52, 14, 896, 672)
        );
        assert_eq!(
            viewport([700, 1000], FOUR_THIRDS, Rotation::R90, lines),
            rect(14, 52, 672, 896)
        );
        // Too small for one multiple: the picture still fits.
        assert_eq!(
            viewport([100, 100], FOUR_THIRDS, Rotation::R270, lines),
            rect(12, 0, 75, 100)
        );
        assert_eq!(
            viewport(
                [100, 100],
                FOUR_THIRDS,
                Rotation::R0,
                Scaling::IntegerLines(0)
            ),
            viewport([100, 100], FOUR_THIRDS, Rotation::R0, Scaling::Fit)
        );
        assert_eq!(
            viewport([0, 2], FOUR_THIRDS, Rotation::R0, lines),
            Rect::default()
        );
    }
    /// Two source line counts on one 1080p target. The source width is not
    /// an input, so an H32 and an H40 field land in the same rectangle.
    #[test]
    fn whole_line_multiples_on_a_1080p_target() {
        assert_eq!(
            viewport(
                [1920, 1080],
                FOUR_THIRDS,
                Rotation::R0,
                Scaling::IntegerLines(224)
            ),
            rect(363, 92, 1194, 896)
        );
        assert_eq!(
            viewport(
                [1920, 1080],
                FOUR_THIRDS,
                Rotation::R0,
                Scaling::IntegerLines(240)
            ),
            rect(320, 60, 1280, 960)
        );
        assert_eq!(
            viewport([1920, 1080], FOUR_THIRDS, Rotation::R0, Scaling::Fit),
            rect(240, 0, 1440, 1080)
        );
    }

    /// The Pocket panel is 160×152 square pixels (aspect 20:19), the same
    /// integer-line contract as the Game Gear's 160×144 window at 10:9.
    /// A whole number of lines is then a whole number of panel pixels. The
    /// LCD grid doubles each cell and keeps that aspect, so its seams scale
    /// the same way.
    #[test]
    fn pocket_integer_scaling_lands_on_whole_panel_pixels() {
        let panel = Ratio {
            numerator: 20,
            denominator: core::num::NonZeroU64::new(19).unwrap(),
        };
        let native = viewport(
            [1920, 1080],
            panel,
            Rotation::R0,
            Scaling::IntegerLines(152),
        );
        assert_eq!(native, rect(400, 8, 1120, 1064));
        assert_eq!(native.width / 160, native.height / 152);
        let grid = viewport(
            [1920, 1080],
            panel,
            Rotation::R0,
            Scaling::IntegerLines(304),
        );
        assert_eq!(grid, rect(480, 84, 960, 912));
        assert_eq!(grid.width / 320, grid.height / 304);
        let gear = Ratio {
            numerator: 10,
            denominator: core::num::NonZeroU64::new(9).unwrap(),
        };
        let gg = viewport([1920, 1080], gear, Rotation::R0, Scaling::IntegerLines(144));
        assert_eq!(gg.width / 160, gg.height / 144);
    }
}

#[cfg(test)]
mod gun_tests {
    use super::*;
    use top_host_api::GunGeometry;
    #[test]
    fn corners_scaling_and_half_open_offscreen_edges() {
        let aspect = Ratio {
            numerator: 4,
            denominator: core::num::NonZeroU64::new(3).unwrap(),
        };
        for beam in [
            [256, 224],
            [320, 224],
            [256, 240],
            [320, 240],
            [320, 448],
            [256, 480],
        ] {
            for scale in [Scaling::Fit, Scaling::IntegerLines(u32::from(beam[1]))] {
                let image = viewport([1200, 1000], aspect, Rotation::R0, scale);
                let g = GunGeometry {
                    source: beam.map(u32::from),
                    active: [0, 0, u32::from(beam[0]), u32::from(beam[1])],
                    beam,
                };
                let left = f64::from(image.x);
                let top = f64::from(image.y);
                let right = left + f64::from(image.width);
                let bottom = top + f64::from(image.height);
                for (p, xy) in [
                    ([left, top], [0, 0]),
                    ([right - 0.001, top], [beam[0] - 1, 0]),
                    ([left, bottom - 0.001], [0, beam[1] - 1]),
                    ([right - 0.001, bottom - 0.001], [beam[0] - 1, beam[1] - 1]),
                ] {
                    let aim = gun_aim(p, image, Rotation::R0, g);
                    assert!(!aim.offscreen);
                    assert_eq!([aim.x, aim.y], xy);
                }
                for p in [
                    [left - 0.001, top],
                    [left, top - 0.001],
                    [right, top],
                    [left, bottom],
                    [f64::NAN, top],
                ] {
                    assert!(gun_aim(p, image, Rotation::R0, g).offscreen);
                }
            }
        }
    }
    #[test]
    fn picture_fractions_span_the_image_and_stop_at_its_edges() {
        let image = Rect {
            x: 10,
            y: 20,
            width: 400,
            height: 200,
        };
        assert_eq!(
            picture_fraction([10., 20.], image, Rotation::R0),
            Some([0, 0])
        );
        assert_eq!(
            picture_fraction([210., 120.], image, Rotation::R0),
            Some([0x8000, 0x8000])
        );
        assert_eq!(
            picture_fraction([110., 70.], image, Rotation::R0),
            Some([0x4000, 0x4000])
        );
        let [x, y] = picture_fraction([409.999, 219.999], image, Rotation::R0).unwrap();
        assert!(x > 0xfff0 && y > 0xfff0);
        for outside in [[9.999, 20.], [10., 19.999], [410., 20.], [10., 220.]] {
            assert_eq!(picture_fraction(outside, image, Rotation::R0), None);
        }
        assert_eq!(picture_fraction([f64::NAN, 20.], image, Rotation::R0), None);
    }
    #[test]
    fn full_aperture_borders_and_active_crop_agree() {
        let image = Rect {
            x: 10,
            y: 20,
            width: 420,
            height: 262,
        };
        let g = GunGeometry {
            source: [420, 262],
            active: [46, 27, 320, 224],
            beam: [320, 224],
        };
        assert_eq!(
            (
                gun_aim([56., 47.], image, Rotation::R0, g).x,
                gun_aim([56., 47.], image, Rotation::R0, g).y
            ),
            (0, 0)
        );
        for p in [[55.999, 47.], [56., 46.999], [376., 47.], [56., 271.]] {
            assert!(gun_aim(p, image, Rotation::R0, g).offscreen);
        }
        assert_eq!(
            gun_aim([375.999, 270.999], image, Rotation::R0, g),
            top_host_api::GunInput {
                x: 319,
                y: 223,
                offscreen: false,
                buttons: 0
            }
        );
    }
}

#[cfg(test)]
mod rotation_tests {
    use super::*;
    use top_host_api::GunGeometry;

    const TURNS: [Rotation; 4] = [Rotation::R0, Rotation::R90, Rotation::R180, Rotation::R270];
    /// A 420x262 field with borders. Its active 320x224 has 4:3 pixels that
    /// are not square, and the beam counts half of the lines.
    const CROPPED: GunGeometry = GunGeometry {
        source: [420, 262],
        active: [46, 27, 320, 224],
        beam: [320, 112],
    };

    /// The reverse of the mapping, written on its own: the middle in the
    /// window of a source pixel.
    fn to_window(image: Rect, rotation: Rotation, source: [u32; 2], pixel: [u32; 2]) -> [f64; 2] {
        let [u, v] = [0, 1].map(|i| (f64::from(pixel[i]) + 0.5) / f64::from(source[i]));
        let [across, down] = match rotation {
            Rotation::R0 => [u, v],
            Rotation::R90 => [v, 1. - u],
            Rotation::R180 => [1. - u, 1. - v],
            Rotation::R270 => [1. - v, u],
        };
        [
            f64::from(image.x) + across * f64::from(image.width),
            f64::from(image.y) + down * f64::from(image.height),
        ]
    }

    fn aim(point: [f64; 2], image: Rect, rotation: Rotation, g: GunGeometry) -> Option<[u16; 2]> {
        let aim = gun_aim(point, image, rotation, g);
        (!aim.offscreen).then_some([aim.x, aim.y])
    }

    #[test]
    fn corners_and_centre_of_the_window_in_the_four_rotations() {
        let g = GunGeometry {
            source: [320, 224],
            active: [0, 0, 320, 224],
            beam: [320, 224],
        };
        // Window corners in the order top left, top right, bottom left,
        // bottom right, then the first pixel past the middle.
        let [tl, tr, bl, br] = [[0, 0], [319, 0], [0, 223], [319, 223]];
        for (rotation, size, expected) in [
            (Rotation::R0, [960, 448], [tl, tr, bl, br, [160, 112]]),
            (Rotation::R90, [448, 960], [tr, br, tl, bl, [159, 112]]),
            (Rotation::R180, [960, 448], [br, bl, tr, tl, [159, 111]]),
            (Rotation::R270, [448, 960], [bl, tl, br, tr, [160, 111]]),
        ] {
            let image = Rect {
                x: 13,
                y: 29,
                width: size[0],
                height: size[1],
            };
            let (left, top) = (13., 29.);
            let (right, bottom) = (left + f64::from(size[0]), top + f64::from(size[1]));
            let middle = [left + f64::from(size[0] / 2), top + f64::from(size[1] / 2)];
            let points = [
                [left, top],
                [right - 1., top],
                [left, bottom - 1.],
                [right - 1., bottom - 1.],
                middle,
            ];
            assert_eq!(
                points.map(|p| aim(p, image, rotation, g)),
                expected.map(Some),
                "{rotation:?}"
            );
            for p in [
                [left - 0.001, top],
                [left, top - 0.001],
                [right, top],
                [left, bottom],
                [f64::NAN, top],
                [left, f64::INFINITY],
            ] {
                let outside = gun_aim(p, image, rotation, g);
                assert_eq!(outside, top_host_api::GunInput::default(), "{rotation:?}");
                assert_eq!(picture_pixel(p, image, rotation, g.source), None);
                assert_eq!(picture_fraction(p, image, rotation), None);
            }
        }
    }

    #[test]
    fn every_entry_point_turns_the_same_way() {
        let image = Rect {
            x: 10,
            y: 20,
            width: 400,
            height: 200,
        };
        for (rotation, pixel, fraction) in [
            (Rotation::R0, [25, 50], [0x4000, 0x8000]),
            (Rotation::R90, [49, 25], [0x7eb8, 0x4000]),
            (Rotation::R180, [74, 49], [0xbf5c, 0x7eb8]),
            (Rotation::R270, [50, 74], [0x8000, 0xbf5c]),
        ] {
            let point = [110., 120.];
            assert_eq!(
                picture_pixel(point, image, rotation, [100, 100]),
                Some(pixel)
            );
            assert_eq!(picture_fraction(point, image, rotation), Some(fraction));
        }
    }

    #[test]
    fn a_cropped_active_area_keeps_its_borders_offscreen_when_turned() {
        for rotation in TURNS {
            let size = if matches!(rotation, Rotation::R90 | Rotation::R270) {
                [524, 1260]
            } else {
                [1260, 524]
            };
            let image = Rect {
                x: 7,
                y: 3,
                width: size[0],
                height: size[1],
            };
            let at = |pixel| {
                aim(
                    to_window(image, rotation, CROPPED.source, pixel),
                    image,
                    rotation,
                    CROPPED,
                )
            };
            for (pixel, beam) in [
                ([46, 27], [0, 0]),
                ([365, 27], [319, 0]),
                ([46, 250], [0, 111]),
                ([365, 250], [319, 111]),
                ([206, 139], [160, 56]),
            ] {
                assert_eq!(at(pixel), Some(beam), "{rotation:?} {pixel:?}");
            }
            for border in [[45, 27], [46, 26], [366, 27], [46, 251], [0, 0], [419, 261]] {
                assert_eq!(at(border), None, "{rotation:?} {border:?}");
            }
        }
    }

    #[test]
    fn guest_to_window_to_guest_returns_every_pixel() {
        let aspect = Ratio {
            numerator: 4,
            denominator: core::num::NonZeroU64::new(3).unwrap(),
        };
        let source = [256, 224];
        for rotation in TURNS {
            for target in [[1920, 1080], [1013, 1500]] {
                let image = viewport(target, aspect, rotation, Scaling::Fit);
                for y in 0..source[1] {
                    for x in 0..source[0] {
                        let point = to_window(image, rotation, source, [x, y]);
                        assert_eq!(
                            picture_pixel(point, image, rotation, source),
                            Some([x, y]),
                            "{rotation:?} {target:?}"
                        );
                    }
                }
            }
        }
    }
}
