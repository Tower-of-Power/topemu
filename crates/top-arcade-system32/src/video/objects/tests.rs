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
/// Bytes of a bank of the sprite ROM.
const BANK: usize = 0x40_0000;

fn noise(seed: &mut u32) -> u32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    *seed
}

/// Colour of a pen in the table at byte `table` of the list, or `None` if the
/// tested low bits are all ones.
fn indirect(pass: &Pass, table: usize, wide: bool, pen: u16) -> Option<u16> {
    let [index, below] = if wide { [pen / 16, pen % 16] } else { [pen, 0] };
    let at = (table + 2 * usize::from(index)) % 0x2_0000;
    let held = u16::from_le_bytes([pass.ram[at], pass.ram[at + 1]]);
    let [a, b] = [pass.control.latched[4], pass.control.latched[5]];
    let end = 15 - u16::from(a & 1) - u16::from(a >> 1 & 1) - u16::from(b & 3);
    let mut tested = if wide { 4..end } else { 0..end };
    if tested.all(|bit| held >> bit & 1 == 1) {
        return None;
    }
    let value = if wide { held / 16 * 16 + below } else { held };
    Some(if b & 1 == 1 { value | 0x8000 } else { value })
}

/// Value of a source dot, or `None` where the object is clear: an end code
/// and every dot after it, or pen zero (note 3).
fn dot(pass: &Pass, item: [u16; 8], table: usize, row: usize, x: usize) -> Option<u16> {
    let wide = item[0] & 0x200 != 0;
    let mapped = item[0] & 0x2000 != 0;
    let ends = item[0] & 0x100 == 0;
    let (group, code, pitch) = if wide {
        (4, 255, item[1] & 63)
    } else {
        (8, 15, item[1] >> 1 & 63)
    };
    // The pitch and the address both count groups of 32 bits.
    let first = usize::from(item[6]) + usize::from(item[2] >> 12) * 0x1_0000;
    let first = (first + usize::from(pitch) * row) * 4;
    let bank = usize::from(item[3] >> 11 & 1) + 2 * usize::from(item[3] >> 14 & 1);
    let bank = bank % (pass.rom.len() / BANK);
    let pen = |x: usize| {
        let at = first + if wide { x } else { x / 2 };
        let byte = if item[0] & 0x400 != 0 {
            pass.ram[at % 0x2_0000]
        } else {
            pass.rom[bank * BANK + at % BANK]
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
    } else if mapped {
        (value != 0 || edge)
            .then(|| indirect(pass, table, wide, value))
            .flatten()
    } else {
        let dark = pass.control.mixer[0x4c] & 15 < 4;
        (value != 0).then_some(item[7] & !code | value | if dark { 0 } else { 0x8000 })
    }
}

/// Draw one object dot by dot on a copy of the surface.
fn paint(pass: &Pass, item: [u16; 8], table: usize, surface: &mut [u8]) {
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
            let Some(value) = dot(pass, item, table, row, column) else {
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
            let table = usize::from(item[7] & 8191) * 16;
            pass.draw(item, table);
            let before = surface.clone();
            paint(&pass, item, table, &mut surface);
            drawn += u32::from(before != surface);
            assert!(pass.back.bytes() == surface, "{item:x?}");
        }
    }
    assert!(drawn > 250, "{drawn}");
}

/// Follow the whole list and paint its objects. Returns the kinds of entries
/// that were met, and how many objects changed the surface from a bank above
/// the first one and with an inline table.
fn follow(pass: &mut Pass, surface: &mut [u8]) -> [usize; 6] {
    let mut met = [0; 6];
    let mut entry = 0_usize;
    for _ in 0..8192 {
        let at = entry % 8192 * 16;
        let item: [u16; 8] = core::array::from_fn(|i| {
            u16::from_le_bytes([pass.ram[at + 2 * i], pass.ram[at + 2 * i + 1]])
        });
        let [_, down, across, ..] = item;
        let bit = |n: u16| item[0] >> n & 1 == 1;
        met[usize::from(item[0] >> 14)] += 1;
        entry += 1;
        match [bit(15), bit(14)] {
            [false, false] => {
                let inline = bit(13) && bit(12);
                let table = if inline {
                    entry
                } else {
                    usize::from(item[7] & 8191)
                };
                let before = surface.to_vec();
                paint(pass, item, table * 16, surface);
                if before != surface {
                    met[4] += usize::from(item[3] & 0x4800 != 0 && !bit(10));
                    met[5] += usize::from(inline);
                }
                entry += if inline { 2 } else { 0 };
            }
            [false, true] => {
                let edges = item.map(|v| signed(v, 12));
                if bit(12) {
                    pass.include = [edges[0], edges[1], edges[2], edges[3]];
                }
                if bit(13) {
                    pass.exclude = [edges[4], edges[5], edges[6], edges[7]];
                }
            }
            [true, false] => {
                if bit(13) {
                    pass.displacement = [signed(down, 12), signed(across, 12)];
                }
                entry = usize::from(item[0] & 8191);
            }
            _ => break,
        }
    }
    met
}

/// A list of objects, clips and jumps over random bytes, which also serve as
/// tables and as sources.
fn random_list(seed: &mut u32, list: &mut [u8]) {
    for (at, two) in list.chunks_mut(2).enumerate() {
        let value = noise(seed);
        // One entry in eight of a table is clear.
        let clear = at % 2 == 0 && (value >> 16).trailing_zeros() >= 3;
        let word = if clear { 0xffff } else { value as u16 };
        two.copy_from_slice(&word.to_le_bytes());
    }
    // Each jump leads to the next of these pages.
    let (mut entry, mut page) = (0, 0);
    for step in 0..30_u16 {
        let mut item: [u16; 8] = core::array::from_fn(|_| noise(seed) as u16);
        let mut next = entry + 1;
        match item[7] >> 13 {
            0 => {
                let [y, x, ..] = item.map(|v| v & 63);
                item[0] = 0x4000 | item[0] & 0x3000 | (y >> 1);
                item[1..4].copy_from_slice(&[223 - y / 4, x, 400 - x]);
                item[4..].copy_from_slice(&[y, y + 50, x + 60, x + 120]);
            }
            1 => {
                page = (page + 997) % 8192;
                next = page;
                item[0] = 0x8000 | item[0] & 0x2000 | next as u16;
                item[1] = (item[1] & 31) + 0xff0;
                item[2] = (item[2] & 31) + 0xff0;
            }
            _ => {
                item[0] &= 0x3fff;
                item[1] &= 0x3f7f;
                item[2] &= 63;
                item[3] &= 0xfc7f;
                item[4] = item[4] % 300 + 0xfe0;
                item[5] = item[5] % 480 + 0xfe0;
                item[6] &= 0x0fff;
                if step % 4 == 0 {
                    item[6] |= 0xf000;
                    item[2] |= 0xf000;
                }
                next += if item[0] & 0x3000 == 0x3000 { 2 } else { 0 };
            }
        }
        list[entry * 16..][..16].copy_from_slice(&item.map(u16::to_le_bytes).concat());
        entry = next;
    }
    list[entry * 16 + 1] = 0xc0;
}

#[test]
fn random_lists_match_the_objects_of_the_notes() {
    let mut seed = 0x5446_0032;
    let mut rom = vec![0; 4 * BANK];
    for bank in rom.chunks_mut(BANK) {
        let (low, high) = bank.split_at_mut(BANK - 0x8000);
        for byte in low[..0x8000].iter_mut().chain(high) {
            *byte = noise(&mut seed) as u8;
        }
    }
    let mut video = Video::new();
    for surface in &mut video.buffers {
        assert!(surface.fill(0, surface.len(), 0xff));
    }
    let mut surfaces = [0, 1].map(|i| video.buffers[i].bytes().to_vec());
    let mut blank = Video::new();
    let mut front = 0;
    let mut met = [0; 6];
    let mut list = vec![0; 0x2_0000];
    for round in 0..24 {
        random_list(&mut seed, &mut list);
        let looping = round % 8 == 7;
        if looping {
            // An entry that jumps to itself.
            list[1] = 0x80;
            list[0] = 0;
        }
        assert!(video.list.write(0, &list));
        // Manual service. The other ports take any value.
        let [low, high, other, picked] = noise(&mut seed).to_le_bytes();
        let command = if matches!(round % 8, 0 | 7) {
            3
        } else {
            picked & 3
        };
        video.control.ports = [command, 0, other, 2, low, high, picked >> 2, 0];
        video.control.mixer[0x4c] = other;
        let wanted = video.control.ports;
        let result = video.service(&rom);
        // Erase the surface on display, then draw into it and show the other.
        if command & 2 != 0 {
            surfaces[front].fill(0xff);
        }
        if command & 1 != 0 {
            blank.control = video.control;
            blank.control.latched = wanted;
            let mut pass = Pass {
                ram: &list,
                rom: &rom,
                back: &mut blank.frame,
                control: &blank.control,
                displacement: [0; 2],
                include: [0, 223, 0, 415],
                exclude: [0, -1, 0, -1],
            };
            let new = follow(&mut pass, &mut surfaces[front]);
            met = core::array::from_fn(|i| met[i] + new[i]);
            front ^= 1;
        }
        assert_eq!(result, (command & 1 != 0).then_some(looping), "{round}");
        assert_eq!(usize::from(video.control.front), front, "{round}");
        assert_eq!(video.control.ports[0], 0);
        for (surface, wanted) in video.buffers.iter().zip(&surfaces) {
            assert!(surface.bytes() == wanted, "round {round}");
        }
    }
    let [draws, clips, _, ends, banks, inline] = met;
    assert!(draws > 150 && clips > 20 && ends > 5, "{met:?}");
    assert!(banks > 20 && inline > 10, "{met:?}");
}
