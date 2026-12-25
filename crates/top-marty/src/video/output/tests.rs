// SPDX-License-Identifier: MPL-2.0
use alloc::boxed::Box;
use alloc::vec;

use super::*;

const PALETTES: [u8; 4] = [0x00, 0x20, 0x10, 0x30];
const PAGE: usize = VRAM_SIZE / 2;

fn control(output: &mut Output, register: u8, value: u8) {
    output.write(0x0448, register);
    output.write(0x044a, value);
}

fn components(output: &Output) -> [u8; 3] {
    [0xfd92, 0xfd94, 0xfd96].map(|port| output.read(port))
}

fn set_colour(output: &mut Output, palette: u8, colour: u8, value: [u8; 3]) {
    let front = output.registers[1] & 1;
    control(output, 1, palette | front);
    output.write(0xfd90, colour);
    for (port, component) in [0xfd92, 0xfd94, 0xfd96].into_iter().zip(value) {
        output.write(port, component);
    }
}

/// Both layers shown, with the formats in register 0.
fn showing(formats: u8) -> Output {
    let mut output = Output::default();
    control(&mut output, 0, formats);
    output.write(0xfda0, 0x0f);
    output
}

fn memory(blocks: &[(usize, &[u8])]) -> Box<[u8; VRAM_SIZE]> {
    let mut vram: Box<[u8; VRAM_SIZE]> = vec![0; VRAM_SIZE].try_into().expect("the size");
    for &(start, bytes) in blocks {
        vram[start..start + bytes.len()].copy_from_slice(bytes);
    }
    vram
}

/// A row for each layer that is on, on clocks 10 to 10 + `clocks`.
fn rows(output: &Output, clocks: u32, zoom: u32) -> [Option<Row>; 2] {
    [0, 1].map(|layer| Row::new(output.layer(layer)?, (10, 10 + clocks), 10, zoom, 0, true))
}

#[test]
fn registers_read_back() {
    let mut output = Output::default();
    for index in 0..4 {
        control(&mut output, index, 0xa0 | index);
    }
    for index in 0..4 {
        output.write(0x0448, 0xfc | index);
        assert_eq!(output.read(0x0448), index);
        assert_eq!(output.read(0x044a), 0xa0 | index);
    }
    assert_eq!(output.read(0xfda0), 0xff);
}

#[test]
fn the_formats_do_not_depend_on_the_enable_port() {
    use crate::video::layer::Format::{Eight, Four, Sixteen};
    let mut output = Output::default();
    for (value, formats) in [
        (0x1d, [Some(Four), Some(Sixteen)]),
        (0x17, [Some(Sixteen), Some(Four)]),
        (0x1a, [None, None]),
        (0x0a, [Some(Eight), None]),
        (0x0f, [Some(Sixteen), None]),
        (0x05, [None, None]),
    ] {
        control(&mut output, 0, value);
        for enable in [0x00, 0x0f] {
            output.write(0xfda0, enable);
            assert_eq!(output.formats(), formats, "{value:02x}");
        }
    }
}

// `single-source (Geartowns)`, U-4751.
#[test]
fn the_enable_port_reads_back_through_the_switch() {
    let mut output = Output::default();
    output.write(0xfda0, 0xf6);
    assert_eq!((output.read(0xfda2), output.read(0xfda4)), (0xff, 0x00));
    for (value, on) in [(0xff, true), (0xfe, false), (0x01, true)] {
        output.write(0xfda4, value);
        assert_eq!(output.readback(), on);
        assert_eq!(output.read(0xfda4), u8::from(on));
        assert_eq!(output.read(0xfda2), if on { 0x06 } else { 0xff });
        assert_eq!(output.read(0xfda0), 0xff);
    }
    // Port `FDA2h` takes no write.
    let before = output;
    output.write(0xfda2, 0x09);
    assert_eq!(output, before);
}

#[test]
fn a_write_reaches_the_selected_palette() {
    let mut output = Output::default();
    for (number, palette) in (1..).zip([0x00, 0x20, 0x10]) {
        set_colour(&mut output, palette, 0x25, [number * 0x11, 0x5a, 0xff]);
    }
    let expected = [
        [0x10, 0x50, 0xf0],
        [0x20, 0x50, 0xf0],
        [0x33, 0x5a, 0xff],
        [0x33, 0x5a, 0xff],
    ];
    for (palette, expected) in PALETTES.into_iter().zip(expected) {
        control(&mut output, 1, palette);
        assert_eq!(components(&output), expected);
        // The palettes of 16 ignore the high half of the colour number.
        output.write(0xfd90, 0x05);
        let same = components(&output) == expected;
        assert_eq!(same, palette & 0x10 == 0);
        output.write(0xfd90, 0x25);
        assert_eq!(output.read(0xfd90), 0x25);
    }
}

#[test]
fn the_digital_palette_reports_a_write_once() {
    let mut output = Output::default();
    assert!(!output.take_digital_written());
    for port in 0xfd98..=0xfd9f {
        output.write(port, port as u8);
        assert_eq!(output.read(port), port as u8 & 0x0f);
    }
    assert!(output.take_digital_written());
    assert!(!output.take_digital_written());
}

#[test]
fn register_0_and_the_enable_port_select_the_layers() {
    let page = |layer, format| Some((View::Page(layer), format));
    let whole = |format| Some((View::Whole, format));
    for (register, expected) in [
        (0x15, [page(0, Format::Four), page(1, Format::Four)]),
        (0x1d, [page(0, Format::Four), page(1, Format::Sixteen)]),
        (0x17, [page(0, Format::Sixteen), page(1, Format::Four)]),
        (0x18, [None, None]),
        (0x0a, [whole(Format::Eight), None]),
        (0x0f, [whole(Format::Sixteen), None]),
        (0x05, [None, None]),
    ] {
        let mut output = showing(register);
        for enable in 0..16 {
            output.write(0xfda0, enable);
            let on = [enable & 0x0c != 0, enable & 0x03 != 0];
            for layer in 0..2 {
                let expected = expected[layer].filter(|_| on[layer]);
                assert_eq!(output.layer(layer), expected, "{register:02x} {enable:x}");
            }
        }
    }
}

#[test]
fn narrow_colours_repeat_their_upper_bits() {
    let mut output = showing(0x15);
    set_colour(&mut output, 0x20, 3, [0x10, 0x80, 0xf0]);
    assert_eq!(output.colour(1, Format::Four, 3), 0x0088_ff11);
    set_colour(&mut output, 0x10, 200, [0x01, 0x82, 0xf3]);
    assert_eq!(output.colour(0, Format::Eight, 200), 0x0082_f301);
    // Green, red and blue from the top; the transparent bit is no colour.
    let direct = |pixel| output.colour(0, Format::Sixteen, pixel);
    assert_eq!(direct(0x7c00), 0x0000_ff00);
    assert_eq!(direct(0x83e0), 0x00ff_0000);
    assert_eq!(direct(0x0011), 0x0000_008c);
}

#[test]
fn priority_and_transparency_of_every_pair_of_formats() {
    // Pixel 0 is transparent and pixel 1 is not, in both layers.
    let four: &[u8] = &[0x10];
    let direct: &[u8] = &[0x1f, 0x80, 0xe0, 0x03];
    for (formats, blocks, colours) in [
        (
            0x15,
            [four, four],
            [[0x0000_0011, 0x0000_0022], [0x0000_0033, 0x0000_0044]],
        ),
        (
            0x1d,
            [four, direct],
            [[0x0000_0011, 0x0000_0022], [0x0000_00ff, 0x00ff_0000]],
        ),
        (
            0x17,
            [direct, four],
            [[0x0000_00ff, 0x00ff_0000], [0x0000_0033, 0x0000_0044]],
        ),
        (0x1f, [direct, direct], [[0x0000_00ff, 0x00ff_0000]; 2]),
    ] {
        let vram = memory(&[(0, blocks[0]), (PAGE, blocks[1])]);
        for front in 0..2 {
            let mut output = showing(formats);
            for (palette, first) in [(0x00, 0x10), (0x20, 0x30)] {
                set_colour(&mut output, palette, 0, [first, 0, 0]);
                set_colour(&mut output, palette, 1, [first + 0x10, 0, 0]);
            }
            control(&mut output, 1, front);
            let front = usize::from(front);
            let compose = |rows: [Option<Row>; 2]| {
                let mut line = [1; 4];
                output.compose(&vram, &rows, 9, &mut line);
                line
            };
            let [first, second] = rows(&output, 2, 1);
            let (behind, ahead) = (colours[front ^ 1], colours[front]);
            assert_eq!(compose([first, second]), [0, behind[0], ahead[1], 0]);
            // The layer behind is opaque, the one in front is not.
            let mut only = [first, second];
            only[front] = None;
            assert_eq!(compose(only), [0, behind[0], behind[1], 0]);
            let mut only = [first, second];
            only[front ^ 1] = None;
            assert_eq!(compose(only), [0, 0, ahead[1], 0]);
        }
    }
}

#[test]
fn a_one_layer_mode_is_opaque() {
    let vram = memory(&[(0, &[0, 7, 0x1f, 0x80])]);
    let mut output = showing(0x0a);
    set_colour(&mut output, 0x10, 0, [9, 8, 7]);
    set_colour(&mut output, 0x10, 7, [1, 2, 3]);
    let mut line = [0; 2];
    for front in 0..2 {
        control(&mut output, 1, front);
        output.compose(&vram, &rows(&output, 2, 1), 10, &mut line);
        assert_eq!(line, [0x0008_0709, 0x0002_0301]);
    }
    control(&mut output, 0, 0x0f);
    output.compose(&vram, &rows(&output, 2, 1), 10, &mut line);
    assert_eq!(line, [0x00c6_0800, 0x0000_00ff]);
}

#[test]
fn a_line_is_the_same_in_parts() {
    let mut vram = memory(&[]);
    for (address, byte) in vram.iter_mut().enumerate() {
        *byte = ((address * 7) >> 3) as u8;
    }
    let mut output = showing(0x1d);
    for colour in 0..16 {
        set_colour(
            &mut output,
            0x00,
            colour,
            [colour << 4, 0x30, 0xf0 - (colour << 4)],
        );
    }
    for zoom in [1, 2, 3, 16] {
        let rows = rows(&output, 1500, zoom);
        let mut whole = [0; 1600];
        output.compose(&vram, &rows, 0, &mut whole);
        // Each clock shows the pixel that the zoom gives it.
        let pixel =
            |clock: usize| vram[clock / zoom as usize / 2] >> (clock / zoom as usize % 2 * 4);
        for clock in [0, 1, 255, 256, 257, 1024, 1499] {
            let index = u16::from(pixel(clock) & 0x0f);
            if index != 0 {
                control(&mut output, 1, 0);
                let mut only = [0];
                output.compose(&vram, &[rows[0], None], 10 + clock as u32, &mut only);
                assert_eq!(
                    only[0],
                    output.colour(0, Format::Four, index),
                    "{zoom} {clock}"
                );
            }
        }
        for size in [1, 7, 640] {
            let mut parts = [0; 1600];
            for (part, colours) in parts.chunks_mut(size).enumerate() {
                output.compose(&vram, &rows, (part * size) as u32, colours);
            }
            assert_eq!(parts, whole, "{zoom} {size}");
        }
    }
}

#[test]
fn each_clock_shows_the_pixel_of_the_fetch_start() {
    let mut vram = memory(&[]);
    for (number, pixel) in (0..=u16::MAX).zip(vram.chunks_exact_mut(2)) {
        pixel.copy_from_slice(&(number & 0x7fff).to_le_bytes());
    }
    let output = showing(0x0f);
    for zoom in [1, 2, 3, 7, 16] {
        // The fetch starts before the window, and inside a pixel.
        for origin in [40, 45, 49, 50] {
            let row = Row::new(
                (View::Page(0), Format::Sixteen),
                (50, 900),
                origin,
                zoom,
                0,
                true,
            );
            for from in [0, 48, 51, 57, 640] {
                let mut line = [1; 700];
                output.compose(&vram, &[row, None], from, &mut line);
                for (clock, &shown) in (from..).zip(&line) {
                    let expected = if (50..900).contains(&clock) {
                        let pixel = (clock - origin) / zoom;
                        output.colour(0, Format::Sixteen, pixel as u16)
                    } else {
                        0
                    };
                    assert_eq!(shown, expected, "{zoom} {origin} {from} {clock}");
                }
            }
        }
    }
}

#[test]
fn a_row_at_the_last_clocks_stays_in_bounds() {
    let vram = memory(&[(0, &[0xff, 0x03])]);
    let output = showing(0x0f);
    let last = u32::MAX - 1;
    let row = Row::new(
        (View::Whole, Format::Sixteen),
        (last, u32::MAX),
        last,
        2,
        0,
        true,
    );
    let mut line = [0];
    output.compose(&vram, &[row, None], last, &mut line);
    assert_eq!(line, [0x00ff_00ff]);
}

#[test]
fn state_validation() {
    let good = Output::default();
    assert!(good.validate().is_ok());
    assert!(Output { index: 4, ..good }.validate().is_err());
    let digital = [0x10; 8];
    assert!(Output { digital, ..good }.validate().is_err());
    let mut sixteen = good.sixteen;
    sixteen[1][15][2] = 0x01;
    assert!(Output { sixteen, ..good }.validate().is_err());
}
