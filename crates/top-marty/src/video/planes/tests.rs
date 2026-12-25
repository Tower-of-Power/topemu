// SPDX-License-Identifier: MPL-2.0
use top_state::{MemClass, MemId};

use super::*;
use crate::clock::{FIELD, MICROSECOND};
use crate::map::{Region, Switches, decode};
use crate::port::{self, Device};
use crate::video::layer::{Format, VRAM_SIZE, View};
use crate::video::output::Output;

fn memory() -> MemBlock {
    let id = MemId {
        path: [0; 4],
        key: 1,
    };
    MemBlock::new(id, MemClass::Volatile, VRAM_SIZE)
}

/// Pixels of page 0 from byte `start` on, as layer 0 reads them.
fn pixels(vram: &MemBlock, start: u32) -> [u16; 16] {
    let mut pixels = [0; 16];
    let bytes = vram.bytes().try_into().expect("the size");
    crate::video::layer::fetch(bytes, View::Page(0), Format::Four, start, 0, &mut pixels);
    pixels
}

#[test]
fn a_write_changes_only_its_planes() {
    let old: [u8; 8] = [0x10, 0x32, 0x54, 0x76, 0x98, 0xba, 0xdc, 0xfe];
    let value: u16 = 0b0011_0101_1100_1010;
    for planes in 0..16 {
        let mut vram = memory();
        assert!(vram.fill(0, VRAM_SIZE, 0xa5));
        assert!(vram.write(0x40, &old));
        let before = pixels(&vram, 0x40);
        let mut view = Planes::default();
        view.write_register(1, 0xf0 | planes);
        view.write(&mut vram, 0x10, value, true);
        let planes = u16::from(planes);
        for (pixel, (old, new)) in before.into_iter().zip(pixels(&vram, 0x40)).enumerate() {
            // The low byte has the first eight pixels, from bit 7 down.
            let bit = value >> (pixel / 8 * 8 + 7 - pixel % 8) & 1;
            assert_eq!(new, (old & !planes) | (bit * planes), "{planes:x} {pixel}");
        }
        let other =
            |range: core::ops::Range<usize>| vram.bytes()[range].iter().all(|&byte| byte == 0xa5);
        assert!(other(0..0x40) && other(0x48..VRAM_SIZE));
    }
}

#[test]
fn a_byte_write_changes_eight_pixels() {
    let mut vram = memory();
    let mut view = Planes::default();
    view.write_register(1, 0x04);
    view.write(&mut vram, 0x7fff, 0xff81, false);
    assert_eq!(vram.bytes()[0x1_fffc..0x2_0000], [0x04, 0, 0, 0x40]);
    assert_eq!(vram.bytes().iter().filter(|&&byte| byte != 0).count(), 2);
}

#[test]
fn a_read_gives_the_selected_plane() {
    let mut vram = memory();
    let shown: [u8; 8] = [0x10, 0x32, 0x54, 0x76, 0x98, 0xba, 0xdc, 0xfe];
    assert!(vram.write(0x40, &shown));
    let mut view = Planes::default();
    // Pixel n has colour n, so a plane shows one bit of the numbers 0 to 15.
    for (plane, expected) in (0..).zip([0x5555, 0x3333, 0x0f0f, 0xff00]) {
        view.write_register(1, plane << 6 | 0x05);
        assert_eq!(view.read(&vram, 0x10, true), expected, "{plane}");
        assert_eq!(view.read(&vram, 0x10, false), expected & 0xff);
        assert_eq!(view.read(&vram, 0x11, false), expected >> 8);
    }
}

#[test]
fn the_window_reaches_either_half_of_page_0() {
    let mut vram = memory();
    let mut view = Planes::default();
    for (value, place) in [(0xef, 0x1230), (0x10, 0x2_1230)] {
        view.write_register(3, value);
        view.write(&mut vram, 0x48c, 0x80, false);
        assert_eq!(vram.bytes()[place], 0x0f);
        assert_eq!(view.read(&vram, 0x48c, false), 0x80);
        assert!(vram.fill(place, 1, 0));
        assert!(vram.bytes().iter().all(|&byte| byte == 0));
    }
}

#[test]
fn both_places_of_a_register_have_one_offset() {
    let time = 3 * FIELD + 1000 * MICROSECOND;
    // The state is the same because the owner passes on this offset alone.
    for offset in 0..8_u16 {
        let address = 0xc_ff80 + u32::from(offset);
        let location = decode(address, Switches::POWER_ON);
        assert_eq!(location.region, Region::TextRegisters);
        let port = 0xff80 + offset;
        assert_eq!(port::decode(port), Device::TextRegisters);
        assert_eq!(location.offset, u32::from(port::text_register(port)));
    }
    let mut view = Planes::default();
    for (offset, expected) in (0..).zip([0xff, 0xc5, 0xff, 0x10, 0x00, 0xff, 0x90, 0xff]) {
        view.write_register(offset, 0xd5);
        view.write_register(1, 0xc5);
        assert_eq!(
            view.read_register(offset, time, false),
            expected,
            "{offset}"
        );
    }
    assert_eq!((view.shown, view.shown_half), (0x05, true));
}

// `single-source (Geartowns)`, U-4751.
#[test]
fn the_display_register_reads_back() {
    let mut view = Planes::default();
    for (value, back) in [
        (0x00, 0x40),
        (0x01, 0x41),
        (0x02, 0x42),
        (0x04, 0x44),
        (0x20, 0x60),
        (0x10, 0x50),
        // The other bits are not kept.
        (0xc8, 0x40),
        (0xff, 0x77),
    ] {
        view.write_register(2, value);
        assert_eq!(view.read_register(8, 0, true), back, "{value:02x}");
        assert_eq!(view.read_register(8, 0, false), 0xff);
    }
    // The switch changes no other register, and `CFF88h` takes no write.
    let before = view;
    view.write_register(8, 0);
    assert_eq!(view, before);
    for offset in (0..0x80).filter(|&offset| offset != 8) {
        let read = |readback| view.read_register(offset, 0, readback);
        assert_eq!(read(true), read(false), "{offset:x}");
    }
}

#[test]
fn the_status_follows_the_television_field() {
    let view = Planes::default();
    let status = |time| view.read_register(6, time, false);
    // Vertical sync takes three lines, and each line begins with its sync.
    assert_eq!(status(4 * FIELD), 0x14);
    assert_eq!(status(4 * FIELD + 10 * MICROSECOND), 0x94);
    assert_eq!(status(4 * FIELD + 185 * MICROSECOND), 0x94);
    assert_eq!(status(4 * FIELD + 192 * MICROSECOND), 0x10);
    assert_eq!(status(4 * FIELD + 200 * MICROSECOND), 0x90);
}

#[test]
fn layer_0_hides_planes_and_shows_either_half() {
    let mut vram = memory();
    assert!(vram.write(0, &[0x21, 0x43, 0x65, 0x87]));
    assert!(vram.write(HALF, &[0xed, 0xcb, 0xa9, 0x0f]));
    let row = |format, view| Row::new((view, format), (0, 4), 0, 1, 0, true).expect("a row");
    let read = |planes: &Planes, row| {
        let mut pixels = [0; 4];
        let bytes = vram.bytes().try_into().expect("the size");
        planes.show(row).read(bytes, &mut pixels);
        pixels
    };
    let four = row(Format::Four, View::Page(0));
    let mut planes = Planes::default();
    assert_eq!(read(&planes, four), [1, 2, 3, 4]);
    for (value, expected) in [
        (0x67, [1, 2, 3, 4]),
        (0x02, [0, 2, 2, 0]),
        (0x77, [0xd, 0xe, 0xb, 0xc]),
        // Bit 3 is no plane; bit 5 is the last one.
        (0x18, [0, 0, 0, 0]),
        (0x30, [8, 8, 8, 8]),
    ] {
        planes.write_register(2, value);
        assert_eq!(read(&planes, four), expected, "{value:02x}");
    }
    // The planes belong to pixels of 16 colours only.
    planes.write_register(2, 0);
    assert_eq!(
        read(&planes, row(Format::Eight, View::Whole)),
        [0x21, 0x43, 0x65, 0x87]
    );
    assert_eq!(
        read(&planes, row(Format::Sixteen, View::Page(0)))[..2],
        [0x4321, 0x8765]
    );
}

#[test]
fn the_last_word_of_the_window_ends_its_half() {
    for (page, end) in [(0x00, HALF), (0x10, 2 * HALF)] {
        let mut vram = memory();
        let mut view = Planes::default();
        view.write_register(3, page);
        view.write(&mut vram, 0x7ffe, 0x0180, true);
        assert_eq!(vram.bytes()[end - 8..end], [0x0f, 0, 0, 0, 0, 0, 0, 0xf0]);
        assert_eq!(vram.bytes().iter().filter(|&&byte| byte != 0).count(), 2);
        assert_eq!(view.read(&vram, 0x7ffe, true), 0x0180);
    }
}

#[test]
fn a_hidden_pixel_is_transparent_in_front_only() {
    let mut vram = memory();
    // Layer 0 has two pixels of colour 1. Layer 1 has colours 2 and 0.
    assert!(vram.write(0, &[0x11]));
    assert!(vram.write(2 * HALF, &[0x02]));
    let mut output = Output::default();
    let mut control = |register, value| {
        output.write(0x0448, register);
        output.write(0x044a, value);
    };
    control(0, 0x15);
    // Colour 0 of layer 0 is blue, and colour 2 of layer 1 is green.
    control(1, 0x00);
    output.write(0xfd92, 0xf0);
    output.write(0x044a, 0x20);
    output.write(0xfd90, 2);
    output.write(0xfd96, 0xf0);
    let row = |page| Row::new((View::Page(page), Format::Four), (0, 2), 0, 1, 0, true);
    let mut planes = Planes::default();
    planes.write_register(2, 0x26);
    let rows = [row(0).map(|row| planes.show(row)), row(1)];
    let (blue, green) = (0x0000_00ff, 0x0000_ff00);
    // Bit 0 of register 1 is the layer in front.
    for (front, expected) in [(0, [green, 0]), (1, [green, blue])] {
        output.write(0x044a, front);
        let mut line = [1; 2];
        output.compose(
            vram.bytes().try_into().expect("the size"),
            &rows,
            0,
            &mut line,
        );
        assert_eq!(line, expected, "{front}");
    }
}

#[test]
fn a_row_of_the_other_half_wraps_and_cuts_like_any() {
    let mut vram = memory();
    for at in 0..VRAM_SIZE {
        assert!(vram.set(at, (at ^ at >> 7 ^ at >> 15) as u8));
    }
    let bytes: &[u8; VRAM_SIZE] = vram.bytes().try_into().expect("the size");
    let mut planes = Planes::default();
    planes.write_register(2, 0x37);
    for (view, format) in [
        (View::Page(0), Format::Four),
        (View::Page(0), Format::Sixteen),
        (View::Whole, Format::Eight),
        (View::Whole, Format::Sixteen),
    ] {
        // Two units before the end of page 0, of its first half and of a block.
        // A unit is four bytes of page 0 in either view.
        let units = 2 * HALF as u32 / 4;
        for (address, carry) in [
            (units - 2, true),
            (units / 2 - 2, true),
            (units - 2, false),
            (510, false),
        ] {
            let row = Row::new((view, format), (0, 64), 0, 1, address, carry).expect("a row");
            let shown = planes.show(row);
            let mut whole = [0; 64];
            shown.read(bytes, &mut whole);
            // The same row of a memory with the halves of page 0 exchanged.
            let mut other = memory();
            assert!(other.write(0, &bytes[HALF..2 * HALF]));
            assert!(other.write(HALF, &bytes[..HALF]));
            assert!(other.write(2 * HALF, &bytes[2 * HALF..]));
            let mut expected = [0; 64];
            row.read(other.bytes().try_into().expect("the size"), &mut expected);
            assert_eq!(whole, expected, "{view:?} {format:?} {address:x} {carry}");
            for cut in [1, 7, 16, 33] {
                let mut part = [0; 64];
                let row = shown.cut(cut, 64).expect("a part");
                row.read(bytes, &mut part);
                assert_eq!(part[..64 - cut as usize], whole[cut as usize..]);
            }
        }
    }
}

#[test]
fn a_processor_reset_keeps_the_picture() {
    let mut view = Planes::default();
    for offset in 1..4 {
        view.write_register(offset, 0x51);
    }
    view.processor_reset();
    assert_eq!((view.access, view.half), (0x0f, false));
    assert_eq!((view.shown, view.shown_half), (0x01, true));
}

#[test]
fn only_four_planes_are_valid() {
    let mut view = Planes::default();
    for value in 0..=0xff {
        for offset in 0..8 {
            view.write_register(offset, value);
        }
        assert_eq!(view.validate(), Ok(()));
    }
    view.shown = 0x10;
    assert!(view.validate().is_err());
}
