// SPDX-License-Identifier: MPL-2.0
//! Random objects against the notes, one dot of the surface at a time.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "random fields and clipped coordinates"
)]

use super::*;
use alloc::{vec, vec::Vec};

const ENTRIES: usize = 24;
const TABLES: usize = 512;

fn noise(seed: &mut u32) -> u32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    *seed
}

/// Value of a source dot, or `None` where the object is clear: an end code
/// and every dot after it, or pen zero (note 3).
fn dot(pass: &Pass, item: [u16; 8], row: usize, x: usize) -> Option<u16> {
    let wide = item[0] & 0x200 != 0;
    let indirect = item[0] & 0x2000 != 0;
    let ends = item[0] & 0x100 == 0;
    let (group, code, pitch) = if wide {
        (4, 255, item[1] & 63)
    } else {
        (8, 15, item[1] >> 1 & 63)
    };
    // The pitch and the address both count groups of 32 bits.
    let first = usize::from(item[6]) + usize::from(item[2] >> 12) * 0x1_0000;
    let first = (first + usize::from(pitch) * row) * 4;
    let pen = |x: usize| {
        let at = first + if wide { x } else { x / 2 };
        let byte = if item[0] & 0x400 != 0 {
            pass.ram[at % 0x2_0000]
        } else {
            pass.rom[at % 0x40_0000]
        };
        u16::from(match (wide, x % 2) {
            (true, _) => byte,
            (false, 0) => byte / 16,
            (false, _) => byte % 16,
        })
    };
    let edge = ends && (x % group == 0 || x % group == group - 1);
    let over = ends && (1..=x / group).any(|n| pen(n * group - 1) == code);
    let value = pen(x);
    if over || edge && value == code {
        None
    } else if indirect {
        (value != 0 || edge)
            .then(|| pass.translate(usize::from(item[7] & 8191) * 16, wide, value))
            .flatten()
    } else {
        let dark = pass.control.mixer[0x4c] & 15 < 4;
        (value != 0).then_some(item[7] & !code | value | if dark { 0 } else { 0x8000 })
    }
}

/// Draw one object dot by dot on a copy of the surface.
fn paint(pass: &Pass, item: [u16; 8], surface: &mut [u8]) {
    let size = [item[2], item[3]].map(|v| i32::from(v & 1023));
    let source = if item[0] & 0x200 != 0 {
        [item[1] >> 8, (item[1] & 63) * 4]
    } else {
        [item[1] >> 8, (item[1] >> 1 & 63) * 8]
    };
    if size.contains(&0) || source.contains(&0) {
        return;
    }
    let flags = i32::from(item[0]);
    let origin: [i32; 2] = core::array::from_fn(|axis| {
        let align = flags >> (2 - 2 * axis) & 3;
        let back = [
            (size[axis] - 1) / 2,
            size[axis] - 1,
            0,
            (size[axis] - 1) / 2,
        ];
        let moved = flags >> (5 - axis) & 1;
        signed(item[4 + axis], 12) - back[align as usize] + moved * pass.displacement[axis]
    });
    let inside = |w: [i32; 4], y: i32, x: i32| y >= w[0] && y <= w[1] && x >= w[2] && x <= w[3];
    let wide = pass.control.width() as i32;
    for y in origin[0].max(0)..(origin[0] + size[0]).min(224) {
        for x in origin[1].max(0)..(origin[1] + size[1]).min(wide) {
            let at = [y - origin[0], x - origin[1]];
            if !inside(pass.include, y, x) || inside(pass.exclude, y, x) {
                continue;
            }
            let [row, column]: [usize; 2] = core::array::from_fn(|axis| {
                let reversed = flags >> (7 - axis) & 1 != 0;
                let index = if reversed {
                    size[axis] - 1 - at[axis]
                } else {
                    at[axis]
                };
                let step = (i64::from(source[axis]) << 16) / i64::from(size[axis]);
                ((i64::from(index) * step) >> 16) as usize
            });
            let Some(value) = dot(pass, item, row, column) else {
                continue;
            };
            let pixel = &mut surface[(y * 416 + x) as usize * 3..][..3];
            if flags & 0x800 != 0 && pass.control.latched[5] & 1 != 0 {
                pixel[1] &= 0x7f;
            } else {
                pixel[..2].copy_from_slice(&value.to_le_bytes());
                pixel[2] = (item[7] >> 8) as u8;
            }
        }
    }
}

#[test]
fn random_objects_match_the_dots_of_the_notes() {
    let mut seed = 0x5279_0032;
    // Runs of equal bytes give end codes and clear pens their share.
    let mut rom = vec![0; 0x40_0000];
    let (low, high) = rom.split_at_mut(0x3f_8000);
    for group in low[..0x8000].chunks_mut(4).chain(high.chunks_mut(4)) {
        let [pick, rest @ ..] = noise(&mut seed).to_le_bytes();
        let [a, b, c] = rest;
        group.copy_from_slice(&[a, b, c, if pick < 24 { 0xff } else { pick & 0xfe }]);
        if pick.trailing_zeros() >= 3 {
            group[usize::from(pick >> 6)] = 0;
        }
    }
    let mut drawn = 0;
    for _ in 0..30 {
        let mut video = Video::new();
        let bits = noise(&mut seed);
        video.control.latched[4] = bits as u8 & 3;
        video.control.latched[5] = (bits >> 2) as u8 & 3;
        video.control.latched[6] = (bits >> 4) as u8 & 1;
        video.control.mixer[0x4c] = (bits >> 8) as u8 & 7;
        assert!(video.list.write(0, &rom[..0x8000]));
        let Video {
            control,
            list,
            buffers: [back, _],
            ..
        } = &mut video;
        assert!(back.fill(0, back.len(), 0xff));
        let mut surface: Vec<u8> = back.bytes().to_vec();
        let mut pass = Pass {
            ram: list.bytes(),
            rom: &rom,
            back,
            control,
            displacement: [3, -5],
            include: [0, 223, 0, 415],
            exclude: [0, -1, 0, -1],
        };
        for entry in 0..ENTRIES {
            let mut item: [u16; 8] = core::array::from_fn(|_| noise(&mut seed) as u16);
            // Tables and sources in the filled part, and mostly small sizes.
            item[0] &= 0x2fff;
            item[2] &= if entry % 8 == 0 { 1023 } else { 63 };
            item[3] &= if entry % 8 == 1 { 1023 } else { 127 };
            item[1] &= 0x3f7f;
            item[4] = item[4] % 300 + 0xfe0;
            item[5] = item[5] % 480 + 0xfe0;
            item[6] &= 0x0fff;
            if entry % 8 == 2 {
                // Rows that run over the end of the bank.
                item[6] |= 0xf000;
                item[2] |= 0xf000;
            }
            if item[0] & 0x2000 != 0 {
                item[7] %= TABLES as u16;
            }
            if entry % 6 == 5 {
                let [y, x, ..] = item.map(|v| i32::from(v & 127));
                pass.include = [y / 4, 223 - y / 4, x, 400 - x];
                pass.exclude = [y, y + 40, x + 60, x + 100];
            }
            pass.draw(item, usize::from(item[7] & 8191) * 16);
            let before = surface.clone();
            paint(&pass, item, &mut surface);
            drawn += u32::from(before != surface);
            assert!(pass.back.bytes() == surface, "{item:x?}");
        }
    }
    assert!(drawn > 250, "{drawn}");
}
