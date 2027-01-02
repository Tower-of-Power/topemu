// SPDX-License-Identifier: MPL-2.0
//! Synthetic dots and object commands for the single-source contracts.

use super::*;
use alloc::vec;

fn put(mem: &mut MemBlock, at: usize, value: u16) {
    assert!(mem.write(at, &value.to_le_bytes()));
}

fn mix(v: &mut Video, at: usize, value: u16) {
    v.control.mixer[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn reg(v: &mut Video, at: usize, value: u16) {
    put(&mut v.ram, REG + at, value);
}

fn list(v: &mut Video, entry: usize, words: [u16; 8]) {
    for (i, value) in words.into_iter().enumerate() {
        put(&mut v.list, entry * 16 + i * 2, value);
    }
}

#[test]
fn byte_permutation_opaque_zero_page_seams_and_fractional_zoom() {
    let mut v = Video::new();
    let mut tiles = [0; 512];
    tiles[..4].copy_from_slice(&[0x12, 0x56, 0x34, 0x78]);
    for i in 1..4 {
        tiles[i * 128] = (u8::try_from(i).unwrap() + 8) << 4;
        put(&mut v.ram, i * 1024, u16::try_from(i).unwrap());
    }
    reg(&mut v, 0x40, 0x0100);
    reg(&mut v, 0x42, 0x0302);
    reg(&mut v, 0x50, 512);
    for x in 0..8 {
        assert_eq!(
            v.background(&tiles, 0, 0, x, 0),
            Some(u16::try_from(x).unwrap() + 1)
        );
    }
    for (x, y, pen) in [(512, 0, 9), (0, 256, 10), (512, 256, 11), (1024, 512, 1)] {
        reg(&mut v, 0x12, x);
        reg(&mut v, 0x16, y);
        assert_eq!(v.background(&tiles, 0, 0, 0, 0), Some(pen));
    }
    put(&mut v.ram, 0, 0x2000);
    assert_eq!(v.background(&tiles, 0, 0, 8, 0), None);
    reg(&mut v, 0x8e, 256);
    assert_eq!(v.background(&tiles, 0, 0, 8, 0), Some(0));
    reg(&mut v, 0x50, 1024);
    assert_eq!(v.scroll(0, 1, 0), (0, 0));
    reg(&mut v, 0x10, 0x8000);
    assert_eq!(v.scroll(0, 1, 0), (1, 0));
    reg(&mut v, 0x30, 0x3ff);
    assert_eq!(v.scroll(0, 0, 0), (1, 0));
}

#[test]
fn row_tables_as_coordinates_and_line_windows() {
    let mut v = Video::new();
    reg(&mut v, 4, 0x405);
    reg(&mut v, 0x22, 4);
    reg(&mut v, 0x26, 5);
    reg(&mut v, 0x38, 1);
    put(&mut v.ram, 0x806, 10);
    put(&mut v.ram, 0xc06, 20);
    assert_eq!(v.scroll(2, 1, 3), (14, 25));
    reg(&mut v, 4, 0x415);
    reg(&mut v, 6, 4);
    reg(&mut v, 2, 0x800);
    assert_eq!(v.scroll(2, 1, 3), (4, 8));
    for x in [9, 10, 20, 21] {
        assert_eq!(v.window(0, x, 3), (10..=20).contains(&x));
    }
    put(&mut v.ram, 0xc06, 0xffff);
    assert!(!v.window(0, 15, 3));
    reg(&mut v, 2, 0x840);
    assert!(v.window(0, 15, 3));
    reg(&mut v, 0, 0x8104);
    assert_eq!(v.scroll(2, 1, 3), (417, 8));
}

#[test]
fn mutable_text_bitmap_depth_backdrop_orientation_and_crop() {
    let mut v = Video::new();
    reg(&mut v, 0x5c, 16);
    put(&mut v.ram, 4096, 0x200);
    assert!(v.ram.set(0, 0x84));
    assert_eq!(v.text(0, 0), Some(0x18));
    assert_eq!(v.bitmap(0, 0), Some(4));
    assert!(v.ram.set(0, 0x30));
    assert_eq!(v.text(0, 0), Some(0x13));
    assert_eq!(v.bitmap(0, 0), None);
    reg(&mut v, 0, 0xa00);
    reg(&mut v, 0x8c, 0x17);
    assert_eq!(v.bitmap(0, 0), Some(0x130));
    reg(&mut v, 0x5e, 0x8001);
    put(&mut v.palette, 448, 0x7c00);
    v.dot(&[], true, 0, 320, 0);
    assert_eq!(&v.frame.bytes()[960..963], &[0; 3]);
    reg(&mut v, 2, 63);
    v.dot(&[], true, 0, 0, 0);
    assert_eq!(&v.frame.bytes()[..3], &[0, 0, 248]);
    reg(&mut v, 0, 0x8200);
    v.dot(&[], true, 0, 320, 0);
    assert_eq!(&v.frame.bytes()[960..963], &[0, 0, 248]);
}

#[test]
fn palette_aliases_independent_byte_merges_and_priority_ties() {
    let mut v = Video::new();
    v.write_colour(2, 1);
    assert_eq!(v.colour(0x8003), 0x10);
    v.write_colour(0x4003, 0x80);
    mix(&mut v, 0x4e, 128);
    v.write_colour(0x8002, 15);
    assert_eq!(v.colour(2), 31);
    assert_eq!(v.colour(0x4002), 30);
    assert_eq!(v.colour(0x4003), 128);
    put(&mut v.palette, 4, 31 << 5);
    put(&mut v.palette, 16, 31 << 10);
    for at in [0, 0x20, 0x22] {
        mix(&mut v, at, 4);
    }
    let planes = [Some(8), Some(2), None, None, None, None];
    assert_eq!(v.compose(planes, 0, (1, 0)), [248, 0, 0]);
    mix(&mut v, 0x4e, 0x1000);
    assert_eq!(v.compose(planes, 0, (1, 0)), [0, 0, 248]);
    mix(&mut v, 0x20, 0);
    assert_eq!(v.compose(planes, 0, (0xffff, 0)), [0, 248, 0]);
}

#[test]
fn all_alpha_factors_reverse_priority_signed_fade_and_shadow() {
    let mut v = Video::new();
    put(&mut v.palette, 2, 24);
    put(&mut v.palette, 4, 24 << 5);
    mix(&mut v, 0x20, 4);
    mix(&mut v, 0x22, 3);
    mix(&mut v, 0x30, 128);
    let planes = [Some(1), Some(2), None, None, None, None];
    for f in 0..8_u8 {
        mix(&mut v, 0x4e, 0x800 | u16::from(f) << 8);
        assert_eq!(
            v.compose(planes, 0, (0xffff, 0)),
            [24 * (7 - f), 24 * (f + 1), 0]
        );
    }
    mix(&mut v, 0, 6);
    mix(&mut v, 0x30, 0x1006);
    mix(&mut v, 0x4e, 0xb00);
    assert_eq!(v.compose(planes, 0, (2, 0)), [96, 96, 0]);
    assert_eq!(v.compose(planes, 0, (2, 128)), [0, 192, 0]);
    mix(&mut v, 0x30, 0x1036);
    assert_eq!(v.compose(planes, 0, (2, 0)), [0, 192, 0]);
    mix(&mut v, 0x46, 60);
    assert_eq!(v.compose(planes, 0, (0x3ffe, 0)), [80, 0, 0]);
}

#[test]
fn inline_skip_jump_displacement_clip_scaled_history_and_erase() {
    let mut v = Video::new();
    let rom = vec![0; 0x40_0000];
    v.control.ports[3] = 2;
    v.control.ports[0] = 3;
    list(&mut v, 0, [0x3000, 0, 0, 0, 0, 0, 0, 0]);
    list(&mut v, 1, [0xc000; 8]);
    list(&mut v, 3, [0xa005, 3, 10, 0, 0, 0, 0, 0]);
    list(&mut v, 5, [0x7003, 3, 11, 23, 3, 3, 14, 14]);
    list(&mut v, 6, [0x043a, 0x102, 1, 16, 0, 0, 0x200, 0x120]);
    list(&mut v, 7, [0xc000; 8]);
    assert!(v.list.write(0x800, &[0x12, 0x34, 0x56, 0x78]));
    assert_eq!(v.service(&rom), Some(false));
    assert_eq!(v.object(11, 3).0, 0xffff);
    list(&mut v, 0, [0xc000; 8]);
    v.control.ports[0] = 1;
    assert_eq!(v.service(&rom), Some(false));
    for (x, pixel) in [
        (10, 0xffff),
        (11, 0x121),
        (12, 0x122),
        (14, 0xffff),
        (23, 0x127),
        (24, 0xffff),
    ] {
        assert_eq!(v.object(x, 3).0, pixel);
    }
    v.control.ports[0] = 2;
    assert_eq!(v.service(&rom), None);
    assert_eq!(v.object(11, 3).0, 0xffff);
}

#[test]
fn alternate_exchange_indirect_table_end_codes_and_loop_limit() {
    let mut v = Video::new();
    let mut rom = vec![0; 0x40_0000];
    rom[..8].copy_from_slice(&[0xf1, 0x2f, 0x45, 0x6f, 0x12, 0x34, 0x56, 0x78]);
    v.control.ports[3] = 1;
    list(&mut v, 0, [0x300a, 0x104, 1, 16, 0, 0, 0, 0]);
    list(&mut v, 3, [0xc000; 8]);
    for pen in 0..16_u16 {
        put(&mut v.list, 16 + usize::from(pen) * 2, 0x40 | pen);
    }
    assert_eq!(v.service(&rom), Some(false));
    assert_eq!(v.service(&rom), None);
    assert_eq!(v.service(&rom), Some(false));
    assert_eq!(v.object(0, 0).0, 0xffff);
    assert_eq!(v.object(1, 0).0, 0x41);
    assert_eq!(v.object(3, 0).0, 0x4f);
    assert_eq!(v.object(8, 0).0, 0xffff);
    list(&mut v, 0, [0x8000, 0, 0, 0, 0, 0, 0, 0]);
    v.control.ports[3] = 0;
    assert_eq!(v.service(&rom), Some(true));
}

#[test]
fn eight_bit_ram_objects_keep_original_pitch_and_shadow_existing_colour() {
    let mut v = Video::new();
    let rom = vec![0; 0x40_0000];
    v.control.ports[3] = 2;
    v.control.ports[5] = 1;
    v.control.ports[0] = 3;
    // The last pen of the first fetch ends row zero. Row one starts
    // two fetches later, and is horizontally reversed at readout.
    list(&mut v, 0, [0x060a, 0x202, 2, 8, 0, 0, 0x200, 0x8100]);
    list(&mut v, 1, [0x0e0a, 0x101, 1, 4, 0, 0, 0x204, 0]);
    list(&mut v, 2, [0xc000; 8]);
    assert!(v.list.write(0x800, &[4, 5, 6, 255, 7, 8, 9, 10]));
    assert!(v.list.write(0x808, &[3, 5, 7, 9, 11, 13, 15, 17]));
    assert!(v.list.write(0x810, &[0, 1, 0, 0]));
    assert_eq!(v.service(&rom), Some(false));
    v.control.ports[2] = 1;
    v.control.ports[0] = 1;
    assert_eq!(v.service(&rom), Some(false));
    assert_eq!(v.object(319, 0), (0x8104, 0x81));
    assert_eq!(v.object(318, 0), (0x0105, 0x81));
    assert_eq!(v.object(315, 0).0, 0xffff);
    assert_eq!(v.object(319, 1).0, 0x8103);
    assert_eq!(v.object(312, 1).0, 0x8111);
}

#[test]
fn scanout_observes_writes_between_neighbouring_dots() {
    let mut v = Video::new();
    let mut tiles = [0; 128];
    tiles[0] = 0x11;
    reg(&mut v, 2, 0x3e);
    reg(&mut v, 0x50, 512);
    mix(&mut v, 0x22, 1);
    put(&mut v.palette, 2, 31);
    v.dot(&tiles, true, 0, 0, 0);
    put(&mut v.palette, 2, 31 << 5);
    v.dot(&tiles, true, 0, 1, 0);
    assert_eq!(&v.frame.bytes()[..6], &[248, 0, 0, 0, 248, 0]);
    v.dot(&tiles, false, 0, 0, 0);
    assert_eq!(&v.frame.bytes()[..3], &[0; 3]);
}

fn noise(seed: &mut u32) -> u32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    *seed
}

fn scatter(mem: &mut MemBlock, seed: &mut u32, sparse: bool) {
    assert!(mem.update(0, mem.len(), |bytes| {
        for byte in bytes {
            let [a, b, c, _] = noise(seed).to_le_bytes();
            *byte = if sparse { a & b & c } else { a };
        }
    }));
}

/// Leave no object on half of the dots of a surface.
fn clear_half(surface: &mut MemBlock, seed: &mut u32) {
    assert!(surface.update(0, surface.len(), |bytes| {
        for pixel in bytes.chunks_exact_mut(3) {
            let [pick, sign, ..] = noise(seed).to_le_bytes();
            if pick & 1 == 0 {
                pixel[..2].copy_from_slice(&[0xff, sign | 0x7f]);
            }
        }
    }));
}

#[test]
fn painted_dots_match_the_mixer() {
    let mut seed = 0x5279_0003;
    let mut v = Video::new();
    scatter(&mut v.palette, &mut seed, false);
    // Dots with a colour of their own, and dots that are blended or shaded.
    let mut kinds = [0; 2];
    for case in 0..6000 {
        for byte in &mut v.control.mixer {
            *byte = noise(&mut seed).to_le_bytes()[1];
        }
        // Few distinct priorities, so that ties and hidden planes are common.
        for at in (0..0x2c).step_by(2) {
            v.control.mixer[at] &= if case % 2 == 0 { 0xf3 } else { 0xff };
        }
        let mixer = v.mixer();
        let paint = mixer::Paint::new(&mixer);
        let order: alloc::vec::Vec<_> = [mixer::EMPTY, mixer::BACK]
            .into_iter()
            .chain(mixer.order())
            .collect();
        for pair in order.windows(2) {
            let mut dot = |plane| {
                let [low, high, ..] = noise(&mut seed).to_le_bytes();
                (plane, u16::from_le_bytes([low, high & 0x3f]))
            };
            let (top, next) = (dot(pair[1]), dot(pair[0]));
            let [low, high, flags, pick] = noise(&mut seed).to_le_bytes();
            let raw = if pick.trailing_zeros() >= 2 {
                0x7fff | u16::from(pick & 128) << 8
            } else {
                u16::from_le_bytes([low, high])
            };
            let pixel = |(plane, index)| mixer.pixel(plane, index);
            let model = mixer.mix(pixel(top), pixel(next), (raw, flags));
            assert_eq!(
                paint.dot(top, next, (raw, flags)),
                model,
                "case {case}, {top:?} over {next:?}, object {raw:04x} {flags:02x}"
            );
            let alone = mixer.mix(pixel(top), pixel((mixer::EMPTY, 0)), (0xffff, 0));
            kinds[usize::from(alone == model)] += 1;
        }
    }
    assert!(kinds.iter().all(|&dots| dots > 4000), "{kinds:?}");
}

/// Values at which an unmasked register would leave its memory.
const EDGES: [u16; 8] = [0, 0xffff, 0x8000, 0x7fff, 0x01ff, 0x0200, 0xfe00, 0xfc00];

/// Names and pens, then registers and row tables that differ by case.
fn scene(v: &mut Video, seed: &mut u32, case: u32) {
    let edges = case % 5 == 4;
    scatter(&mut v.ram, seed, case % 2 == 0);
    for at in (0..0x90).step_by(2) {
        let [low, high, pick, _] = noise(seed).to_le_bytes();
        let value = if edges {
            EDGES[usize::from(pick & 7)]
        } else {
            u16::from_le_bytes([low, high])
        };
        reg(v, at, value);
    }
    // Random masks would hide nearly every plane.
    let [masks, off, flip, _] = noise(seed).to_le_bytes();
    reg(v, 2, u16::from(masks) << 6 | u16::from(off & off >> 4 & 15));
    reg(v, 0x8e, u16::from(masks) << 8);
    reg(
        v,
        0,
        u16::from(off) << 8 & 0xcd00 | u16::from(flip & 15) | u16::from(flip & 16) << 5,
    );
}

#[test]
fn spans_match_the_dots_of_the_model() {
    let mut seed = 0x5279_0001;
    let mut v = Video::new();
    // Not a power of two, and far smaller than the reach of a tile name.
    let mut tiles = MemBlock::new(v.ram.id(), v.ram.class(), 0x3f80);
    scatter(&mut tiles, &mut seed, true);
    scatter(&mut v.palette, &mut seed, false);
    for buffer in &mut v.buffers {
        scatter(buffer, &mut seed, false);
        clear_half(buffer, &mut seed);
    }
    let mut coloured = 0;
    for case in 0..200 {
        scene(&mut v, &mut seed, case);
        for byte in &mut v.control.mixer {
            *byte = noise(&mut seed).to_le_bytes()[1];
        }
        for byte in &mut v.control.latched {
            *byte = noise(&mut seed).to_le_bytes()[2];
        }
        v.control.front = case % 3 == 0;
        // Two partial lines around a whole one.
        let [line, from, to, bank] = noise(&mut seed).to_le_bytes();
        let start = usize::from(line % 220) * WIDTH + usize::from(from);
        let middle = start + 1 + usize::from(to);
        let end = start + 2 * WIDTH;
        v.seek(start);
        v.scan(tiles.bytes(), true, bank, middle);
        v.scan(tiles.bytes(), true, bank, end);
        let drawn = v.frame.bytes()[start * 3..end * 3].to_vec();
        for at in start..end {
            v.dot(tiles.bytes(), true, bank, at % WIDTH, at / WIDTH);
            let (fast, model) = (
                &drawn[(at - start) * 3..][..3],
                &v.frame.bytes()[at * 3..][..3],
            );
            assert_eq!(
                fast,
                model,
                "case {case}, dot {} of line {}",
                at % WIDTH,
                at / WIDTH
            );
            coloured += usize::from(model != [0; 3]);
        }
    }
    assert!(coloured > 40_000, "{coloured}");
}

#[test]
fn pending_dots_read_only_what_the_registers_tell() {
    let mut seed = 0x5279_0007;
    let mut v = Video::new();
    let mut tiles = MemBlock::new(v.ram.id(), v.ram.class(), 0x4000);
    scatter(&mut tiles, &mut seed, true);
    scatter(&mut v.palette, &mut seed, false);
    // Bytes that could change, and pictures that differ with the others.
    let (mut free, mut shown) = (0, 0);
    for case in 0..200 {
        scene(&mut v, &mut seed, case);
        let [line, from, to, pick] = noise(&mut seed).to_le_bytes();
        for byte in &mut v.control.mixer {
            *byte = noise(&mut seed).to_le_bytes()[1];
        }
        // Text, bitmap and planes take turns to be off.
        let masks = v.reg(2) | u16::from(pick & 0x3f);
        reg(&mut v, 2, masks);
        let start = usize::from(line % 220) * WIDTH + usize::from(from);
        let end = start + 1 + usize::from(to) * 5;
        v.seek(start);
        let (reach, lines) = (v.reach(), v.waiting(end));
        let draw = |v: &mut Video| {
            v.seek(start);
            v.scan(tiles.bytes(), true, pick >> 7, end);
            v.frame.bytes()[start * 3..end * 3].to_vec()
        };
        let before = draw(&mut v);
        // Change every byte that they cannot read, all at once.
        let change = |v: &mut Video, held: bool| {
            let mut count = 0;
            assert!(v.ram.update(0, REG, |bytes| {
                for (at, byte) in bytes.iter_mut().enumerate() {
                    if reach.holds(&lines, at) == held {
                        *byte ^= 0xff;
                        count += 1;
                    }
                }
            }));
            count
        };
        let count = change(&mut v, false);
        assert!(draw(&mut v) == before, "case {case}, {count} bytes");
        free += count;
        change(&mut v, true);
        shown += usize::from(draw(&mut v) != before);
        // Nothing waits behind the last line.
        v.seek(WIDTH * HEIGHT);
        let none = v.waiting(WIDTH * HEIGHT + 9);
        assert!((0..REG).all(|at| !reach.holds(&none, at)));
        assert!((REG..0x2_0000).all(|at| reach.holds(&none, at)));
    }
    assert!(free > 200 * 0x8000, "{free}");
    assert!(shown > 120, "{shown}");
}

/// Palette entry of a source dot in the map of `wrap_boundaries…`.
fn source(x: usize, y: usize) -> usize {
    (x / 16 + y / 16 % 8 * 64) * 16 + (x + y) % 16
}

/// A line, a plane, register or VRAM words and the palette entry of a dot.
type Case = (
    usize,
    usize,
    &'static [(usize, u16)],
    fn(usize) -> Option<usize>,
);

/// The expectations are worked out by hand from the register map in the
/// crate notes, so that the dots and the spans cannot share a mistake.
const BOUNDARIES: [Case; 27] = [
    // Scroll at its maximum, and a seam inside the line.
    (3, 1, &[(0x12, 0xffff), (0x16, 0xffff)], |x| {
        Some(source((x + 1023) % 1024, 2))
    }),
    (199, 1, &[(0x12, 896), (0x16, 313)], |x| {
        Some(source((x + 896) % 1024, 0))
    }),
    // Nine signed bits of centre at full size, ten at any other.
    (100, 1, &[(0x30, 0xff00), (0x32, 0x1ff)], |x| {
        Some(source(x + 256, 101))
    }),
    (99, 2, &[(0x54, 1024), (0x34, 0x200), (0x36, 0xffff)], |x| {
        Some(source(x.midpoint(512), 50))
    }),
    // Scale zero acts as 128. The largest steps by 131104 / 2^20.
    (200, 1, &[(0x50, 0xf000)], |x| {
        Some(source(x * 4 % 1024, 288))
    }),
    (200, 1, &[(0x50, 0xffff)], |x| {
        Some(source((x * 131_104) >> 20, 25))
    }),
    (200, 1, &[(0, 0xc000), (0x52, 0)], |x| Some(source(x, 288))),
    (201, 1, &[(0x50, 1024), (0x10, 0xffff)], |x| {
        Some(source(x.div_ceil(2), 100))
    }),
    // The unscaled layers.
    (
        3,
        3,
        &[(0x22, 0xffff), (0x26, 0xffff), (0x38, 0xffff)],
        |x| Some(source((x + 512) % 1024, 2)),
    ),
    (
        3,
        4,
        &[(0x2a, 0xffff), (0x2e, 0xffff), (0x3c, 0xfe00)],
        |x| Some(source((x + 1023) % 1024, 2)),
    ),
    // Line tables in the last bank.
    (
        101,
        3,
        &[(4, 0xfc05), (0x1_f8ca, 0xffff), (0x1_fcca, 0xfe07)],
        |x| Some(source((x + 1023) % 1024, 7)),
    ),
    (
        20,
        4,
        &[(4, 0xfc0a), (0x1_fa28, 0xfe00), (0x1_fe28, 0xffff)],
        |x| Some(source(x + 512, 511)),
    ),
    // Reversed scans.
    (23, 1, &[(0, 0x8200)], |x| Some(source(415 - x, 200))),
    (23, 1, &[(0, 0x8201)], |x| Some(source(x, 23))),
    (23, 1, &[(0, 0x8101)], |x| Some(source(415 - x, 23))),
    (23, 1, &[(0, 0x8200), (0x50, 0)], |x| {
        Some(source((415 - x) * 4 % 1024, 288))
    }),
    // Rectangles: nine bits of column, eight of line, both ends included.
    (
        100,
        1,
        &[
            (2, 0x800),
            (6, 1),
            (0x60, 0xfe64),
            (0x62, 0xff64),
            (0x64, 0xfec7),
            (0x66, 0xff64),
        ],
        |x| (100..200).contains(&x).then(|| source(x, 100)),
    ),
    (
        101,
        1,
        &[
            (2, 0x800),
            (6, 1),
            (0x60, 0xfe64),
            (0x62, 0xff64),
            (0x64, 0xfec7),
            (0x66, 0xff64),
        ],
        |_| None,
    ),
    (
        100,
        1,
        &[
            (2, 0x840),
            (6, 1),
            (0x60, 100),
            (0x62, 0),
            (0x64, 199),
            (0x66, 0xffff),
        ],
        |x| (!(100..200).contains(&x)).then(|| source(x, 100)),
    ),
    (
        100,
        1,
        &[
            (2, 0x800),
            (6, 1),
            (0x60, 200),
            (0x62, 0),
            (0x64, 100),
            (0x66, 255),
        ],
        |_| None,
    ),
    (
        123,
        1,
        &[
            (0, 0x8200),
            (2, 0x800),
            (6, 1),
            (0x60, 400),
            (0x62, 100),
            (0x64, 0xffff),
            (0x66, 100),
        ],
        |x| (x < 16).then(|| source(415 - x, 100)),
    ),
    (
        100,
        1,
        &[
            (2, 0x800),
            (6, 3),
            (0x66, 255),
            (0x68, 415),
            (0x6c, 415),
            (0x6e, 255),
        ],
        |x| (x == 0 || x == 415).then(|| source(x, 100)),
    ),
    // Line windows in the last bank. An end of FFFF closes the line.
    (
        101,
        1,
        &[
            (2, 0x800),
            (4, 0xfc10),
            (6, 4),
            (0x1_f8ca, 0xfe0a),
            (0x1_fcca, 0xfe14),
        ],
        |x| (10..21).contains(&x).then(|| source(x, 101)),
    ),
    (
        101,
        1,
        &[
            (2, 0x800),
            (4, 0xfc10),
            (6, 4),
            (0x1_f8ca, 10),
            (0x1_fcca, 0xffff),
        ],
        |_| None,
    ),
    // Bitmaps of four and eight bits, low nibble first.
    (
        1,
        5,
        &[(0x88, 0xffff), (0x8a, 0xffff), (0x8c, 0xffff)],
        |x| {
            let x = (x + 511) % 512;
            let pen = (((x / 2 * 7 + 1) % 256) >> (x % 2 * 4)) & 15;
            (pen != 0).then_some(0x1ff0 + pen)
        },
    ),
    (
        1,
        5,
        &[(0, 0x8800), (0x88, 0xffff), (0x8a, 0xffff), (0x8c, 0xffff)],
        |x| {
            let pen = ((x + 511) % 512 * 7 + 1) % 256;
            (pen != 0).then_some(0x1f00 + pen)
        },
    ),
    // The last character of the last bank, named from the last page.
    (
        223,
        0,
        &[(0x5c, 0xffff), (0x1_fffc, 0x3412), (0x1_fffe, 0x7856)],
        |x| Some(0x7f0 + x % 8 + 1),
    ),
];

#[test]
fn wrap_boundaries_and_extreme_registers_match_the_register_map() {
    // One tile for every code. Its pen is the sum of column and row.
    let mut tiles = [0; 128];
    for (line, row) in tiles.chunks_exact_mut(8).enumerate() {
        for x in 0..16 {
            let pen = u8::try_from((x + line) % 16).unwrap();
            row[x / 8 * 4 + [0, 2, 1, 3][x / 2 % 4]] |= pen << ((1 - x % 2) * 4);
        }
    }
    let mut seen = [0; 2];
    for (case, (y, plane, words, expected)) in BOUNDARIES.into_iter().enumerate() {
        let mut video = Video::new();
        for entry in 0..0x4000 {
            put(&mut video.palette, usize::from(entry) * 2, entry);
        }
        for at in 0..512 {
            assert!(video.ram.set(at, u8::try_from((at * 7 + 1) % 256).unwrap()));
        }
        // Names of the last text line.
        for x in 0..52 {
            put(&mut video.ram, 0x1_fd80 + x * 2, 0xffff);
        }
        // Four pages, selected with the unused bit set, of opaque tiles.
        for (column, line) in (0..64_usize).flat_map(|x| (0..32_usize).map(move |y| (x, y))) {
            let page = 8 + column / 32 + line / 16 * 2;
            let name = u16::try_from((column + line % 8 * 64) * 16).unwrap() | 0x2000;
            put(
                &mut video.ram,
                page * 1024 + line % 16 * 64 + column % 32 * 2,
                name,
            );
        }
        for layer in 0..4 {
            reg(&mut video, 0x40 + layer * 4, 0x8988);
            reg(&mut video, 0x42 + layer * 4, 0x8b8a);
        }
        for at in [0x50, 0x52, 0x54, 0x56] {
            reg(&mut video, at, 512);
        }
        reg(&mut video, 0x8e, 0x0f00);
        reg(&mut video, 0x5e, 0x1e00);
        mix(&mut video, 0x20 + plane * 2, 2);
        mix(&mut video, 0x2c, 0x80);
        for &(at, value) in words {
            put(&mut video.ram, if at < 256 { REG + at } else { at }, value);
        }
        let start = y * WIDTH;
        video.seek(start);
        video.scan(&tiles, true, 0, start + WIDTH);
        let span = video.frame.bytes()[start * 3..][..WIDTH * 3].to_vec();
        for x in 0..WIDTH {
            video.dot(&tiles, true, 0, x, y);
            let entry = expected(x);
            seen[usize::from(entry.is_some())] += 1;
            // The backdrop has a palette window of its own.
            let colour = entry.unwrap_or(0x3e00);
            let rgb = [0, 5, 10].map(|bit| u8::try_from((colour >> bit & 31) * 8).unwrap());
            assert_eq!(&span[x * 3..][..3], &rgb, "case {case}, span at {x}");
            assert_eq!(
                &video.frame.bytes()[(start + x) * 3..][..3],
                &rgb,
                "case {case}, dot at {x}"
            );
        }
    }
    assert!(seen.iter().all(|&dots| dots > 1000), "{seen:?}");
}
