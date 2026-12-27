// SPDX-License-Identifier: MPL-2.0
//! Authored patterns. Single-source (`video::layers` reference 4) for
//! halfword tile numbers, bitmap offset units and inclusive sprite limit.
//! The transfer order, latch boundaries and blend rounding test the Q6 model.

use super::{CLOCK, Spg290, write};
use crate::video::{BUFCTL, PPU};

const OUT: u32 = 0x10_0000;

fn set(soc: &mut Spg290, offset: u32, data: u32) {
    write(soc, PPU + offset, data);
}

fn plane(soc: &mut Spg290, index: u32, attr: u32, control: u32) {
    set(soc, 0x28 + index * 28, attr);
    set(soc, 0x2c + index * 28, control);
    set(soc, 0x30 + index * 28, 0x8000_0100 + index * 4);
    set(soc, 0xa0 + index * 12, 0xa000_1000 + index * 0x1000);
}

fn start(soc: &mut Spg290) {
    set(soc, 0xc4, OUT);
    set(soc, 0x00, 0x1000);
    assert_eq!(soc.video_clock(), None);
}

#[track_caller]
fn fetch(soc: &mut Spg290, address: u32, data: u32) {
    let request = soc.ppu_request().unwrap();
    assert_eq!((request.address, request.data), (address, None));
    soc.ppu_reply(request, Some(data));
}

#[track_caller]
fn pair(soc: &mut Spg290, index: u32, pixels: u32) {
    let request = soc.ppu_request().unwrap();
    assert_eq!(
        (request.address, request.data),
        (OUT + 4 * index, Some(pixels))
    );
    soc.ppu_reply(request, Some(0));
}

#[test]
fn equal_depth_holes_reveal_each_predecessor_including_sprite_511() {
    for raised in [false, true] {
        let mut soc = Spg290::default();
        for (i, colour) in [0x8000, 0x7fff, 0x03e0, 0x7c00].into_iter().enumerate() {
            set(&mut soc, 0x1000 + u32::try_from(i).unwrap() * 4, colour);
        }
        set(&mut soc, 0x1800, 0x8000);
        set(&mut soc, 0x1810, 0x7fe0);
        set(&mut soc, 0x1814, 0x001f);
        plane(&mut soc, 0, if raised { 0x6001 } else { 1 }, 14);
        plane(&mut soc, 1, 1, 14);
        plane(&mut soc, 2, 1, 14);
        set(&mut soc, 4, 3);
        set(&mut soc, 8, 511);
        set(&mut soc, 0xd0, 0x4000);
        set(&mut soc, 0x4000, 1);
        set(&mut soc, 0x4004, 1);
        set(&mut soc, 0x4ff8, 2);
        set(&mut soc, 0x4ffc, 13); // both flips
        start(&mut soc);
        if !raised {
            fetch(&mut soc, 0x100, 0);
            fetch(&mut soc, 0x1000, 0x1111_1111);
        }
        fetch(&mut soc, 0x104, 0);
        fetch(&mut soc, 0x2000, 0x0000_2222);
        fetch(&mut soc, 0x108, 0);
        fetch(&mut soc, 0x3000, 0x0000_3033);
        fetch(&mut soc, 0x4020, 0x44);
        fetch(&mut soc, 0x405c, 0x0500_0000);
        if raised {
            fetch(&mut soc, 0x100, 0);
            fetch(&mut soc, 0x1000, 0x1111_1111);
            pair(&mut soc, 0, u32::MAX);
        } else {
            pair(&mut soc, 0, 0xffe0_001f);
            pair(&mut soc, 1, 0x07e0_f800);
            pair(&mut soc, 2, u32::MAX);
        }
    }
}

#[test]
fn wrapped_map_halfwords_and_rectangular_flips_select_exact_bytes() {
    for (flip, row, expected) in [
        (0, 15, 0x0001_0008),
        (4, 15, 0x0008_0001),
        (8, 0, 0x0001_0008),
        (12, 0, 0x0008_0001),
    ] {
        let mut soc = Spg290::default();
        plane(&mut soc, 0, 0x41 | flip, 10); // 8 by 16
        set(&mut soc, 0x20, 511);
        set(&mut soc, 0x24, 255);
        for pen in 1..=8 {
            set(&mut soc, 0x1000 + pen * 4, pen);
        }
        start(&mut soc);
        // Last cell of row 15, then column zero of the same row.
        fetch(&mut soc, 0x100 + 2044, 3 << 16);
        fetch(&mut soc, 0x1000 + 3 * 64 + row * 4, 0x7856_3412);
        for i in 0..20 {
            fetch(&mut soc, 0x100 + 1920 + 4 * i, 0x0002_0002);
            if i == 0 {
                fetch(&mut soc, 0x1000 + 2 * 64 + row * 4, 0x7856_3412);
            }
        }
        pair(&mut soc, 0, expected);
    }
}

#[test]
fn indexed_storage_banks_and_split_six_bit_sample_survive_restore() {
    for (mode, bank, stride, word, extra) in [
        (0, 31, 16, 0x3072_31de, None),
        (1, 31, 16, 0x7856_3412, None),
        (2, 7, 64, 0x14c4_2004, Some(0x0000_c861)),
        (3, 1, 256, 0x0403_0201, Some(0x0807_0605)),
    ] {
        let mut soc = Spg290::default();
        plane(&mut soc, 0, (bank << 8) | mode, 14);
        for pen in 0..=8 {
            set(&mut soc, 0x1000 + 4 * (bank * stride + pen), pen);
        }
        start(&mut soc);
        fetch(&mut soc, 0x100, 0);
        fetch(&mut soc, 0x1000, word);
        let mut restored = soc.clone();
        if let Some(tail) = extra {
            for chip in [&mut soc, &mut restored] {
                fetch(chip, 0x1004, tail);
            }
        }
        assert_eq!(restored, soc);
        pair(&mut soc, 0, 0x0002_0001);
        if mode != 0 {
            pair(&mut soc, 1, 0x0004_0003);
            pair(&mut soc, 2, 0x0006_0005);
            pair(&mut soc, 3, 0x0008_0007);
        }
    }
}

#[test]
fn bitmap_offsets_select_buffers_and_transparency_precedes_blend() {
    let mut soc = Spg290::default();
    plane(&mut soc, 0, 12, 0x8b);
    plane(&mut soc, 1, 12, 0x110b);
    set(&mut soc, 0x10, 0x0001_f800);
    set(&mut soc, 0x54, 63);
    set(&mut soc, 0xb4, 0x5000);
    write(&mut soc, BUFCTL + 0x10, 2);
    set(&mut soc, 0x24, 255);
    set(&mut soc, 0x20, 511);
    start(&mut soc);
    fetch(&mut soc, 0x4fc, 2);
    fetch(&mut soc, 0x1400, 0x03e0_0000);
    for i in 0..160 {
        fetch(&mut soc, 0x1004 + i * 4, 0x7c00_8001);
    }
    fetch(&mut soc, 0x104, 6);
    for i in 0..160 {
        fetch(
            &mut soc,
            0x500c + i * 4,
            if i == 1 { 0xffff_001f } else { 0xf800_f800 },
        );
    }
    pair(&mut soc, 0, 0x0000_07e0);
    pair(&mut soc, 1, 0xffff_001f);
    pair(&mut soc, 2, 0x0000_f800);
}

#[test]
fn all_text_and_sprite_levels_use_independent_channels_and_clamp_subtraction() {
    for level in 0..64 {
        for subtract in [0, 1] {
            let mut soc = Spg290::default();
            plane(&mut soc, 0, 1, 14);
            plane(&mut soc, 1, 1, 0x10e);
            set(&mut soc, 0x54, level);
            set(&mut soc, 0x0c, subtract);
            set(&mut soc, 0x1004, 0x7c1f);
            set(&mut soc, 0x1008, 0x03e0);
            set(&mut soc, 0x1000, 0x8000);
            set(&mut soc, 4, 3);
            set(&mut soc, 0xd0, 0x4000);
            set(&mut soc, 0x4000, 1);
            set(&mut soc, 0x4004, (level << 26) | 0x8001);
            set(&mut soc, 0x1800, 0x8000);
            set(&mut soc, 0x1804, 0x03e0);
            start(&mut soc);
            fetch(&mut soc, 0x100, 0);
            fetch(&mut soc, 0x1000, 0x1111_1111);
            fetch(&mut soc, 0x104, 0);
            fetch(&mut soc, 0x2000, 0x20); // only x=0
            fetch(&mut soc, 0x4020, 0x01); // only x=1
            let rb = if subtract == 0 {
                31 * (63 - level) / 63
            } else {
                0
            };
            let pixel = (rb << 11) | (level << 5) | rb;
            pair(&mut soc, 0, pixel | (pixel << 16));
        }
    }
}

#[test]
fn scaled_lines_clip_shift_and_accumulate_the_signed_vertical_step() {
    let mut soc = Spg290::default();
    plane(&mut soc, 0, 1, 0x7e);
    set(&mut soc, 0x74, 64);
    set(&mut soc, 0x78, 1);
    set(&mut soc, 0x7c, 0x80);
    for pen in 1..=8 {
        set(&mut soc, 0x1000 + pen * 4, pen);
    }
    for (line, scale) in [(0, 128), (1, 64), (2, 256), (3, 128), (4, 0)] {
        set(&mut soc, 0x2000 + line * 4, line);
        set(&mut soc, 0x3000 + line * 4, scale);
    }
    start(&mut soc);
    // Offset delays the first fetch by a complete output line.
    for i in 0..160 {
        pair(&mut soc, i, 0);
    }
    for (line, source) in [(1, 0), (2, 2), (3, 3)] {
        fetch(&mut soc, 0x100, 0);
        fetch(&mut soc, 0x1000 + 4 * source, 0x7856_3412);
        for i in 0..160 {
            let expected = match line {
                1 if !(40..120).contains(&i) => 0,
                1 if i % 2 == 0 => 0x0004_0002,
                1 => 0x0008_0006,
                2 => ((i + 2) % 8 + 1) * 0x1_0001,
                _ => ((i * 2 + 3) % 8 + 1) | (((i * 2 + 4) % 8 + 1) << 16),
            };
            pair(&mut soc, line * 160 + i, expected);
        }
    }
    pair(&mut soc, 640, 0);
}

#[test]
fn negative_sprite_origin_clips_and_max_zero_excludes_the_second_record() {
    let mut soc = Spg290::default();
    set(&mut soc, 4, 3);
    set(&mut soc, 0x4000, 0x03ff_0001);
    set(&mut soc, 0x4004, 0x03ff_0001);
    set(&mut soc, 0x4008, 2);
    set(&mut soc, 0x400c, 1);
    set(&mut soc, 0x1800, 1);
    set(&mut soc, 0x1804, 2);
    start(&mut soc);
    fetch(&mut soc, 36, 0x1111_1110);
    pair(&mut soc, 0, 0x0002_0001);
    pair(&mut soc, 1, 0x0002_0002);
    pair(&mut soc, 2, 0x0002_0002);
    pair(&mut soc, 3, 0x0000_0002);
}

#[test]
fn indexed_bitmap_wallpaper_reuses_line_zero_and_ignores_character_flips() {
    let mut soc = Spg290::default();
    plane(&mut soc, 2, 0x10f, 15);
    set(&mut soc, 0x5c, 23);
    set(&mut soc, 0x1400, 1);
    set(&mut soc, 0x17fc, 2);
    start(&mut soc);
    for line in 0..2 {
        fetch(&mut soc, 0x108, 1);
        for i in 0..81 {
            fetch(&mut soc, 0x3000 + 4 * i, 0xff00_ff00);
        }
        for i in 0..160 {
            pair(&mut soc, line * 160 + i, 0x0002_0001);
        }
    }
}

#[test]
fn ram_masks_holes_clocks_and_stale_replies_preserve_transaction_boundaries() {
    let mut soc = Spg290::default();
    for (offset, mask) in [
        (8, 511),
        (0x74, 1023),
        (0x78, 16383),
        (0x4ff8, 0x03ff_ffff),
        (0x4ffc, u32::MAX),
        (0x27fc, 1023),
        (0x37fc, 511),
        (0x17fc, 65535),
        (0x1ffc, 65535),
    ] {
        set(&mut soc, offset, u32::MAX);
        assert_eq!(soc.read(PPU + offset), Some(mask));
    }
    for offset in [0x34, 0x50, 0x6c, 0x2800, 0x3800, 0x5000] {
        assert!(!soc.write(PPU + offset, 1, u32::MAX));
        assert_eq!(soc.read(PPU + offset), None);
    }
    plane(&mut soc, 0, 1, 14);
    start(&mut soc);
    let held = soc.ppu_request().unwrap();
    write(&mut soc, CLOCK + 0x20, 2);
    assert!(soc.ppu_owns(held));
    assert_eq!(soc.ppu_request(), None);
    soc.ppu_reply(held, Some(99));
    write(&mut soc, CLOCK + 0x20, 3);
    assert_eq!(soc.ppu_request(), Some(held));
    set(&mut soc, 0xc4, OUT + 4);
    assert!(!soc.ppu_owns(held));
    set(&mut soc, 0, 0);
    start(&mut soc);
    soc.ppu_reply(held, Some(99));
    fetch(&mut soc, 0x100, 0);
    let next = soc.ppu_request().unwrap();
    soc.ppu_reply(next, None);
    assert_eq!(soc.ppu_request(), None);
    assert_eq!(soc.read(BUFCTL + 0x2c), Some(0));
    write(&mut soc, CLOCK + 0x20, 0);
    assert_eq!(soc.read(PPU + 0x17fc), Some(0));
    assert_eq!(soc.read(PPU + 4), Some(2));
}
