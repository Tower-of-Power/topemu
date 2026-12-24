// SPDX-License-Identifier: MPL-2.0
use alloc::vec;

use super::*;

const RGBA8: (u32, u32) = (format::RGBA, data_type::UNSIGNED_BYTE);
const RGB565: (u32, u32) = (format::RGB, data_type::UNSIGNED_SHORT_5_6_5);

/// Three columns and two rows; the value of a pixel is its place.
fn surface() -> Framebuffer {
    let mut surface = Framebuffer::new(3, 2);
    for (n, (x, y)) in (1..).zip([(0, 0), (1, 0), (2, 0), (0, 1), (1, 1), (2, 1)]) {
        surface.pixel_mut(x, y).unwrap().color = n;
    }
    surface
}

/// Rows with their places, and the error.
fn read(
    context: &mut Context,
    surface: &Framebuffer,
    area: [i32; 4],
    (format, kind): (u32, u32),
) -> (Vec<(usize, Vec<u8>)>, u32) {
    let mut rows = Vec::new();
    context.read_pixels(surface, area, format, kind, |at, row| {
        rows.push((at, row.to_vec()));
    });
    (rows, context.get_error())
}

#[test]
fn rows_follow_the_pack_alignment() {
    let mut context = Context::initial();
    let surface = surface();
    let (rows, code) = read(&mut context, &surface, [0, 0, 3, 2], RGB565);
    assert_eq!(code, error::NO_ERROR);
    let low = vec![1, 0, 2, 0, 3, 0];
    let high = vec![4, 0, 5, 0, 6, 0];
    assert_eq!(rows, [(0, low.clone()), (8, high.clone())]);
    context.misc.pack_alignment = 2;
    let (rows, _) = read(&mut context, &surface, [0, 0, 3, 2], RGB565);
    assert_eq!(rows, [(0, low), (6, high)]);
}

#[test]
fn components_become_octets() {
    let mut context = Context::initial();
    let mut surface = Framebuffer::new(2, 1);
    surface.pixel_mut(0, 0).unwrap().color = 0xFFFF;
    // 16 of 31, 32 of 63 and 1 of 31.
    surface.pixel_mut(1, 0).unwrap().color = 16 << 11 | 32 << 5 | 1;
    let (rows, _) = read(&mut context, &surface, [0, 0, 2, 1], RGBA8);
    assert_eq!(rows, [(0, vec![255, 255, 255, 255, 132, 130, 8, 255])]);
}

#[test]
fn outside_the_surface_is_black() {
    let mut context = Context::initial();
    let (rows, code) = read(&mut context, &surface(), [-1, 1, 5, 2], RGB565);
    assert_eq!(code, error::NO_ERROR);
    assert_eq!(rows[0].1, [0, 0, 4, 0, 5, 0, 6, 0, 0, 0]);
    assert_eq!(rows[1].1, [0; 10]);
    let far = [i32::MAX, i32::MIN, 1, 1];
    let (rows, _) = read(&mut context, &surface(), far, RGBA8);
    assert_eq!(rows, [(0, vec![0, 0, 0, 255])]);
}

#[test]
fn errors() {
    let mut context = Context::initial();
    let area = [0, 0, 1, 1];
    let bytes = data_type::UNSIGNED_BYTE;
    for (area, pair, code) in [
        (area, (0, bytes), error::INVALID_ENUM),
        (area, (format::RGBA, 0), error::INVALID_ENUM),
        // Valid for a texture, but not one of the two that can be read.
        (area, (format::RGB, bytes), error::INVALID_OPERATION),
        (
            area,
            (format::RGBA, data_type::UNSIGNED_SHORT_5_6_5),
            error::INVALID_OPERATION,
        ),
        ([0, 0, -1, 1], RGBA8, error::INVALID_VALUE),
        ([0, 0, 1, -1], RGBA8, error::INVALID_VALUE),
        ([0, 0, i32::MAX, i32::MAX], RGBA8, error::OUT_OF_MEMORY),
        ([0, 0, i32::MAX, 0], RGBA8, error::NO_ERROR),
    ] {
        let (rows, found) = read(&mut context, &surface(), area, pair);
        assert_eq!(found, code, "{area:?} {pair:?}");
        assert!(rows.is_empty());
    }
}
