// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use super::*;
use crate::raster::COVERED;
use crate::state::{F, F_ONE, F_ZERO};

const BOUNDS: Bounds = Bounds { x: 0..16, y: 0..16 };

fn f(x: f32) -> F {
    x.to_bits()
}

fn at(x: i64, y: i64) -> Window {
    Window { x, y, z: F_ZERO }
}

/// The columns and rows of a square: first and last.
fn corners(center: &Window, width: i64) -> [(i32, i32); 2] {
    let mut found = Vec::new();
    square(center, width, &BOUNDS, |x, y| found.push((x, y)));
    let (first, last) = (found[0], *found.last().unwrap());
    let count = (last.0 - first.0 + 1) * (last.1 - first.1 + 1);
    assert_eq!(found.len(), usize::try_from(count).unwrap());
    [first, last]
}

// Figure 3.2: an odd width is centred on the pixel, an even one on the nearest corner.
#[test]
fn whole_widths() {
    for (x, one, two) in [(80, 5, 4), (87, 5, 4), (88, 5, 5), (95, 5, 5)] {
        let center = at(x, 80);
        assert_eq!(corners(&center, 16), [(one, 5), (one, 5)], "{x}");
        assert_eq!(corners(&center, 48), [(one - 1, 4), (one + 1, 6)], "{x}");
        assert_eq!(corners(&center, 32), [(two, 4), (two + 1, 5)], "{x}");
    }
}

#[test]
fn squares_stop_at_the_bounds() {
    assert_eq!(corners(&at(0, 256), 1024 * 16), [(0, 0), (15, 15)]);
}

#[test]
fn sprite_coordinates_cross_the_square() {
    let center = at(80, 80);
    // Four pixels wide: the centres are at 1/8, 3/8, 5/8 and 7/8.
    assert_eq!(corners(&center, 64), [(3, 3), (6, 6)]);
    let eighths = |s, t| [s, t].map(|n: i64| n << (COORD_BITS - 3));
    assert_eq!(sprite_coord(&center, 64, 3, 3), eighths(1, 7));
    assert_eq!(sprite_coord(&center, 64, 6, 6), eighths(7, 1));
    assert_eq!(sprite_coord(&center, 64, 4, 5), eighths(3, 3));
}

#[test]
fn a_disc_covers_its_area() {
    // Eight pixels in diameter: the area is 16 π = 50.265 pixels.
    let mut total = 0;
    let mut whole = 0;
    disc(&at(128, 128), 128, &BOUNDS, |_, _, part| {
        total += part;
        whole += u32::from(part == COVERED);
    });
    assert!(total.abs_diff(12_868) < 60, "{total}");
    // Pixels with all corners within the radius, a quarter of the disc at a time: 3 + 3 + 2.
    assert_eq!(whole, 4 * 8);
    // A disc within one pixel.
    let mut found = Vec::new();
    disc(&at(24, 24), 16, &BOUNDS, |x, y, part| {
        found.push((x, y, part));
    });
    assert_eq!(found.len(), 1);
    assert!(found[0].2.abs_diff(201) < 8, "{found:?}");
}

fn vertex(eye: [f32; 4], size: f32) -> Processed {
    Processed {
        eye: eye.map(f),
        clip: [F_ZERO, F_ZERO, F_ZERO, F_ONE],
        front: [F_ONE; 4],
        back: [F_ONE; 4],
        tex_coord: [[F_ZERO; 4]; 2],
        fog: F_ONE,
        point_size: f(size),
    }
}

#[test]
fn sizes_fall_with_the_distance() {
    let mut context = Context::initial();
    // The eye distance is 5.
    let far = vertex([0.0, 6.0, -8.0, 2.0], 12.0);
    assert_eq!(context.point_width(&far), 12 * 16);
    // √(1 + 0 · 5 + 0.32 · 25) = 3.
    context.raster.point_attenuation = [F_ONE, F_ZERO, f(0.32)];
    assert_eq!(context.point_width(&far), 4 * 16);
    context.raster.point_size_min = f(6.0);
    assert_eq!(context.point_width(&far), 6 * 16);
    context.raster.point_size_max = f(5.0);
    assert_eq!(context.point_width(&far), 5 * 16);
}

#[test]
fn only_smooth_points_and_sprites_have_fractions() {
    let mut context = Context::initial();
    let width = |context: &Context, size| context.point_width(&vertex([0.0, 0.0, 0.0, 1.0], size));
    assert_eq!(width(&context, 2.25), 2 * 16);
    assert_eq!(width(&context, 0.25), 16);
    context.raster.point_smooth = true;
    assert_eq!(width(&context, 2.25), 36);
    assert_eq!(width(&context, 0.25), 16);
    context.raster.point_smooth = false;
    context.raster.point_sprite = true;
    assert_eq!(width(&context, 2.25), 36);
    assert_eq!(width(&context, 1.0e9), 1024 * 16);
    // A size without a value: 0 divided by √0.
    context.raster.point_attenuation = [F_ZERO; 3];
    assert_eq!(width(&context, 0.0), 16);
}
