// SPDX-License-Identifier: MPL-2.0
use alloc::boxed::Box;
use alloc::vec;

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
