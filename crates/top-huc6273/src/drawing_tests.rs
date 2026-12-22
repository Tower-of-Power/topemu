// SPDX-License-Identifier: MPL-2.0

use crate::{
    ColorSource, DisplayControl, ImageOp, PixelEngine, SUBPIXEL_BITS, Source, SpriteEngine,
    SpriteFlags, SwapTrigger, TextureMemory, Vertex,
};

const INDEXED: Source = Source {
    color: ColorSource::Indexed,
    mesh: None,
};
const IC: Source = Source {
    color: ColorSource::IntensityColor,
    mesh: None,
};
const TEXTURED: Source = Source {
    color: ColorSource::Texture,
    mesh: None,
};
const DZD: u16 = 0x0040;
const ZCAT: u16 = 0x0200;
const C12M: u16 = 0x0400;
const TABLE: u32 = 0x1_ffc0;

fn write(pixel: &mut PixelEngine, option: u8, value: u16) {
    pixel.control_write(option, &[value]);
}

fn image(pixel: &mut PixelEngine, texture: &mut TextureMemory, op: ImageOp, words: &[u16]) -> u16 {
    let mut readback = 0xdead;
    pixel.image(op, words, texture, &mut readback);
    readback
}

fn read(pixel: &mut PixelEngine, texture: &mut TextureMemory, x: u16, y: u16, z: bool) -> u16 {
    let target = pixel.control_read(1);
    write(pixel, 1, (target & !1) | u16::from(z));
    let value = image(pixel, texture, ImageOp::Read, &[x, y]);
    write(pixel, 1, target);
    value
}

fn put(pixel: &mut PixelEngine, texture: &mut TextureMemory, x: u16, y: u16, color: u16, z: u16) {
    assert_eq!(
        image(pixel, texture, ImageOp::Put, &[z, x, y, x, y, color]),
        0xdead
    );
}

fn vertex(x: i32, y: i32, depth: u16, intensity: u16, color: u16) -> Vertex {
    Vertex {
        x: x << SUBPIXEL_BITS,
        y: y << SUBPIXEL_BITS,
        z: depth,
        i: intensity,
        c: color,
        ..Vertex::default()
    }
}

fn point(pixel: &mut PixelEngine, texture: &mut TextureMemory, v: Vertex, source: Source) {
    pixel.line(&[v; 2], source, texture);
}

fn swap(pixel: &mut PixelEngine, frame: u16, control: u16) {
    write(pixel, 5, frame);
    let edge = if frame & 8 == 0 {
        SwapTrigger::Hblank
    } else {
        SwapTrigger::Vsync
    };
    assert!(pixel.swap(DisplayControl(control), edge));
}

#[test]
fn q05_packed_and_unpacked_share_one_store() {
    let mut texture = TextureMemory::default();
    texture.write(0xffff, 0x1ab);
    texture.write(0x1_0000, 0x1cd);
    assert_eq!(texture.read_packed(0xffff), 0xcdab);
    texture.write_packed(0xffff, 0x3445);
    assert_eq!([texture.read(0xffff), texture.read(0x1_0000)], [0x45, 0x34]);
    texture.write(8 << 16, 0xffff);
    assert_eq!(texture.read(0), 0x01ff);

    let mut texture = TextureMemory::new(32, 12);
    texture.write(31 << 16, 0x4321);
    assert_eq!(texture.read(31 << 16), 0x0321);
    assert_eq!(texture.read_packed(31 << 16), 0x0021);
}

#[test]
fn q08_q14_image_operations_and_wide_alias() {
    let mut pixel = PixelEngine::new();
    let mut texture = TextureMemory::default();
    put(&mut pixel, &mut texture, 256, 1, 0xa123, 0x8765);
    assert_eq!(read(&mut pixel, &mut texture, 64, 200, false), 0xa123);
    assert_eq!(read(&mut pixel, &mut texture, 64, 200, true), 0x8765);

    image(
        &mut pixel,
        &mut texture,
        ImageOp::PutWithDepth,
        &[2, 1, 3, 2, 11, 1, 12, 2, 13, 3, 14, 4],
    );
    assert_eq!(read(&mut pixel, &mut texture, 3, 1, false), 12);
    assert_eq!(read(&mut pixel, &mut texture, 2, 2, true), 3);
    write(&mut pixel, 0, 6);
    write(&mut pixel, 7, 0x0fc7);
    image(
        &mut pixel,
        &mut texture,
        ImageOp::PutTexture,
        &[255, 7, 255, 7, 0xe46],
    );
    // I = 57 and C = 6 pack into the nine-bit 6/3 texel.
    assert_eq!(texture.read(0x6_07ff), 0x1ce);
    assert_eq!(
        image(&mut pixel, &mut texture, ImageOp::ReadTexture, &[255, 7]),
        0x1ce
    );

    write(&mut pixel, 2, 0x0fff);
    image(
        &mut pixel,
        &mut texture,
        ImageOp::Fill,
        &[256, 1, 257, 1, 0x4556, 8],
    );
    assert_eq!(read(&mut pixel, &mut texture, 64, 200, false), 0xa556);
    assert_eq!(read(&mut pixel, &mut texture, 257, 1, true), 8);

    image(&mut pixel, &mut texture, ImageOp::Put, &[0, 2, 1, 3, 1, 0]);
    assert_eq!(read(&mut pixel, &mut texture, 2, 1, false), 11);
    write(&mut pixel, 2, 0);
    assert_eq!(read(&mut pixel, &mut texture, 64, 200, false), 0xa556);

    // The unpacked color mode takes effect at swap and stores the low bits.
    write(&mut pixel, 3, C12M);
    swap(&mut pixel, 1, 0);
    let raw = [255, 7, 255, 7, 0x1ac];
    image(&mut pixel, &mut texture, ImageOp::PutTexture, &raw);
    assert_eq!(texture.read(0x6_07ff), 0x1ac);
}

#[test]
fn q10_pe_write_and_overlay_register_fields() {
    let mut pixel = PixelEngine::new();
    let reset = [
        0, 6, 0xffff, 0x0200, 0, 0x000c, 0, 0xe3f, 0, 0, 0xffff, 0, 0,
    ];
    assert_eq!(
        reset,
        core::array::from_fn(|i| pixel.control_read(u8::try_from(i).unwrap()))
    );
    for (selector, mask) in [
        (0, 31),
        (1, 7),
        (3, 0xff7f),
        (5, 0x000f),
        (7, 0x0fff),
        (9, 0x031f),
        (11, 0xe1ff),
        (12, 0xa0ff),
    ] {
        write(&mut pixel, selector, u16::MAX);
        assert_eq!(pixel.control_read(selector), mask);
    }
    pixel.control_write(0, &[2, 3]);
    assert_eq!(pixel.control_read(0), 31);
    pixel.overlay_write(0, 0xffff);
    pixel.overlay_write(2, 0xe345);
    assert_eq!([pixel.overlay_read(0), pixel.overlay_read(2)], [0, 0x345]);
}

#[test]
fn q07_q15_triangle_centers_flat_chroma_and_depth() {
    let mut pixel = PixelEngine::new();
    let mut texture = TextureMemory::default();
    write(&mut pixel, 3, DZD);
    write(&mut pixel, 7, 0xfff);
    let a = vertex(0, 0, 100, 8, 1);
    let b = vertex(2, 0, 300, 24, 2);
    let c = vertex(0, 2, 500, 48, 3);
    pixel.triangle(&[a, b, c], IC, &mut texture);
    assert_eq!(
        read(&mut pixel, &mut texture, 0, 0, false),
        0xf000 | (22 << 6) | 3
    );
    assert_eq!(read(&mut pixel, &mut texture, 0, 0, true), 250);
    assert_eq!(read(&mut pixel, &mut texture, 1, 0, true), 350);
    assert_eq!(read(&mut pixel, &mut texture, 1, 1, true), 0);

    let on_edge = vertex(0, 0, 249, 0, 0x54);
    point(&mut pixel, &mut texture, on_edge, INDEXED);
    assert_eq!(read(&mut pixel, &mut texture, 0, 0, true), 250);
    point(
        &mut pixel,
        &mut texture,
        Vertex { z: 250, ..on_edge },
        INDEXED,
    );
    assert_eq!(read(&mut pixel, &mut texture, 0, 0, false), 0xf054);
    write(&mut pixel, 3, ZCAT | DZD);
    point(&mut pixel, &mut texture, on_edge, INDEXED);
    assert_eq!(read(&mut pixel, &mut texture, 0, 0, true), 249);

    write(&mut pixel, 3, DZD);
    write(&mut pixel, 1, 2);
    write(&mut pixel, 2, 0x000f);
    point(
        &mut pixel,
        &mut texture,
        Vertex {
            z: 1,
            c: 0x1a,
            ..on_edge
        },
        INDEXED,
    );
    assert_eq!(read(&mut pixel, &mut texture, 0, 0, false), 0xf05a);
    assert_eq!(read(&mut pixel, &mut texture, 0, 0, true), 249);

    write(&mut pixel, 1, 4);
    point(
        &mut pixel,
        &mut texture,
        Vertex { z: 300, ..on_edge },
        INDEXED,
    );
    assert_eq!(read(&mut pixel, &mut texture, 0, 0, false), 0xf05a);
    assert_eq!(read(&mut pixel, &mut texture, 0, 0, true), 300);
}

#[test]
fn q15_lines_and_collapsed_triangle() {
    let mut pixel = PixelEngine::new();
    let mut texture = TextureMemory::default();
    write(&mut pixel, 3, DZD);
    write(&mut pixel, 7, 0xfff);
    let a = vertex(0, 4, 100, 4, 1);
    let b = vertex(2, 5, 300, 20, 2);
    pixel.line(&[a, b], IC, &mut texture);
    assert_eq!(
        read(&mut pixel, &mut texture, 1, 5, false),
        0xf000 | (12 << 6) | 2
    );
    assert_eq!(read(&mut pixel, &mut texture, 2, 5, true), 300);

    let a = vertex(2, 7, 101, 5, 1);
    let b = vertex(4, 7, 200, 30, 2);
    let c = Vertex {
        z: 300,
        i: 55,
        c: 3,
        ..a
    };
    pixel.triangle(&[a, b, c], IC, &mut texture);
    assert_eq!(read(&mut pixel, &mut texture, 4, 7, true), 101);
    assert_eq!(
        read(&mut pixel, &mut texture, 4, 7, false),
        0xf000 | (5 << 6) | 3
    );
}

#[test]
fn q15_uv_texture_zero_and_lighting_modes() {
    let mut pixel = PixelEngine::new();
    let mut texture = TextureMemory::default();
    write(&mut pixel, 0, 2);
    write(&mut pixel, 3, DZD | 0x0020);
    let a = vertex(0, 0, 8, 35, 0);
    let b = Vertex {
        u: 8,
        ..vertex(2, 0, 8, 35, 0)
    };
    let c = Vertex {
        v: 8,
        ..vertex(0, 2, 8, 35, 0)
    };
    texture.write(0x2_0202, 0x01d5);
    // I=56 from 0x1c0. Modulation yields 31, then the active 3/6 mask keeps 24.
    pixel.triangle(&[a, b, c], TEXTURED, &mut texture);
    assert_eq!(
        read(&mut pixel, &mut texture, 0, 0, false),
        0xf000 | (24 << 6) | 0x15
    );
    assert_eq!(read(&mut pixel, &mut texture, 1, 0, true), 0);

    // A lit vertex multiplies the texel by its own factor: 56 * 0.75 = 42,
    // which the mask keeps as 40. The result saturates above one.
    for (light, expected) in [(0x6000, 40), (0x9400, 56)] {
        let lit = [a, b, c].map(|v| Vertex { light, ..v });
        pixel.triangle(&lit, TEXTURED, &mut texture);
        assert_eq!(
            read(&mut pixel, &mut texture, 0, 0, false),
            0xf000 | (expected << 6) | 0x15
        );
    }

    write(&mut pixel, 3, DZD | 0x0030);
    pixel.triangle(&[a, b, c], TEXTURED, &mut texture);
    assert_eq!(
        read(&mut pixel, &mut texture, 0, 0, false),
        0xf000 | (32 << 6) | 0x15
    );
    write(&mut pixel, 3, DZD | C12M);
    swap(&mut pixel, 7, 0);
    pixel.triangle(
        &[a, b, c],
        Source {
            color: ColorSource::IndexedTexture,
            mesh: None,
        },
        &mut texture,
    );
    assert_eq!(read(&mut pixel, &mut texture, 0, 0, false), 0xf1d5);
}

#[test]
fn q16_mesh_shadow_dither_fog_and_flash() {
    let mut pixel = PixelEngine::new();
    let mut texture = TextureMemory::default();
    write(&mut pixel, 7, 0x0fff);
    write(&mut pixel, 3, ZCAT | DZD);
    let a = vertex(0, 0, 51, 32, 5);
    let b = vertex(1, 0, 54, 32, 5);
    pixel.line(
        &[a, b],
        Source {
            mesh: Some(2),
            ..IC
        },
        &mut texture,
    );
    assert_eq!(read(&mut pixel, &mut texture, 0, 0, true), 0);
    assert_eq!(read(&mut pixel, &mut texture, 1, 0, true), 54);

    put(&mut pixel, &mut texture, 0, 0, 0x6000, 0);
    write(&mut pixel, 3, ZCAT | 0x4008);
    point(&mut pixel, &mut texture, a, IC);
    assert_eq!(
        read(&mut pixel, &mut texture, 0, 0, false),
        0xf000 | (35 << 6) | 5
    );
    // Without fog the same destination bits leave the intensity alone.
    write(&mut pixel, 3, ZCAT);
    point(&mut pixel, &mut texture, a, IC);
    assert_eq!(
        read(&mut pixel, &mut texture, 0, 0, false),
        0xf000 | (32 << 6) | 5
    );
    write(&mut pixel, 3, ZCAT | DZD | 0x0008);
    point(&mut pixel, &mut texture, a, IC);
    assert_eq!(
        read(&mut pixel, &mut texture, 0, 0, false),
        0xf000 | (63 << 6) | 5
    );
    write(&mut pixel, 3, ZCAT | DZD | 0x000c);
    point(&mut pixel, &mut texture, a, IC);
    assert_eq!(read(&mut pixel, &mut texture, 0, 0, false), 0xf005);

    write(&mut pixel, 8, (32 << 6) | 0x37);
    write(&mut pixel, 3, ZCAT | DZD | 2);
    point(&mut pixel, &mut texture, Vertex { i: 2, ..a }, IC);
    assert_eq!(
        read(&mut pixel, &mut texture, 0, 0, false),
        0xf000 | (32 << 6) | 5
    );
    write(&mut pixel, 3, ZCAT | DZD | 1);
    point(&mut pixel, &mut texture, Vertex { i: 20, ..a }, IC);
    assert_eq!(
        read(&mut pixel, &mut texture, 0, 0, false),
        0xf000 | (20 << 6) | 0x37
    );
    write(&mut pixel, 3, ZCAT | DZD | 3);
    point(&mut pixel, &mut texture, a, INDEXED);
    assert_eq!(read(&mut pixel, &mut texture, 0, 0, false), 0xf837);

    put(&mut pixel, &mut texture, 0, 0, 0xa000 | (32 << 6) | 5, 90);
    write(&mut pixel, 3, ZCAT | 0x9000);
    point(&mut pixel, &mut texture, a, IC);
    assert_eq!(
        read(&mut pixel, &mut texture, 0, 0, false),
        0xa000 | (8 << 6) | 5
    );
    assert_eq!(read(&mut pixel, &mut texture, 0, 0, true), 90);
    write(&mut pixel, 3, ZCAT | 0x3000);
    point(&mut pixel, &mut texture, a, TEXTURED);
    assert_eq!(
        read(&mut pixel, &mut texture, 0, 0, false),
        0xa000 | (8 << 6) | 5
    );
    texture.write(0, 1);
    point(&mut pixel, &mut texture, a, TEXTURED);
    assert_eq!(
        read(&mut pixel, &mut texture, 0, 0, false),
        0xa000 | (16 << 6) | 5
    );
}

#[test]
fn q17_q18_output_luts_pins_and_active_dimensions() {
    let mut pixel = PixelEngine::new();
    let mut texture = TextureMemory::default();
    put(&mut pixel, &mut texture, 0, 0, 0x887f, 0);
    put(&mut pixel, &mut texture, 1, 0, 0x4123, 0);
    put(&mut pixel, &mut texture, 319, 199, 0x0456, 0);
    assert_eq!(pixel.scan_out(0, 0), 0);
    assert_eq!(pixel.active_size(), (256, 240));
    swap(&mut pixel, 5, 0);
    assert_eq!(pixel.scan_out(0, 0), 0x093f);
    assert_eq!(pixel.scan_out(199, 319), 0);
    write(&mut pixel, 3, C12M | 0x0900);
    pixel.overlay_write(1, 0xeee);
    pixel.overlay_write(2, 0xabc);
    assert_eq!(pixel.active_size(), (256, 240));
    swap(&mut pixel, 7, 0);
    assert_eq!(pixel.active_size(), (320, 200));
    assert_eq!(pixel.scan_out(0, 0), 0x00bc);
    assert_eq!(pixel.scan_out(0, 1), 0x00ee);
    assert_eq!(pixel.scan_out(199, 319), 0x0456);
    assert_eq!(pixel.scan_out(200, 0), 0);
    pixel.overlay_write(1, 0x024);
    assert_eq!(pixel.scan_out(0, 1), 0x0024);

    write(&mut pixel, 3, C12M);
    for (selector, expected) in [
        (0, 0x087f),
        (1, 0x007f),
        (3, 0x007f),
        (5, 0x007f),
        (7, 0x087f),
    ] {
        swap(&mut pixel, 7, selector << 13);
        assert_eq!(pixel.scan_out(0, 0), expected);
    }
    swap(&mut pixel, 7, 0x1000);
    assert_eq!(pixel.scan_out(0, 0), 0);
}

#[test]
fn q19_q20_swaps_clear_new_back_and_sample_registers_late() {
    let mut pixel = PixelEngine::new();
    let mut texture = TextureMemory::default();
    put(&mut pixel, &mut texture, 0, 0, 0xa011, 99);
    write(&mut pixel, 5, 0x000d);
    assert!(!pixel.swap(DisplayControl(0x0200), SwapTrigger::Hblank));
    write(&mut pixel, 6, 0x0abc);
    write(&mut pixel, 4, 42);
    write(&mut pixel, 10, 0x00ff);
    assert!(pixel.swap(DisplayControl(0x0200), SwapTrigger::Vsync));
    assert_ne!(pixel.clear_back(&mut texture).cycles, 0);
    assert_eq!(pixel.scan_out(0, 0), 0x0011);
    assert_eq!(read(&mut pixel, &mut texture, 0, 0, false), 0x00bc);
    assert_eq!(read(&mut pixel, &mut texture, 0, 0, true), 42);

    swap(&mut pixel, 1, 0);
    assert_eq!(pixel.scan_out(0, 0), 0x003c);
    assert_eq!(pixel.clear_back(&mut texture).cycles, 0);
    assert_eq!(read(&mut pixel, &mut texture, 0, 0, false), 0xa011);
    swap(&mut pixel, 3, 0);
    assert_eq!(pixel.scan_out(0, 0), 0x0011);
    assert_eq!(read(&mut pixel, &mut texture, 0, 0, true), 42);
}

#[test]
fn q19_texture_copies_grouped_banks_wrap_and_constant_fallback() {
    let mut pixel = PixelEngine::new();
    let mut texture = TextureMemory::default();
    write(&mut pixel, 3, C12M);
    write(&mut pixel, 9, 1);
    write(&mut pixel, 11, 0x4000 | 256);
    write(&mut pixel, 12, 0x00ff);
    put(&mut pixel, &mut texture, 3, 1, 0xa155, 9);
    swap(&mut pixel, 7, 0x0a00);
    pixel.clear_back(&mut texture);
    assert_eq!(texture.read(0x6_0003), 0x0155);
    assert_eq!(read(&mut pixel, &mut texture, 3, 1, true), 0);
    assert_eq!(read(&mut pixel, &mut texture, 3, 1, false), 0);

    write(&mut pixel, 9, 0x0102);
    write(&mut pixel, 11, 0xa000 | 255);
    write(&mut pixel, 12, 0x2000 | 255);
    write(&mut pixel, 6, 0xc018);
    write(&mut pixel, 4, 12);
    texture.write(0x2_ff00, (6 << 6) | 3);
    swap(&mut pixel, 7, 0x0c00);
    pixel.clear_back(&mut texture);
    assert_eq!(
        read(&mut pixel, &mut texture, 1, 0, false),
        0xc000 | (3 << 6) | 3
    );
    assert_eq!(read(&mut pixel, &mut texture, 1, 1, false), 0xc018);
    assert_eq!(read(&mut pixel, &mut texture, 1, 1, true), 12);
    assert_eq!(texture.read(0x2_ff00), (6 << 6) | 3);
}

#[test]
fn q21_frame_sync_swap_and_scanout_hidden_clear() {
    let mut pixel = PixelEngine::new();
    let mut texture = TextureMemory::default();
    assert_eq!(DisplayControl(0).frame_divisor(), 64);
    assert_eq!(DisplayControl(5).frame_divisor(), 5);
    assert!(!pixel.swap(DisplayControl(0x0180), SwapTrigger::FrameSync));
    put(&mut pixel, &mut texture, 4, 6, 0xf009, 200);
    put(&mut pixel, &mut texture, 5, 6, 0xf009, 200);
    write(&mut pixel, 6, 0x4000);
    write(&mut pixel, 10, 0xf000);
    write(&mut pixel, 3, DZD);
    swap(&mut pixel, 0x000d, 0x0180);
    assert_eq!(pixel.scan_out(6, 4), 9);
    assert!(pixel.swap(DisplayControl(0x0180), SwapTrigger::FrameSync));
    assert_eq!(read(&mut pixel, &mut texture, 4, 6, false), 0x4009);
    assert_eq!(read(&mut pixel, &mut texture, 5, 6, false), 0xf009);
    point(&mut pixel, &mut texture, vertex(4, 6, 5, 0, 9), INDEXED);
    point(&mut pixel, &mut texture, vertex(5, 6, 5, 0, 9), INDEXED);
    assert_eq!(read(&mut pixel, &mut texture, 4, 6, true), 5);
    assert_eq!(read(&mut pixel, &mut texture, 5, 6, true), 200);
}

fn sct(texture: &mut TextureMemory, addr: u32, words: &[u16]) {
    for (i, &word) in words.iter().enumerate() {
        texture.write_packed(addr + 2 * u32::try_from(i).unwrap(), word);
    }
}

fn sprites_done(
    sprite: &mut SpriteEngine,
    pixel: &mut PixelEngine,
    texture: &TextureMemory,
    flags: SpriteFlags,
) {
    for _ in 0..10_000 {
        if !sprite.is_busy() {
            return;
        }
        assert_ne!(sprite.step(pixel, texture, flags).cycles, 0);
    }
    panic!("sprite list did not finish");
}

fn unclip(sprite: &mut SpriteEngine) {
    sprite.clip_write(2, 320);
    sprite.clip_write(3, 240);
    sprite.clip_write(1, 0);
}

#[test]
fn q02_q22_sprite_list_crosses_bank_and_reports_phases() {
    let mut pixel = PixelEngine::new();
    let mut texture = TextureMemory::default();
    let mut sprite = SpriteEngine::new();
    let flags = SpriteFlags::default();
    sct(&mut texture, TABLE, &[0]);
    sct(&mut texture, TABLE + 32, &[0x2000, 0x1000, 6, 7, 0, 19]);
    sct(&mut texture, TABLE + 64, &[0x4000, 0x3000, 6, 7, 0, 20, 7]);
    texture.write(19, 3);
    texture.write(20, 5);

    sprite.start(TABLE, 3);
    sprites_done(&mut sprite, &mut pixel, &texture, flags);
    assert_eq!(read(&mut pixel, &mut texture, 6, 7, false), 0);

    unclip(&mut sprite);
    write(&mut pixel, 4, 8);
    sprite.start(TABLE, 3);
    let expected = [1, 2, 2, 3, 4, 5, 2, 3, 4, 5, 6];
    for phase in expected {
        assert_eq!(sprite.phase(), phase);
        assert_eq!(sprite.active_drawing(), matches!(phase, 4 | 5));
        assert_ne!(sprite.step(&mut pixel, &texture, flags).cycles, 0);
    }
    assert_eq!(sprite.phase(), 0);
    assert_eq!(read(&mut pixel, &mut texture, 6, 7, false), 3);
    assert_eq!(read(&mut pixel, &mut texture, 6, 7, true), 8);

    let mut sprite = SpriteEngine::new();
    sprite.start(0x4_0000, 0);
    let mut steps = 0;
    while sprite.is_busy() && steps < 2051 {
        sprite.step(&mut pixel, &texture, flags);
        steps += 1;
    }
    assert_eq!(steps, 2050);
    assert!(!sprite.is_busy());
}

#[test]
fn q23_zoom_rotate_flips_and_per_line_parameters() {
    let mut pixel = PixelEngine::new();
    let mut texture = TextureMemory::default();
    let mut sprite = SpriteEngine::new();
    unclip(&mut sprite);
    for (at, texel) in [(0x0202, 1), (0x0203, 2), (0x0302, 3), (0x0303, 4)] {
        texture.write(at, texel);
    }
    // Rotate clockwise in source space with a horizontally flipped destination.
    sct(
        &mut texture,
        TABLE,
        &[0x6100, 0, 6, 7, 0x0101, 0x0202, 8, 0x0101, 1, 0, 0, 0x0100],
    );
    // Rows independently select source offsets and horizontal step.
    sct(
        &mut texture,
        TABLE + 32,
        &[
            0x8000, 0, 10, 7, 0x0102, 0x0202, 8, 0x0101, 0, 0, 0, 0, 3, 8,
        ],
    );
    sct(&mut texture, 0x3_0010, &[0, 1, 0x0080, 0, 1, 0, 0xff00, 0]);
    sprite.start(TABLE, 2);
    sprites_done(&mut sprite, &mut pixel, &texture, SpriteFlags::default());
    for (at, expected) in [
        ([6, 7], 4),
        ([7, 7], 2),
        ([6, 8], 3),
        ([7, 8], 1),
        ([10, 7], 3),
        ([11, 7], 4),
        ([12, 7], 4),
        ([10, 8], 2),
        ([11, 8], 1),
        ([12, 8], 0),
    ] {
        assert_eq!(
            read(&mut pixel, &mut texture, at[0], at[1], false),
            expected
        );
    }
}

#[test]
fn q23_sprite_collision_ghosts_and_forced_visibility() {
    let mut pixel = PixelEngine::new();
    let mut texture = TextureMemory::default();
    let mut sprite = SpriteEngine::new();
    unclip(&mut sprite);
    put(&mut pixel, &mut texture, 256, 0, 0x5001, 10);
    texture.write(5, 8);
    sct(&mut texture, TABLE, &[0x4000, 0xe52f, 256, 0, 0, 5, 9]);
    sprite.start(TABLE, 1);
    sprites_done(&mut sprite, &mut pixel, &texture, SpriteFlags::default());
    assert_eq!(sprite.collision_read(1), 0);
    assert_eq!(read(&mut pixel, &mut texture, 0, 200, false), 0x5001);

    sct(&mut texture, TABLE, &[0x4000, 0xe52f, 256, 0, 0, 5, 10]);
    sprite.start(TABLE, 1);
    sprites_done(&mut sprite, &mut pixel, &texture, SpriteFlags::default());
    assert_eq!(sprite.collision_read(1), 0x0050);
    assert_eq!(read(&mut pixel, &mut texture, 0, 200, false), 0x7001);

    sprite.collision_write(1, 0);
    sprite.start(TABLE, 1);
    sprites_done(
        &mut sprite,
        &mut pixel,
        &texture,
        SpriteFlags {
            force_visible: true,
            force_ghost: true,
        },
    );
    assert_eq!(sprite.collision_read(1), 0x0070);
    assert_eq!(read(&mut pixel, &mut texture, 0, 200, false), 0x7008);

    texture.write(5, 9);
    sct(&mut texture, TABLE, &[0x2000, 0x0080, 256, 0, 0, 5]);
    sprite.start(TABLE, 1);
    sprites_done(
        &mut sprite,
        &mut pixel,
        &texture,
        SpriteFlags {
            force_ghost: true,
            ..SpriteFlags::default()
        },
    );
    assert_eq!(read(&mut pixel, &mut texture, 0, 200, false), 0xf008);
}

#[test]
fn q25_work_and_sprite_state_continuation() {
    let mut pixel = PixelEngine::new();
    let mut texture = TextureMemory::default();
    let mut sprite = SpriteEngine::new();
    unclip(&mut sprite);
    assert_eq!(texture.memory().id().key, 1);
    assert_eq!(pixel.memory().map(|block| block.id().key), [2, 3, 4]);
    let line = [vertex(0, 0, 1, 0, 5), vertex(3, 0, 1, 0, 5)];
    let fast = pixel.line(&line, INDEXED, &mut texture).cycles;
    write(&mut pixel, 3, DZD);
    assert!(pixel.line(&line, INDEXED, &mut texture).cycles > fast);

    texture.write(10, 1);
    texture.write(11, 2);
    sct(&mut texture, TABLE, &[0x2000, 0, 6, 7, 1, 10]);
    sprite.start(TABLE, 1);
    for _ in 0..5 {
        sprite.step(&mut pixel, &texture, SpriteFlags::default());
    }
    assert_eq!(read(&mut pixel, &mut texture, 6, 7, false), 1);
    assert_eq!(read(&mut pixel, &mut texture, 7, 7, false), 0);
    let mut resumed = SpriteEngine::new();
    resumed.load_state(*sprite.state()).unwrap();
    texture.write(10, 3);
    sprites_done(&mut resumed, &mut pixel, &texture, SpriteFlags::default());
    assert_eq!(read(&mut pixel, &mut texture, 6, 7, false), 1);
    assert_eq!(read(&mut pixel, &mut texture, 7, 7, false), 2);

    let scalar = *pixel.state();
    write(&mut pixel, 5, 5);
    assert_ne!(pixel.control_read(5), 0x0c);
    pixel.load_state(scalar).unwrap();
    assert_eq!(pixel.control_read(5), 0x0c);
}
