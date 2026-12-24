// SPDX-License-Identifier: MPL-2.0
//! Command layouts against reference 2 of the crate header.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "expected values are written as fixed-width bit patterns"
)]

use top_rdp::command::{
    self, CycleType, MAX_WORDS, combine, depth_coefficients, edge, image, rectangle, scissor,
    shade_coefficients, texture_coefficients, texture_step, triangle_header,
};
use top_rdp::{Attributes, Opcode};

fn word(opcode: u64, fields: u64) -> u64 {
    opcode << 56 | fields
}

#[test]
fn opcode_table() {
    let named = [
        (0x08, 4),
        (0x09, 6),
        (0x0a, 12),
        (0x0b, 14),
        (0x0c, 12),
        (0x0d, 14),
        (0x0e, 20),
        (0x0f, MAX_WORDS),
        (0x24, 2),
        (0x25, 2),
        (0x26, 1),
        (0x36, 1),
        (0x3f, 1),
    ];
    for (code, words) in named {
        let opcode = Opcode::decode(word(code, 0));
        assert_eq!(opcode as u64, code);
        assert_eq!(opcode.words(), words, "{code:x}");
        assert_eq!(opcode.is_triangle(), code < 0x10);
    }
    for code in (0..8).chain(0x10..0x24).chain([0x31]) {
        assert_eq!(Opcode::decode(word(code, 0)), Opcode::NoOp);
    }
    // The top two bits of a command word are not part of the opcode.
    assert_eq!(Opcode::decode(0xf6 << 56), Opcode::FillRectangle);
}

#[test]
fn fixed_waits() {
    let clocks = |code| Opcode::decode(word(code, 0)).stall_clocks();
    assert_eq!(clocks(0), Some(1));
    assert_eq!(clocks(0x26), Some(25));
    assert_eq!(clocks(0x27), Some(50));
    assert_eq!(clocks(0x28), Some(33));
    assert_eq!(clocks(0x29), None);
    assert_eq!(clocks(0x36), None);
}

#[test]
fn rectangles_and_scissor_store_the_corners_differently() {
    let bits = 0x123 << 44 | 0x456 << 32 | 0x789 << 12 | 0xabc;
    let r = rectangle(word(0x36, bits));
    assert_eq!((r.xl, r.yl, r.xh, r.yh), (0x123, 0x456, 0x789, 0xabc));
    let s = scissor(word(0x2d, bits));
    assert_eq!((s.xh, s.yh, s.xl, s.yl), (0x123, 0x456, 0x789, 0xabc));
    let t = texture_step(0xffff_0020_0400_fc00);
    assert_eq!((t.s, t.t, t.dsdx, t.dtdy), (-1, 32, 1024, -1024));
}

#[test]
fn triangle_fields() {
    let header = triangle_header(word(
        0x0f,
        1 << 55 | 5 << 51 | 6 << 48 | 0x3fff << 32 | 0x2000 << 16 | 0x1fff,
    ));
    assert!(header.left_major);
    assert_eq!((header.level, header.tile), (5, 6));
    assert_eq!((header.yl, header.ym, header.yh), (-1, -8192, 8191));
    // Bits above the stored fields do not count.
    let e = edge(0xf800_0001_c000_0002);
    assert_eq!((e.x, e.dxdy), (-0x0800_0000 + 1, 2));
    let e = edge(0x07ff_ffff_2000_0000);
    assert_eq!((e.x, e.dxdy), (0x07ff_ffff, -0x2000_0000));
}

#[test]
fn interpolated_attributes() {
    let words = [
        0x00ff_0100_ffff_01ff,
        0x0001_0002_0003_0004,
        0x8000_0001_0000_ffff,
        0x0005_0006_0007_0008,
        0x0009_000a_000b_000c,
        0x000d_000e_000f_0010,
        0x0011_0012_0013_0014,
        0x0015_0016_0017_0018,
    ];
    let texture = texture_coefficients(&words);
    assert_eq!(
        texture.start,
        [0x00ff_8000, 0x0100_0001, -0x0001_0000, 0x01ff_ffff]
    );
    assert_eq!(
        texture.dx,
        [0x0001_0005, 0x0002_0006, 0x0003_0007, 0x0004_0008]
    );
    assert_eq!(
        texture.de,
        [0x0009_0011, 0x000a_0012, 0x000b_0013, 0x000c_0014]
    );
    assert_eq!(
        texture.dy,
        [0x000d_0015, 0x000e_0016, 0x000f_0017, 0x0010_0018]
    );
    let shade = shade_coefficients(&words);
    assert_eq!(shade.start, [0x00ff_8000, -0x00ff_ffff, -0x0001_0000, -1]);
    assert_eq!(shade.dx, texture.dx);
    let depth = depth_coefficients(&[0x7fff_0000_ffff_ffff, 0x0000_0002_8000_0000]);
    assert_eq!((depth.start, depth.dx), (0x7fff_0000, -1));
    assert_eq!((depth.de, depth.dy), (2, i32::MIN));
}

#[test]
fn image_fields() {
    let i = image(word(0x3f, 3 << 53 | 2 << 51 | 319 << 32 | 0xff12_3456));
    assert_eq!(
        (i.format, i.size, i.width, i.address),
        (3, 2, 320, 0x12_3456)
    );
}

#[test]
fn combiner_selectors_cover_the_word_once() {
    let fields = [
        combine::COLOR_A_0,
        combine::COLOR_C_0,
        combine::ALPHA_A_0,
        combine::ALPHA_C_0,
        combine::COLOR_A_1,
        combine::COLOR_C_1,
        combine::COLOR_B_0,
        combine::COLOR_B_1,
        combine::ALPHA_A_1,
        combine::ALPHA_C_1,
        combine::COLOR_D_0,
        combine::ALPHA_B_0,
        combine::ALPHA_D_0,
        combine::COLOR_D_1,
        combine::ALPHA_B_1,
        combine::ALPHA_D_1,
    ];
    let mut covered = 0u64;
    for (shift, width) in fields {
        let mask = ((1u64 << width) - 1) << shift;
        assert_eq!(covered & mask, 0);
        covered |= mask;
        assert_eq!(combine::field(mask, (shift, width)), (1 << width) - 1);
    }
    assert_eq!(covered, (1 << 56) - 1);
}

#[test]
fn attributes_latch_and_loads_rewrite_the_tile_size() {
    let mut a = Attributes::default();
    let modes = word(0x2f, 2 << 52);
    assert!(a.apply(Opcode::SetOtherModes, modes));
    assert_eq!(a.cycle_type(), CycleType::Copy);
    let tile = word(
        0x35,
        2 << 53 | 1 << 51 | 0x1ff << 41 | 0x100 << 32 | 3 << 24 | 0xa << 20 | 0x2aa << 10 | 0x155,
    );
    assert!(a.apply(Opcode::SetTile, tile));
    let t = a.tiles[3];
    assert_eq!((t.format(), t.texel_size(), t.line()), (2, 1, 0x1ff));
    assert_eq!((t.address(), t.palette()), (0x100, 10));
    assert_eq!((t.t_wrap(), t.s_wrap()), (0x2aa, 0x155));
    let load = word(0x34, 4 << 44 | 8 << 32 | 3 << 24 | 0x7c << 12 | 0x3c);
    assert_eq!(command::tile_index(load), 3);
    assert!(!a.apply(Opcode::LoadTile, load));
    let c = a.tiles[3].corners();
    assert_eq!((c.xh, c.yh, c.xl, c.yl), (4, 8, 0x7c, 0x3c));
    assert!(!a.apply(Opcode::FillRectangle, u64::MAX));
}
