// SPDX-License-Identifier: MPL-2.0
//! Single-source comparison scenes from docs/research/cps2/README.md §§5–6.
//! Every graphics group and object record is synthetic.

use super::*;
use alloc::vec;

fn record(v: &mut Video, slot: usize, words: [u16; 4]) {
    for (i, value) in words.iter().enumerate() {
        assert!(v.banks[0].set16w(slot * 4 + i, *value));
    }
}

fn group(rom: &mut [u8], address: usize, ink: u8) {
    for plane in 0..4 {
        rom[raw_address(address) + plane] = if ink & (1 << plane) != 0 { 0xff } else { 0 };
    }
}

#[test]
fn raw_fetch_selection_plane_weights_and_map_bands() {
    for (index, raw) in [
        (0, 0),
        (1, 2),
        (131_072, 1),
        (131_073, 3),
        (262_144, 262_144),
    ] {
        assert_eq!(raw_address(index * 8 + 4), raw * 8 + 4);
    }
    let pixels = [0x80, 0x40, 0x20, 0x10];
    for x in 0..4 {
        assert_eq!(pen(&pixels, 0, x), Some(1 << x));
    }
    assert_eq!(pen(&[255; 4], 0, 1), None);
    assert_eq!(pen(&[], 0, 1), None);
    for size in [8, 16, 32] {
        let n = 256 / size;
        for band in 0..64 / n {
            assert_eq!(tile(0, band * n, size), band * 64 * n);
            assert_eq!(tile(63, (band + 1) * n - 1, size), (band + 1) * 64 * n - 1);
        }
    }
}

#[test]
fn scroll_column_halves_row_table_wrap_and_flipped_pens() {
    let mut v = Video::new();
    let mut rom = vec![0; 0xa0_0000];
    v.control.b[LAYERS] = 14;
    v.control.a[17] = 13;
    group(&mut rom, 0x80_0000, 3);
    group(&mut rom, 0x80_0004, 5);
    assert_eq!(v.scroll(&rom, 1, 64, 16), Some(515));
    assert_eq!(v.scroll(&rom, 1, 72, 16), Some(517));
    v.control.a[4] = 0x9107;
    v.control.a[16] = 0x3f0;
    v.control.a[9] = 3;
    assert!(v.gfx.set16(0x1_0000, 8));
    // Map row 19, x=72. Both flips address (7,12) of code 1.
    let entry = (4 * 16 + 1) * 4;
    assert!(v.gfx.set16(entry, 1));
    assert!(v.gfx.set16(entry + 2, 0x62));
    rom[raw_address(0x80_0000 + 128 + 12 * 8) + 3] = 1;
    assert_eq!(v.scroll(&rom, 2, 64, 16), Some(1024 + 32 + 8));
    assert_eq!(v.scroll(&rom, 2, 65, 16), Some(1024 + 32));
    assert_eq!(v.scroll(&rom, 1, 64, 16), Some(515));
    assert!(v.gfx.set16(2 * 8 * 4, 0xc000));
    group(&mut rom, 0x80_0100, 6);
    assert_eq!(v.scroll(&rom, 3, 64, 16), Some(1536 + 6));
    v.control.a[17] = 0;
    assert_eq!(v.scroll(&rom, 2, 64, 16), None);
    assert_eq!(v.scroll(&rom, 3, 64, 16), None);
}

#[test]
fn page_holes_brightness_and_mid_line_recolour_only_future_dots() {
    let mut v = Video::new();
    v.control.b[PAGES] = 10;
    assert!(v.gfx.set16(0x400, 0x0f00));
    assert!(v.gfx.set16(0xc00, 0xf123));
    assert!(v.palette.set16(0x800, 0x5555));
    v.write_a(5, 0x9007, 0xffff);
    assert_eq!(word(v.palette.bytes(), 0x400), 0x0f00);
    assert_eq!(word(v.palette.bytes(), 0x800), 0x5555);
    assert_eq!(word(v.palette.bytes(), 0xc00), 0xf123);
    assert_eq!(rgb(0x0f00), [85, 0, 0]);
    assert_eq!(rgb(0xf123), [17, 34, 51]);
    assert!(v.palette.set16(0x17fe, 0xffff));
    let rom = vec![0; 0xa0_0000];
    v.dot(&rom, 64, 16);
    v.control.b[LAYERS] = 0x42;
    v.dot(&rom, 65, 16);
    assert!(v.gfx.set16(0x400, 0xf00f));
    v.dot(&rom, 66, 16);
    v.write_a(5, 0x9004, 0xffff);
    v.dot(&rom, 67, 16);
    assert_eq!(
        &v.frame.bytes()[..12],
        &[0, 0, 0, 85, 0, 0, 85, 0, 0, 0, 0, 255]
    );
    v.write_a(5, 0x9300, 0xffff);
    assert_eq!(word(v.palette.bytes(), 0x400), 0xf00f);
}

#[test]
fn block_flips_nibble_crossing_offsets_and_screen_reflection() {
    let mut v = Video::new();
    let mut rom = vec![0; 0x4000];
    v.control.output[4] = 64;
    v.control.output[5] = 16;
    record(&mut v, 1, [0, 0x8000, 0, 0]);
    for (code, value) in [(0x2f, 1), (0x20, 2), (0x30, 3)] {
        for row in 0..16 {
            for side in [0, 4] {
                group(&mut rom, code * 128 + row * 8 + side, value);
            }
        }
    }
    for (flags, first, second) in [(0, 1, 2), (32, 3, 1), (64, 1, 3), (96, 3, 1)] {
        record(&mut v, 0, [0x2040, 16, 0x2f, 0x100 | flags]);
        v.capture();
        assert_eq!(v.compose(&rom, 64, 16), Some(first));
        assert_eq!(v.compose(&rom, 80, 16), Some(second));
    }
    record(&mut v, 0, [0x2000, 0, 0x2f, 128]);
    v.capture();
    assert_eq!(v.compose(&rom, 64, 16), Some(1));
    v.control.a[17] = FLIP;
    assert_eq!(v.compose(&rom, 432, 224), Some(1));
    assert_eq!(v.compose(&rom, 64, 16), None);
}

#[test]
fn markers_full_list_high_code_and_hidden_later_claim() {
    let mut v = Video::new();
    let mut rom = vec![0; 0x180_0008];
    group(&mut rom, 0x180_0000, 9);
    record(&mut v, 0, [0xe000, 0x6000, 0, 0]);
    record(&mut v, 1023, [0x2000, 0, 0, 1]);
    v.capture();
    assert_eq!(v.compose(&rom, 64, 16), Some(16));
    for stop in [[0, 0x8000, 0, 0], [0, 0, 0, 0xff01]] {
        record(&mut v, 1, stop);
        v.capture();
        assert_eq!(v.compose(&rom, 64, 16), Some(9));
    }
    record(&mut v, 1, [0; 4]);
    record(&mut v, 2, [0, 0x8000, 0, 0]);
    v.capture();
    assert_eq!(v.compose(&rom, 64, 16), None);
    group(&mut rom, 0, 15);
    v.invalidate();
    assert_eq!(v.compose(&rom, 64, 16), Some(9));
}

#[test]
fn all_layer_orders_use_only_the_frontmost_opaque_threshold() {
    let mut rom = vec![0; 0xa0_0000];
    let mut v = Video::new();
    v.control.a[17] = 12;
    v.control.output[2] = 0x8260;
    record(&mut v, 1, [0, 0x8000, 0, 0]);
    let mut permutations = 0;
    for order in 0_u16..=255 {
        let layers = [0, 2, 4, 6].map(|shift| (order >> shift) & 3_u16);
        if !(0..4).all(|n| layers.contains(&n)) {
            continue;
        }
        permutations += 1;
        v.control.b[LAYERS] = (order << 6) | 0x0e;
        let front = usize::from(*layers.iter().rev().find(|&&id| id != 0).unwrap());
        for priority in 0..8 {
            record(&mut v, 0, [priority << 13, 0, 0, 1]);
            v.capture();
            let expected = if priority > [0, 6, 2, 8][front] {
                16
            } else {
                front * 512
            };
            assert_eq!(v.compose(&rom, 64, 16), Some(expected));
        }
    }
    assert_eq!(permutations, 24);
    // Scroll 2 in front of Scroll 1. Its pen becomes transparent.
    v.control.b[LAYERS] = 0x246;
    record(&mut v, 0, [3 << 13, 0, 0, 1]);
    v.capture();
    assert_eq!(v.compose(&rom, 64, 16), Some(16));
    assert!(v.gfx.set16((4 * 16 + 1) * 4, 1));
    group(&mut rom, 0x80_0080, 15);
    assert_eq!(v.compose(&rom, 64, 16), Some(512));
    v.control.b[LAYERS] &= !2;
    assert_eq!(v.compose(&rom, 64, 16), Some(16));
}
