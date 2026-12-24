// SPDX-License-Identifier: MPL-2.0
//! Expected values are worked out by hand from equations 3.14 and 3.16 to 3.21.

use super::*;
use crate::consts::{data_type, format, tex_param::*};
use crate::fixed;
use crate::interpolate::Interpolator;
use crate::objects::tests::objects;
use crate::raster::weight_steps;
use crate::state::{Context, F, F_ONE, F_ZERO};
use crate::texture::{Pixels, TEXTURE_2D};
use crate::transform::Processed;
use crate::window::Window;

fn f(x: f32) -> F {
    x.to_bits()
}

fn lod(level: f32) -> Lod {
    Lod(Wide::from(f(level))
        .times(Wide::from_int(Lod::ONE))
        .to_int())
}

/// A luminance texture with these levels, clamped, unfiltered.
fn texture(levels: &[(i32, i32, &[u8])]) -> Texture {
    let mut context = Context::initial();
    context.misc.unpack_alignment = 1;
    let mut objects = objects();
    for (level, &(width, height, data)) in (0..).zip(levels) {
        let pixels = Pixels {
            level,
            width,
            height,
            format: format::LUMINANCE,
            kind: data_type::UNSIGNED_BYTE,
            data: Some(data),
        };
        objects
            .edit_textures()
            .image(&mut context, TEXTURE_2D, format::LUMINANCE, 0, &pixels);
    }
    assert_eq!(context.get_error(), 0);
    let mut texture = objects.textures().get(0).unwrap().clone();
    texture.params.min_filter = NEAREST;
    texture.params.mag_filter = NEAREST;
    texture.params.wrap_s = CLAMP_TO_EDGE;
    texture.params.wrap_t = CLAMP_TO_EDGE;
    texture
}

fn coord(s: f32, t: f32) -> [i64; 2] {
    [s, t].map(|x| fixed::coord(Wide::from(f(x))))
}

/// The luminance at (s, t).
fn at(texture: &Texture, s: f32, t: f32, lod: Lod) -> i64 {
    let color = Sampler::new(texture).unwrap().sample(coord(s, t), lod);
    assert_eq!(color[1..], [color[0], color[0], fixed::ONE]);
    color[0]
}

/// `n / 255`, rounded once.
fn part(n: i32) -> i64 {
    fixed::unit(crate::real::ratio(n, 255))
}

const ROW: [u8; 4] = [0, 40, 80, 200];

#[test]
fn nearest_texels() {
    let mut texture = texture(&[(4, 1, &ROW)]);
    for (s, want) in [
        // Centres.
        (0.125, 0),
        (0.375, 40),
        (0.875, 200),
        // An edge belongs to the texel after it, and 1 to the last.
        (0.25, 40),
        (0.5, 80),
        (1.0, 200),
        // Outside.
        (-0.1, 0),
        (-5.0, 0),
        (1.1, 200),
        (1.0e30, 200),
    ] {
        assert_eq!(at(&texture, s, 0.5, Lod::ZERO), part(want), "{s}");
    }
    texture.params.wrap_s = REPEAT;
    for (s, want) in [
        (0.125, 0),
        (1.0, 0),
        (1.375, 40),
        (-0.125, 200),
        (-0.25, 200),
        (-1.0, 0),
        (-7.5, 80),
    ] {
        assert_eq!(at(&texture, s, 0.5, Lod::ZERO), part(want), "{s}");
    }
}

#[test]
fn linear_texels() {
    let mut texture = texture(&[(4, 1, &ROW)]);
    texture.params.mag_filter = LINEAR;
    for (s, want) in [
        // A centre is the texel alone.
        (0.125, 0),
        (0.875, 200),
        // Halfway, and a quarter of the way.
        (0.25, 20),
        (0.75, 140),
        (0.6875, 110),
        // Clamped: nothing but the edge texel.
        (0.0, 0),
        (1.0, 200),
        (9.0, 200),
    ] {
        assert_eq!(at(&texture, s, 0.5, Lod::ZERO), part(want), "{s}");
    }
    texture.params.wrap_s = REPEAT;
    // The last texel and the first are neighbours.
    for (s, want) in [(0.0, 100), (1.0, 100), (-0.0625, 150), (-0.625, 40)] {
        assert_eq!(at(&texture, s, 0.5, Lod::ZERO), part(want), "{s}");
    }
}

#[test]
fn both_axes() {
    let mut texture = texture(&[(2, 2, &[0, 40, 80, 200])]);
    // Rows run upwards.
    assert_eq!(at(&texture, 0.75, 0.25, Lod::ZERO), part(40));
    assert_eq!(at(&texture, 0.25, 0.75, Lod::ZERO), part(80));
    texture.params.mag_filter = LINEAR;
    assert_eq!(at(&texture, 0.5, 0.5, Lod::ZERO), part(80));
    // Three quarters across: 30 in the lower row and 170 in the upper; then a quarter up.
    assert_eq!(at(&texture, 0.625, 0.375, Lod::ZERO), part(65));
    // One axis repeats while the other is clamped.
    texture.params.wrap_t = REPEAT;
    assert_eq!(at(&texture, 0.0, 0.0, Lod::ZERO), part(40));
}

/// A chain of solid levels: 10, 20, 40.
fn chain() -> Texture {
    texture(&[(4, 2, &[10; 8]), (2, 1, &[20; 2]), (1, 1, &[40])])
}

#[test]
fn mipmap_levels() {
    let mut texture = chain();
    for (filter, cases) in [
        // No mipmaps: always level 0.
        (
            LINEAR,
            [(0.1, 10), (0.5, 10), (0.75, 10), (1.5, 10), (9.0, 10)],
        ),
        (
            LINEAR_MIPMAP_NEAREST,
            [(0.5, 10), (0.75, 20), (1.5, 20), (1.75, 40), (9.0, 40)],
        ),
        (
            LINEAR_MIPMAP_LINEAR,
            [(-3.0, 10), (0.5, 15), (1.0, 20), (1.75, 35), (9.0, 40)],
        ),
    ] {
        texture.params.min_filter = filter;
        for (level, want) in cases {
            let got = at(&texture, 0.3, 0.3, lod(level));
            assert_eq!(got, part(want), "{filter:#x} at {level}");
        }
    }
}

#[test]
fn the_switch_between_the_filters() {
    // Between the two texels of level 0, linear gives 50 and nearest 100.
    let mut texture = texture(&[(2, 1, &[0, 100]), (1, 1, &[200])]);
    texture.params.mag_filter = LINEAR;
    let at = |texture: &Texture, level| at(texture, 0.5, 0.5, lod(level));
    texture.params.min_filter = NEAREST;
    assert_eq!(at(&texture, 0.0), part(50));
    assert_eq!(at(&texture, 0.1), part(100));
    // With these the switch is at one half.
    texture.params.min_filter = NEAREST_MIPMAP_LINEAR;
    assert_eq!(at(&texture, 0.5), part(50));
    assert_eq!(at(&texture, 0.75), part(175));
    texture.params.min_filter = NEAREST_MIPMAP_NEAREST;
    assert_eq!(at(&texture, 0.5), part(50));
    assert_eq!(at(&texture, 0.75), part(200));
    // Not when magnification is by the nearest texel too.
    texture.params.mag_filter = NEAREST;
    texture.params.min_filter = NEAREST_MIPMAP_LINEAR;
    assert_eq!(at(&texture, 0.25), part(125));
}

#[test]
fn incomplete_textures_have_no_sampler() {
    let mut texture = texture(&[(4, 1, &ROW)]);
    assert!(Sampler::new(&texture).is_some());
    texture.params.min_filter = LINEAR_MIPMAP_LINEAR;
    assert!(Sampler::new(&texture).is_none());
}

#[test]
fn components_keep_their_resolution() {
    let mut context = Context::initial();
    let mut objects = objects();
    let pixels = Pixels {
        level: 0,
        width: 1,
        height: 1,
        format: format::RGBA,
        kind: data_type::UNSIGNED_SHORT_5_5_5_1,
        // 10001 00010 11111 0.
        data: Some(&[0xBE, 0x88]),
    };
    objects
        .edit_textures()
        .image(&mut context, TEXTURE_2D, format::RGBA, 0, &pixels);
    let mut texture = objects.textures().get(0).unwrap().clone();
    texture.params.min_filter = LINEAR;
    let sampler = Sampler::new(&texture).unwrap();
    assert_eq!(sampler.base_format(), format::RGBA);
    let ratio = crate::real::ratio;
    let want = [ratio(17, 31), ratio(2, 31), F_ONE, F_ZERO].map(fixed::unit);
    assert_eq!(sampler.sample(coord(0.2, 0.9), Lod::ZERO), want);
}

fn corner(w: f32, coord: [f32; 2]) -> Processed {
    let [s, t] = coord.map(f);
    Processed {
        eye: [F_ZERO; 4],
        clip: [F_ZERO, F_ZERO, F_ZERO, f(w)],
        front: [F_ZERO; 4],
        back: [F_ZERO; 4],
        tex_coord: [[s, t, F_ZERO, F_ONE]; 2],
        fog: F_ONE,
        point_size: F_ONE,
    }
}

/// The level at the middle of the bottom edge of a triangle 8 pixels wide and high.
fn level(sampler: &Sampler, corners: [&Processed; 3]) -> Lod {
    /// Half the sum of the weights, which is twice the area in sub-pixel units.
    const HALF: i64 = (8 * 16) * (8 * 16) / 2;
    let at = |x, y| Window { x, y, z: F_ZERO };
    let windows = [at(0, 0), at(8 * 16, 0), at(0, 8 * 16)];
    let lod = |corners, windows, weights| {
        let steps = weight_steps(&windows);
        let interpolator = Interpolator::new(corners, [F_ZERO; 3], true, &steps, [true, false]);
        let coord = interpolator.at(weights).tex_coord[0];
        sampler.lod(&interpolator.slopes(weights, coord, 0).unwrap())
    };
    let level = lod(corners, windows, [HALF, HALF, 0]);
    // The other winding is the same picture.
    let turned = lod(
        [corners[0], corners[2], corners[1]],
        [windows[0], windows[2], windows[1]],
        [HALF, 0, HALF],
    );
    assert_eq!(turned, level);
    level
}

#[test]
fn level_of_detail() {
    let texture = texture(&[(16, 4, &[0; 64])]);
    let sampler = Sampler::new(&texture).unwrap();
    let origin = corner(1.0, [0.0, 0.0]);
    let still = corner(1.0, [0.0, 0.0]);
    // s runs once over 16 texels in 8 pixels: 2 texels a pixel, level 1.
    let right = corner(1.0, [1.0, 0.0]);
    assert_eq!(level(&sampler, [&origin, &right, &still]), Lod(Lod::ONE));
    // t runs 8 times over 4 texels upwards: 4 texels a pixel, and the larger counts.
    let up = corner(1.0, [0.0, 8.0]);
    assert_eq!(level(&sampler, [&origin, &right, &up]), Lod(2 * Lod::ONE));
    // Both along x: the root of 1.5² + 2² = 2.5 texels a pixel.
    let both = corner(1.0, [0.75, 4.0]);
    let got = level(&sampler, [&origin, &both, &still]);
    // log2(2.5) is 1.32193, and 338.41 in 256ths.
    assert_eq!(got, Lod(338));
    assert_eq!(got, Lod::from_square(Wide::from(f(6.25))));
    // A texture that stands still is magnified without end.
    assert_eq!(level(&sampler, [&origin, &still, &still]), Lod::LOWEST);
}

#[test]
fn level_of_detail_in_perspective() {
    let texture = texture(&[(16, 1, &[0; 16])]);
    let sampler = Sampler::new(&texture).unwrap();
    let origin = corner(1.0, [0.0, 0.0]);
    // With w = 2 at the right end, s = b / (2 - b) at the fraction b of the way. In the middle
    // it grows by 2 / 1.5² = 8/9 for the 8 pixels, so 16/9 texels a pixel.
    let right = corner(2.0, [1.0, 0.0]);
    let got = level(&sampler, [&origin, &right, &origin]);
    // log2(16 / 9) is 0.830075, and 212.499 in 256ths.
    assert!([212, 213].contains(&got.0), "{}", got.0);
}

/// The levels along a floor that goes from w = 1 to w = 1000 agree with equation 3.14 in
/// floating point.
#[test]
#[allow(
    clippy::float_arithmetic,
    reason = "a second computation, by other means"
)]
fn level_of_detail_far_away() {
    let texture = texture(&[(16, 16, &[0; 256])]);
    let sampler = Sampler::new(&texture).unwrap();
    // 200 pixels high; t is 0 at the bottom and 60 at the top.
    let (near, far) = (corner(1.0, [0.0, 0.0]), corner(1000.0, [0.0, 60.0]));
    let side = corner(1.0, [0.0, 0.0]);
    let at = |x, y| Window { x, y, z: F_ZERO };
    let steps = weight_steps(&[at(0, 0), at(3200, 0), at(0, 3200)]);
    let corners = [&near, &side, &far];
    let interpolator = Interpolator::new(corners, [F_ZERO; 3], true, &steps, [true, false]);
    for row in 0..200_i64 {
        let up = (row * 16 + 8) * 3200;
        let weights = [3200 * 3200 - up, 0, up];
        let coord = interpolator.at(weights).tex_coord[0];
        let got = sampler.lod(&interpolator.slopes(weights, coord, 0).unwrap());
        // With b of the way up, t = 0.06 b / (1 - 0.999 b), and dt/db = 0.06 / (1 - 0.999 b)².
        let b = (f64::from(i32::try_from(row).unwrap()) + 0.5) / 200.0;
        let rest = 1.0 - 0.999 * b;
        let want = ((0.06 * 16.0 / 200.0) / (rest * rest)).log2() * 256.0;
        let off = f64::from(i32::try_from(got.0).unwrap()) - want;
        assert!(off.abs() < 1.0, "{row}: {} {want}", got.0);
        let want = 0.06 * b / rest;
        let got = f64::from(i32::try_from(coord[1] >> 12).unwrap()) / f64::from(1 << 20);
        assert!((got - want).abs() < 1.0e-4, "{row}: {got} {want}");
    }
}
