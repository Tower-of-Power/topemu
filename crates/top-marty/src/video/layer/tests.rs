// SPDX-License-Identifier: MPL-2.0
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use super::*;

const PAGE: usize = PAGE_SIZE as usize;

fn memory(blocks: &[(usize, &[u8])]) -> Box<[u8; VRAM_SIZE]> {
    let mut vram: Box<[u8; VRAM_SIZE]> = vec![0; VRAM_SIZE].try_into().expect("the size");
    for &(start, bytes) in blocks {
        vram[start..start + bytes.len()].copy_from_slice(bytes);
    }
    vram
}

fn read<const N: usize>(
    vram: &[u8; VRAM_SIZE],
    view: View,
    format: Format,
    start: u32,
    first: u32,
) -> [u16; N] {
    let mut pixels = [0xdead; N];
    fetch(vram, view, format, start, first, &mut pixels);
    pixels
}

#[test]
fn two_layers_of_sixteen_colours() {
    let vram = memory(&[(0x100, &[0x21, 0x43, 0x65]), (PAGE + 0x100, &[0xba, 0xdc])]);
    // The low half of a byte is the pixel on the left.
    let layer = |page, first| read(&vram, View::Page(page), Format::Four, 0x100, first);
    assert_eq!(layer(0, 0), [1, 2, 3, 4]);
    assert_eq!(layer(1, 0), [0xa, 0xb, 0xc, 0xd]);
    assert_eq!(layer(0, 1), [2, 3, 4, 5]);
}

#[test]
fn two_layers_of_direct_colour() {
    let vram = memory(&[
        (8, &[0x34, 0x12, 0x78, 0x56]),
        (PAGE + 8, &[0xff, 0x7f, 0, 0x80]),
    ]);
    // The low byte comes first.
    let layer = |page| read(&vram, View::Page(page), Format::Sixteen, 8, 0);
    assert_eq!(layer(0), [0x1234, 0x5678]);
    assert_eq!(layer(1), [0x7fff, 0x8000]);
}

#[test]
fn one_layer_takes_four_bytes_of_each_page_in_turn() {
    let vram = memory(&[
        (4, &[0, 1, 2, 3, 8, 9, 10, 11]),
        (PAGE + 4, &[4, 5, 6, 7, 12, 13, 14, 15]),
    ]);
    let bytes = read(&vram, View::Whole, Format::Eight, 8, 0);
    assert_eq!(
        bytes,
        core::array::from_fn::<_, 16, _>(|index| index as u16)
    );
    let words = read(&vram, View::Whole, Format::Sixteen, 8, 1);
    assert_eq!(words, [0x0302, 0x0504, 0x0706, 0x0908]);
}

#[test]
fn the_views_reach_every_byte_once_and_wrap() {
    let mut seen = vec![false; VRAM_SIZE];
    for address in 0..VRAM_SIZE as u32 {
        let place = View::Whole.locate(address);
        // Eight bytes of the view are four of each page.
        let [group, byte] = [address / 8, address % 8].map(|part| part as usize);
        assert_eq!(place, byte / 4 * PAGE + group * 4 + byte % 4);
        assert!(!core::mem::replace(&mut seen[place], true));
        assert_eq!(View::Whole.locate(address + VRAM_SIZE as u32), place);
    }
    for page in 0..2 {
        let view = View::Page(page);
        let base = usize::from(page) * PAGE;
        assert_eq!(view.locate(0), base);
        assert_eq!(view.locate(PAGE_SIZE - 1), base + PAGE - 1);
        assert_eq!(view.locate(PAGE_SIZE), base);
    }
    let vram = memory(&[(0, &[1, 2]), (PAGE - 2, &[3, 4]), (PAGE, &[5, 6])]);
    let row = read(&vram, View::Page(0), Format::Sixteen, PAGE_SIZE - 2, 0);
    assert_eq!(row, [0x0403, 0x0201]);
    // Addresses and pixel numbers wrap: this is six bytes before the start.
    let vram = memory(&[
        (0, &[1, 2]),
        (VRAM_SIZE - 4, &[5, 6, 7, 8]),
        (PAGE - 2, &[3, 4]),
    ]);
    let row = read(
        &vram,
        View::Whole,
        Format::Sixteen,
        u32::MAX - 1,
        u32::MAX - 1,
    );
    assert_eq!(row, [0x0403, 0x0605, 0x0807, 0x0201]);
}

#[test]
fn units_of_the_address_registers() {
    // The pixels in a unit, `official` \[1, section 7.2].
    let pixels = |view: View, bits| view.unit() * 8 / bits;
    assert_eq!([4, 16].map(|bits| pixels(View::Page(0), bits)), [8, 2]);
    assert_eq!([8, 16].map(|bits| pixels(View::Whole, bits)), [8, 4]);
}

const WIDE: (View, Format) = (View::Whole, Format::Eight);
const PAGE_4: (View, Format) = (View::Page(0), Format::Four);
const PAGE_16: (View, Format) = (View::Page(0), Format::Sixteen);

#[test]
fn the_fetch_start_moves_a_row_in_its_window() {
    let row = |origin, zoom| {
        let row = Row::new(PAGE_16, (100, 110), origin, zoom, 0, true)?;
        Some((row.left, row.phase, row.first, row.count()))
    };
    assert_eq!(row(100, 1), Some((100, 0, 0, 10)));
    // Pixels pass before the window opens.
    assert_eq!(row(93, 1), Some((100, 0, 7, 10)));
    assert_eq!(row(93, 4), Some((100, 3, 1, 4)));
    // The window opens before the first pixel.
    assert_eq!(row(104, 3), Some((104, 0, 0, 2)));
    assert_eq!(row(110, 1), None);
}

#[test]
fn every_zoom_gives_each_clock_its_pixel() {
    for zoom in 1..=16 {
        for origin in [80, 93, 99, 100, 101, 130, 149] {
            let Some(row) = Row::new(PAGE_16, (100, 150), origin, zoom, 0, true) else {
                panic!("no row");
            };
            assert_eq!(row.left, origin.max(100));
            for clock in row.left..150 {
                let pixel = row.first + (clock - row.left + row.phase) / zoom;
                assert_eq!(pixel, (clock - origin) / zoom, "{zoom} {origin} {clock}");
            }
            let last = (149 - origin) / zoom;
            assert_eq!(row.count() as u32, last - row.first + 1, "{zoom} {origin}");
        }
    }
}

#[test]
fn a_row_carries_or_wraps_in_256_units() {
    // Each pixel of the 16-colour and the direct-colour layer, and each byte of
    // the one-layer view, holds a value from its own address.
    let mut vram = memory(&[]);
    for address in 0..0x2000_u32 {
        for view in [View::Page(0), View::Page(1)] {
            vram[view.locate(address)] = (address >> 8) as u8 ^ address as u8;
        }
    }
    for ((view, format), per_unit) in [
        (PAGE_4, 8),
        (PAGE_16, 2),
        ((View::Page(1), Format::Four), 8),
        (WIDE, 8),
        ((View::Whole, Format::Sixteen), 4),
    ] {
        // Two units before the end of the second block.
        for (carry, after) in [(true, 512), (false, 256)] {
            let Some(row) = Row::new((view, format), (0, 64), 0, 1, 510, carry) else {
                panic!("no row");
            };
            let mut pixels = [0; 64];
            row.read(&vram, &mut pixels);
            let mut expected = [0; 64];
            let (before, rest) = expected.split_at_mut(2 * per_unit);
            fetch(&vram, view, format, 510 * view.unit(), 0, before);
            fetch(&vram, view, format, after * view.unit(), 0, rest);
            assert_eq!(pixels, expected, "{format:?} {carry}");
        }
    }
}

#[test]
fn a_wrapped_row_repeats_its_block() {
    let mut vram = memory(&[]);
    for (address, byte) in vram[..0x400].iter_mut().enumerate() {
        *byte = (address / 2) as u8;
    }
    let Some(row) = Row::new(PAGE_16, (0, 1200), 0, 1, 255, false) else {
        panic!("no row");
    };
    let mut pixels = [0; 1200];
    row.read(&vram, &mut pixels);
    for (index, &pixel) in pixels.iter().enumerate() {
        assert_eq!(pixel, ((index + 510) % 512 % 256 * 0x101) as u16, "{index}");
    }
    // A short buffer takes the pixels on the left.
    let mut short = [0; 3];
    row.read(&vram, &mut short);
    assert_eq!(short, pixels[..3]);
}

#[test]
fn a_row_can_start_in_the_other_half_of_the_page() {
    let half = PAGE / 2;
    let vram = memory(&[(PAGE, &[0x21]), (PAGE + half, &[0x43]), (0, &[0x65])]);
    // Unit 8000h is the second half, and the addresses wrap at the page.
    for (address, expected) in [(0, [1, 3]), (0x8000, [3, 1])] {
        for carry in [false, true] {
            let what = (View::Page(1), Format::Four);
            let row = Row::new(what, (0, 1), 0, 1, address, carry).expect("a row");
            let shown = [false, true].map(|second| {
                let mut pixel = [0xdead];
                row.in_half(second).read(&vram, &mut pixel);
                pixel[0]
            });
            assert_eq!(shown, expected);
        }
    }
}

#[test]
fn only_page_0_of_a_one_layer_row_has_another_half() {
    let mut blocks = Vec::new();
    let half = PAGE / 2;
    for (value, place) in (1..).zip([0, half, PAGE, PAGE + half]) {
        blocks.push((place, [value; 4]));
    }
    let blocks: Vec<_> = blocks.iter().map(|(at, bytes)| (*at, &bytes[..])).collect();
    let vram = memory(&blocks);
    // Rows that start at the first and at the second half.
    for (address, expected) in [(0, [[1, 3], [2, 3]]), (0x8000, [[2, 4], [1, 4]])] {
        for (format, scale) in [(Format::Eight, 1), (Format::Sixteen, 0x101)] {
            let count = if format == Format::Eight { 8 } else { 4 };
            let row = Row::new((View::Whole, format), (0, count), 0, 1, address, true);
            let row = row.expect("a row");
            for (second, expected) in [false, true].into_iter().zip(expected) {
                let mut pixels = [0; 8];
                let pixels = &mut pixels[..count as usize];
                row.in_half(second).read(&vram, pixels);
                let (first, last) = pixels.split_at(count as usize / 2);
                assert!(first.iter().all(|&pixel| pixel == expected[0] * scale));
                assert!(last.iter().all(|&pixel| pixel == expected[1] * scale));
            }
        }
    }
}
