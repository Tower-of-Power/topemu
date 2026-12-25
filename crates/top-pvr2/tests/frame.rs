// SPDX-License-Identifier: MPL-2.0
//! The frame buffer write after §3.4.9 to §3.4.11 and §8.4.2 of the system
//! architecture document.

use top_pvr2::frame::{render, write_tile};
use top_pvr2::scene::{Registers, Snapshot};
use top_pvr2::shade::Accumulators;
use top_pvr2_format::region::RegionControl;
use top_pvr2_format::texture::{SIZE, view32_to_view64};

/// Alpha, red, green, blue of the test pixel.
const COLOUR: [u8; 4] = [0x7F, 0xFC, 0x86, 0x4A];
const TEXTURE: u32 = 1 << 24;

/// A window without limits and lines of 64 bytes.
fn registers(control: u32) -> Registers {
    Registers {
        write_control: control,
        write_stride: 8,
        write_start: [TEXTURE, TEXTURE | 0x1000],
        clip_x: 0x07FF_0000,
        clip_y: 0x03FF_0000,
        ..Registers::default()
    }
}

/// The start of the memory after a tile of one colour at the origin.
fn stored(registers: &Registers, colour: [u8; 4]) -> Vec<u8> {
    let mut memory = vec![0x55; SIZE as usize];
    let buffers = vec![[colour, [0; 4]]; 1024];
    write_tile(registers, RegionControl(0), &buffers, &mut memory);
    memory
}

#[test]
fn pixel_formats() {
    // K is 0x92, the alpha threshold 0x80.
    let extra = 0x0080_9200;
    let cases: [(u32, &[u8]); 7] = [
        (0, &0xFE09_u16.to_le_bytes()),
        (1, &0xFC29_u16.to_le_bytes()),
        (2, &0x7F84_u16.to_le_bytes()),
        (3, &0x7E09_u16.to_le_bytes()),
        (4, &[0x4A, 0x86, 0xFC]),
        (5, &[0x4A, 0x86, 0xFC, 0x92]),
        (6, &[0x4A, 0x86, 0xFC, 0x7F]),
    ];
    for (format, bytes) in cases {
        let memory = stored(&registers(extra | format), COLOUR);
        assert_eq!(&memory[..bytes.len()], bytes, "{format}");
        assert_eq!(&memory[bytes.len()..2 * bytes.len()], bytes, "{format}");
    }
    // At the threshold the pixel is opaque.
    let memory = stored(&registers(extra | 3), [0x80, 0, 0, 0]);
    assert_eq!(memory[..2], [0x00, 0x80]);
    // The reserved format.
    assert!(
        stored(&registers(7), COLOUR)
            .iter()
            .all(|&byte| byte == 0x55)
    );
}

/// Pixels that differ from the fill, as columns and rows of 16-bit pixels.
fn touched(memory: &[u8], start: usize) -> Vec<(usize, usize)> {
    let end = start + 32 * 64;
    (start..end)
        .step_by(2)
        .filter(|&place| memory[place] != 0x55)
        .map(|place| ((place - start) % 64 / 2, (place - start) / 64))
        .collect()
}

#[test]
fn clip_window() {
    let window = Registers {
        clip_x: 4 << 16 | 3,
        clip_y: 7 << 16 | 6,
        ..registers(1)
    };
    let memory = stored(&window, COLOUR);
    assert_eq!(touched(&memory, 0), [(3, 6), (4, 6), (3, 7), (4, 7)]);
}

/// A tile of one colour, as 16-bit pixels in rows of 32.
fn words(control: u32, colour: [u8; 4]) -> Vec<u16> {
    let memory = stored(&registers(control), colour);
    let pairs = memory[..32 * 64].chunks_exact(2);
    pairs
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect()
}

#[test]
fn dithering_keeps_the_mean_of_a_colour() {
    const DITHER: u32 = 1 << 3;
    // Formats 555, 565, 4444 and 1555: shifts and widths of red, green, blue.
    let formats = [
        [(10, 5), (5, 5), (0, 5)],
        [(11, 5), (5, 6), (0, 5)],
        [(8, 4), (4, 4), (0, 4)],
        [(10, 5), (5, 5), (0, 5)],
    ];
    for (format, components) in (0..).zip(formats) {
        for level in 0..=255_u8 {
            let plain = words(format, [0x60, level, level, level]);
            let mixed = words(DITHER | format, [0x60, level, level, level]);
            // The pattern repeats after four pixels both ways, and alpha is not
            // part of it.
            let alpha = [0x8000, 0, 0xF000, 0x8000][format as usize];
            for (place, word) in mixed.iter().enumerate() {
                assert_eq!(*word, mixed[place / 32 % 4 * 32 + place % 4]);
                assert_eq!(word & alpha, plain[place] & alpha, "{format}");
            }
            for (shift, width) in components {
                let part = |word: u16| u32::from(word >> shift & ((1 << width) - 1));
                let step = 1_u32 << (8 - width);
                let sum: u32 = (0..16).map(|n| part(mixed[n / 4 * 32 + n % 4])).sum();
                // The top step has nothing above it.
                let wanted = u32::from(level).min(256 - step) * 16 / step;
                assert_eq!(sum, wanted, "format {format}, level {level}, bit {shift}");
            }
        }
    }
    // 24 bits lose nothing, so the bit does nothing.
    for format in 4..=6 {
        assert_eq!(words(DITHER | format, COLOUR), words(format, COLOUR));
    }
}

#[test]
fn a_half_step_becomes_a_checkerboard() {
    let mixed = words(1 << 3 | 1, [0xFF, 0xBC, 0, 0]);
    let up: Vec<bool> = mixed[..8].iter().map(|word| word >> 11 == 0x18).collect();
    assert_eq!(up, [false, true, false, true, false, true, false, true]);
    let next: Vec<bool> = mixed[32..36]
        .iter()
        .map(|word| word >> 11 == 0x18)
        .collect();
    assert_eq!(next, [true, false, true, false]);
}

#[test]
fn half_width_and_second_field() {
    let mut buffers = vec![Accumulators::default(); 1024];
    // Columns 0 and 1 of row 0 are red 0xFF and 0x81.
    buffers[0][0] = [0, 0xFF, 0, 0];
    buffers[1][0] = [0, 0x81, 0, 0];
    let mut memory = vec![0x55; SIZE as usize];
    let scaled = Registers {
        scaler: 1 << 16,
        ..registers(6)
    };
    // Tile 1 starts at column 16.
    write_tile(&scaled, RegionControl(1 << 2), &buffers, &mut memory);
    assert_eq!(
        memory[60..72],
        [0x55, 0x55, 0x55, 0x55, 0, 0, 0xC0, 0, 0, 0, 0, 0]
    );

    // Field 2 goes to the second address only with interlace switched on.
    for (scaler, start) in [(1 << 18, 0), (1 << 17, 0), (3 << 17, 0x1000)] {
        let field = Registers {
            scaler,
            ..registers(1)
        };
        let memory = stored(&field, COLOUR);
        assert_eq!(touched(&memory, start).len(), 1024, "{scaler:X}");
        assert!(touched(&memory, 0x1000 - start).is_empty());
    }
}

#[test]
fn a_render_to_the_display_path() {
    const REGIONS: u32 = 0x10_0000;
    const FRAME: u32 = 0x20_0000;
    let mut memory = vec![0; SIZE as usize];
    let mut put = |address: u32, words: &[u32]| {
        for (address, word) in (address..).step_by(4).zip(words) {
            let place = view32_to_view64(address) as usize;
            memory[place..place + 4].copy_from_slice(&word.to_le_bytes());
        }
    };
    let number = f32::to_bits;
    // A green background, then an orange strip of one triangle at address 0x40.
    let vertex = |x: f32, y: f32, colour: u32| [number(x), number(y), number(0.5), colour];
    let polygon = |isp: u32, corners: [(f32, f32); 3], colour: u32| {
        let mut words = vec![isp, 1 << 29 | 2 << 22, 0];
        for (x, y) in corners {
            words.extend(vertex(x, y, colour));
        }
        words
    };
    put(
        0,
        &polygon(0, [(0.0, 0.0), (64.0, 0.0), (0.0, 64.0)], 0x0000_FF00),
    );
    // Drawn always. It covers the right one of the two tiles.
    let corners = [(32.0, 0.0), (128.0, 0.0), (32.0, 96.0)];
    put(0x40, &polygon(7 << 29, corners, 0x00FF_8000));
    put(0x1000, &[0x4000_0000 | 1 << 21 | 0x10, 0xF000_0000]);
    let empty = 1 << 31;
    put(REGIONS, &[0, empty, empty, empty, empty]);
    put(REGIONS + 20, &[empty | 1 << 2, 0x1000, empty, empty, empty]);
    let snapshot = Snapshot {
        memory: &memory,
        palette: &[0; 1024],
        fog_table: &[0; 128],
        registers: Registers {
            region_base: REGIONS,
            background_tag: 1 << 24,
            write_start: [FRAME, 0],
            write_stride: 32,
            ..registers(5)
        },
    };
    let mut output = memory.clone();
    render(&snapshot, &mut output);
    let pixel = |x: u32, y: u32| {
        let place = view32_to_view64(FRAME + 256 * y + 4 * x) as usize;
        u32::from_le_bytes([
            output[place],
            output[place + 1],
            output[place + 2],
            output[place + 3],
        ])
    };
    assert_eq!([(0, 0), (31, 31)].map(|(x, y)| pixel(x, y)), [0xFF00; 2]);
    assert_eq!(
        [(32, 0), (63, 31)].map(|(x, y)| pixel(x, y)),
        [0xFF_8000; 2]
    );
    // Nothing below the tiles.
    assert_eq!(pixel(0, 32), 0);
}
