// SPDX-License-Identifier: MPL-2.0
//! Synthetic bus images and expected pixels derived from the single-source
//! Leo contract in docs/specs/m92-board.md. No arcade ROM data.

use super::*;

fn video() -> Video {
    let mut image = vec![0; 0xb8_0000];
    // Tile one, row zero, x=0..4 give pens 1, 2, 4, 8, 15.
    image[0x38_0011] = 0x88;
    image[0x38_0010] = 0x48;
    image[0xa8_0011] = 0x28;
    image[0xa8_0010] = 0x18;
    // A single pen in the bottom right corner of the last tile.
    image[0xb7_fffe] = 1;
    // Object one is solid pen one. Its right half also has plane 1.
    for y in 0..16 {
        let row = 0x18_0040 + 4 * y;
        image[row + 1] = 0xff;
        image[row + 2] = 0xff;
        image[row + 3] = 0xff;
    }
    // Distinct pens identify the other three tiles of a 2×2 object.
    for (tile, base) in [(2, 0x18_0000), (9, 0x88_0001), (10, 0x88_0000)] {
        for x in 0..32 {
            image[base + 64 * tile + 2 * x] = 0xff;
        }
    }
    let mut video = Video::new(&image);
    for pen in 0..64 {
        write(&mut video, 0xf8800 + u32::from(pen) * 2, pen);
    }
    video
}

fn write(video: &mut Video, address: u32, data: u16) {
    let [lo, hi] = data.to_le_bytes();
    video.write(address, lo);
    video.write(address + 1, hi);
}

fn sprite(video: &mut Video, slot: u32, y: u16, attr: u16, x: u16) {
    let base = 0xf8000 + 8 * slot;
    write(video, base, y);
    write(video, base + 2, 1);
    write(video, base + 4, attr);
    write(video, base + 6, x);
}

fn transfer(video: &mut Video, count: u8) {
    video.write(0xf9000, count.wrapping_neg());
    video.write(0xf9004, 8);
    video.write(0xf9008, 1);
    assert!(video.dma_pending());
    assert!(video.take_dma());
    assert!(!video.take_dma());
}

fn frame(video: &mut Video) {
    for y in 0..HEIGHT {
        video.render_line(y);
    }
    video.finish_frame();
}

#[test]
fn map_scroll_plane_order_and_latched_colour() {
    let mut v = video();
    let cell = 0xd0000 + (17 * 64 + 10) * 4;
    write(&mut v, cell, 1);
    assert_eq!(v.read(cell), 1);
    v.output(0x98, 0);
    frame(&mut v);
    assert_eq!(&v.picture()[..8], &[1, 2, 4, 8, 15, 0, 0, 0]);
    v.write(0xf8802, 0xff);
    assert_eq!(v.read(0xf8802), 0xff);
    v.render_line(0);
    v.write(0xf8803, 0xfe);
    v.output(0x84, 1);
    v.output(0x80, 0xff);
    v.output(0x81, 1);
    for y in 1..HEIGHT {
        v.render_line(y);
    }
    v.finish_frame();
    assert_eq!(v.picture()[0], 0x7eff);
    assert_eq!(v.picture()[WIDTH], 2);
    v.output(0x9e, 0xa0);
    assert_eq!(v.raster_line(), 0);
    v.output(0x9f, 0);
    assert_eq!(v.raster_line(), 32);
    v.write(0xf9800, 0x80);
    frame(&mut v);
    assert!(v.picture().iter().all(|&pixel| pixel == 0));
}

#[test]
fn wide_rowscroll_and_flipped_last_tile() {
    let mut v = video();
    v.output(0x98, 0x45); // Top playfield, base page 1, wide, row offsets.
    let cell = 0xd4000 + (17 * 128 + 43) * 4;
    write(&mut v, cell, 0xffff);
    write(&mut v, cell + 2, 0x601);
    write(&mut v, 0xdf400 + 136 * 2, 8);
    frame(&mut v);
    assert_eq!(v.picture()[0], 24);
    assert_eq!(v.picture()[1], 0);
    assert_eq!(v.picture()[WIDTH], 0);
    v.output(0x98, 0x05);
    frame(&mut v);
    assert_eq!(v.picture()[0], 0);
    assert_eq!(v.picture()[8], 24);
    // Bottom layer uses its own row table and is opaque even on pen zero.
    v.output(0x9c, 0x42);
    write(&mut v, 0xdfc00 + 136 * 2, 4);
    write(&mut v, 0xd8000 + (17 * 64 + 10) * 4 + 2, 2);
    frame(&mut v);
    assert_eq!(v.picture()[0], 32);
    assert_eq!(v.picture()[8], 24);
}

#[test]
fn dma_boundary_sprite_size_flip_and_wrap() {
    let mut v = video();
    let tall_wide = 360 - 16 + 0x200 + 0x800;
    sprite(&mut v, 0, tall_wide, 0, 96);
    sprite(&mut v, 1, 360, 3, 136); // Occupied by the adjacent column.
    transfer(&mut v, 2);
    sprite(&mut v, 0, tall_wide, 0x300, 96);
    assert_eq!(v.read(0xf8005), 3);
    frame(&mut v);
    assert_eq!(v.picture()[0], 1);
    assert_eq!(v.picture()[15], 3);
    assert_eq!(v.picture()[16], 4);
    assert_eq!(v.picture()[40], 0);
    assert_eq!(v.picture()[WIDTH * 16], 2);
    assert_eq!(v.picture()[WIDTH * 16 + 16], 8);
    transfer(&mut v, 2);
    frame(&mut v);
    assert_eq!(v.picture()[0], 8);
    assert_eq!(v.picture()[31], 2);
    assert_eq!(v.picture()[WIDTH * 31 + 16], 3);
    assert_eq!(v.picture()[WIDTH * 31 + 31], 1);
    sprite(&mut v, 0, 360, 0, 94);
    transfer(&mut v, 1);
    frame(&mut v);
    assert_eq!(v.picture()[5], 1);
    assert_eq!(v.picture()[6], 3);
    assert_eq!(v.picture()[14], 0);
    transfer(&mut v, 0);
    frame(&mut v);
    assert_eq!(v.picture()[0], 0);
    v.write(0xf9004, 0);
    frame(&mut v);
    assert_eq!(v.picture()[0], 1);
    v.reset();
    assert_eq!(v.read(0xf8000), 0);
    assert_eq!(v.picture()[0], 0);
}

#[test]
fn hidden_first_object_still_owns_its_pixel() {
    let mut v = video();
    // Lower playfield marks pens 8..15. Top playfield paints over it.
    v.output(0x9c, 2);
    v.output(0x94, 4);
    v.output(0x98, 0);
    let cell = 0xd0000 + (17 * 64 + 10) * 4;
    write(&mut v, cell + 0x8000, 1);
    write(&mut v, cell + 0x8002, 0x80);
    write(&mut v, cell, 1);
    write(&mut v, cell + 2, 1);
    // Slot one wins by priority, even where behind the playfields.
    sprite(&mut v, 0, 360 + 0x2000, 0x83, 96);
    sprite(&mut v, 1, 360, 2, 96);
    transfer(&mut v, 2);
    frame(&mut v);
    assert_eq!(&v.picture()[..6], &[33, 33, 33, 24, 31, 33]);
    // Equal priorities select slot zero, whose priority bit bypasses tiles.
    sprite(&mut v, 0, 360, 0x83, 96);
    transfer(&mut v, 2);
    frame(&mut v);
    assert_eq!(&v.picture()[..6], &[49; 6]);
}

#[test]
fn palette_latches_and_unpopulated_pens() {
    let mut v = video();
    // With no enabled layers output comes from colour zero. Only the high
    // byte commits its new BGR555 value, and blanking bypasses the palette.
    write(&mut v, 0xf8800, 0x7fff);
    v.write(0xf8800, 0x12);
    frame(&mut v);
    assert_eq!(v.picture()[0], 0x7fff);
    v.write(0xf8801, 0);
    frame(&mut v);
    assert_eq!(v.picture()[0], 0x12);
    let cell = 0xd0000 + (17 * 64 + 10) * 4;
    write(&mut v, cell, 1);
    write(&mut v, cell + 2, 0x40); // First unavailable palette group.
    v.output(0x98, 0);
    frame(&mut v);
    assert_eq!(&v.picture()[..6], &[0, 0, 0, 0, 0, 0x12]);
    v.write(0xf9800, 0x80);
    frame(&mut v);
    assert_eq!(v.picture()[5], 0);
}
