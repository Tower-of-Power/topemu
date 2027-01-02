// SPDX-License-Identifier: MPL-2.0
//! The frame buffer write after §3.4.9 to §3.4.11 and §8.4.2 of the system
//! architecture document.

use top_pvr2::frame::{render, write_tile, write_tile_with};
use top_pvr2::scene::{Registers, Snapshot};
use top_pvr2::shade::Accumulators;
use top_pvr2_format::VramGeometry;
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

/// Only the start that the render uses says whether it draws a texture.
#[test]
fn a_texture_is_known_by_the_start_in_use() {
    const FIELD: u32 = 1 << 17;
    const SECOND: u32 = 1 << 18;
    for (scaler, expected) in [
        (0, [true, false]),
        (FIELD, [true, false]),
        (SECOND, [true, false]),
        (FIELD | SECOND, [false, true]),
    ] {
        let texture = [[TEXTURE, 0], [0, TEXTURE]].map(|write_start| {
            let registers = Registers {
                write_start,
                scaler,
                ..registers(1)
            };
            registers.draws_texture()
        });
        assert_eq!(texture, expected, "{scaler:#x}");
    }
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
fn vertical_expansion_interpolates_after_horizontal_averaging() {
    // Fig. 3-31 and the x2 setting in §8.4.2. Zero coefficients would
    // black out a filtered picture. Expansion bypasses the filter.
    let regs = Registers {
        scaler: 1 << 16 | 0x0200,
        clip_y: 63 << 16 | 1,
        ..registers(6)
    };
    let mut buffers = vec![Accumulators::default(); 1024];
    for (n, line) in (0_u8..).zip(buffers.chunks_exact_mut(32)) {
        line[0][0] = [8 * n; 4];
        line[1][0] = [8 * n + 4; 4];
    }
    let mut memory = vec![0x55; SIZE as usize];
    write_tile(&regs, RegionControl(0), &buffers, &mut memory);
    let pixel = |y: usize| memory[64 * y];
    assert_eq!([0, 1, 2, 3].map(pixel), [0x55, 6, 10, 14]);
    assert_eq!([61, 62, 63, 64].map(pixel), [246, 250, 250, 0x55]);
}

#[test]
fn reduction_filters_before_interpolation_and_clips_at_the_destination() {
    // Fig. 3-33. Source positions 0, 1.5, 3, 4.5 ... with only the
    // outside lines weighted (one half each). A pulse on source line 2
    // contributes to filtered lines 1 and 3.
    let regs = Registers {
        scaler: 0x0600,
        y_coeff: 0x0080,
        write_stride: 16,
        clip_y: 2 << 16 | 1,
        ..registers(6)
    };
    let mut buffers = vec![Accumulators::default(); 1024];
    buffers[2 * 32][0] = [240, 160, 80, 40];
    let mut memory = vec![0x55; SIZE as usize];
    write_tile(&regs, RegionControl(0), &buffers, &mut memory);
    assert_eq!(&memory[..4], &[0x55; 4]);
    assert_eq!(&memory[128..132], &[10, 20, 40, 60]);
    assert_eq!(&memory[256..260], &[20, 40, 80, 120]);
    assert_eq!(&memory[384..388], &[0x55; 4]);
}

#[test]
fn type_b_filters_alternate_lines_into_separate_fields() {
    // Fig. 3-35 and the normal Y_COEFF example on p. 361. Each pulse
    // contributes 3/4 at its own edge and 1/4 one line away.
    let mut buffers = vec![Accumulators::default(); 1024];
    buffers[0][0] = [200; 4];
    buffers[31 * 32][0] = [120; 4];
    let mut memory = vec![0x55; SIZE as usize];
    for field in [0, 1] {
        let regs = Registers {
            scaler: field << 18 | 1 << 17 | 0x0800,
            y_coeff: 0x8040,
            write_stride: 16,
            ..registers(6)
        };
        write_tile(&regs, RegionControl(0), &buffers, &mut memory);
    }
    let field = |start: usize| [0, 1, 14, 15, 16].map(|y| memory[start + 128 * y]);
    assert_eq!(field(0), [150, 0, 0, 30, 0x55]);
    assert_eq!(field(0x1000), [50, 0, 0, 90, 0x55]);
}

#[test]
fn vertical_factors_count_only_whole_lines() {
    // One 32-line column. The smallest factor reaches the last possible
    // Y clip coordinate. A step larger than the column writes nothing.
    for (scaler, height) in [
        (1, 1024),
        (0x400, 32),
        (0x401, 31),
        (0x600, 21),
        (0xFFFF, 0),
    ] {
        let regs = Registers {
            scaler,
            y_coeff: 0x8040,
            ..registers(1)
        };
        let memory = stored(&regs, COLOUR);
        assert!(
            memory[..64 * height]
                .chunks_exact(64)
                .all(|row| row[0] == 0x29)
        );
        assert_eq!(memory[64 * height], 0x55, "step {scaler:X}");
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

/// The store written out for one pixel at a time, without vertical scaling. The
/// renderer stores a row at a time and has to write the same bytes, no more and
/// no fewer: the pages of a saved state follow the bytes that are written.
fn store_by_pixel(
    registers: &Registers,
    tile: [u32; 2],
    buffers: &[Accumulators],
    memory: &mut [u8],
    geometry: VramGeometry,
) {
    const PATTERN: [[u32; 4]; 4] = [[5, 13, 7, 15], [9, 1, 11, 3], [6, 14, 4, 12], [10, 2, 8, 0]];
    let bits = |word: u32, low: u32, width: u32| word >> low & ((1 << width) - 1);
    let inside = |at: u32, limits: u32, width: u32| {
        (bits(limits, 0, width)..=bits(limits, 16, width)).contains(&at)
    };
    let control = registers.write_control;
    let start = registers.write_start[usize::from(registers.scaler >> 17 & 3 == 3)];
    let wide = start >> 24 & 1 != 0;
    let half = registers.scaler >> 16 & 1;
    let width = 32 >> half;
    for (row, y) in (0..32_usize).zip(32 * tile[1]..) {
        for (column, x) in (0..width as usize).zip(tile[0] * width..) {
            if !inside(y, registers.clip_y, 10) || !inside(x, registers.clip_x, 11) {
                continue;
            }
            let source = 32 * row + (column << half);
            let colour = if half == 1 {
                let [left, right] = [buffers[source][0], buffers[source + 1][0]];
                [0, 1, 2, 3].map(|c| u32::midpoint(left[c].into(), right[c].into()))
            } else {
                buffers[source][0].map(u32::from)
            };
            let added = (control >> 3 & 1) * PATTERN[y as usize % 4][x as usize % 4];
            let high =
                |part: u32, width: u32| (part + (added >> (width - 4))).min(0xFF) >> (8 - width);
            let [alpha, red, green, blue] = colour;
            let fives = high(red, 5) << 10 | high(green, 5) << 5 | high(blue, 5);
            let full = red << 16 | green << 8 | blue;
            let constant = bits(control, 8, 8);
            let opaque = u32::from(alpha >= bits(control, 16, 8));
            let (word, bytes) = match control & 7 {
                0 => (constant >> 7 << 15 | fives, 2),
                1 => (high(red, 5) << 11 | high(green, 6) << 5 | high(blue, 5), 2),
                2 => {
                    let colours = high(red, 4) << 8 | high(green, 4) << 4 | high(blue, 4);
                    (alpha >> 4 << 12 | colours, 2)
                }
                3 => (opaque << 15 | fives, 2),
                4 => (full, 3),
                5 => (constant << 24 | full, 4),
                6 => (alpha << 24 | full, 4),
                _ => continue,
            };
            let offset = y * 8 * bits(registers.write_stride, 0, 9) + x * bytes;
            let address = (start & 0x00FF_FFFC) + offset;
            for (at, byte) in (address..address + bytes).zip(word.to_le_bytes()) {
                memory[geometry.place_fb_write(at, wide)] = byte;
            }
        }
    }
}

/// Tiles of random pixels and of the levels at which a component saturates.
fn noise(seed: u32) -> Vec<Accumulators> {
    let mut state = seed;
    let mut next = || {
        state = state.wrapping_mul(0x0019_660D).wrapping_add(0x3C6E_F35F);
        (state >> 16).to_le_bytes()[0]
    };
    let mut level = || match next() {
        low @ 0..=15 => low,
        high @ 16..=63 => 0xF0 | high,
        _ => next(),
    };
    (0..1024)
        .map(|_| [[0; 4], [0; 4]].map(|colour: [u8; 4]| colour.map(|_| level())))
        .collect()
}

#[test]
fn a_row_at_a_time_stores_what_a_pixel_at_a_time_does() {
    let tiles = [0x1234_5678, 0x0BAD_CAFE].map(noise);
    // First and last column, then row: all, parts of words, one row, one pixel
    // column, nothing, and limits outside the tile.
    let windows = [
        ([0, 0x7FF], [0, 0x3FF]),
        ([35, 50], [33, 62]),
        ([37, 42], [32, 32]),
        ([47, 47], [40, 41]),
        ([40, 39], [0, 0x3FF]),
        ([0, 33], [0, 40]),
        ([62, 0x7FF], [50, 0x3FF]),
    ];
    let mut cases = 0;
    for geometry in [VramGeometry::DREAMCAST, VramGeometry::NAOMI] {
        let size = geometry.bytes();
        let mut memory = vec![0x55; geometry.bytes_usize()];
        let mut expected = memory.clone();
        // The middle of a word pair, then the end of a bank and of the memory
        // inside a row, of pixels of two bytes and of three and four.
        let ends = [size / 2, size].map(|end| [end - 0x2468, end - 0x24A0]);
        let starts = [[0x1004, 0x2000], ends[0], ends[1]].concat();
        for (start, path) in starts.into_iter().flat_map(|at| [(at, 0), (at, TEXTURE)]) {
            for control in 0..16 {
                for (half, (clip_x, clip_y)) in [0, 1 << 16]
                    .into_iter()
                    .flat_map(|half| windows.map(|w| (half, w)))
                {
                    let registers = Registers {
                        // The constant 0x92 and the threshold 0x80.
                        write_control: 0x0080_9200 | control,
                        write_stride: 0x21,
                        write_start: [start | path, 0],
                        clip_x: clip_x[1] << 16 | clip_x[0],
                        clip_y: clip_y[1] << 16 | clip_y[0],
                        scaler: half | 0x400,
                        ..Registers::default()
                    };
                    let buffers = &tiles[cases % 2];
                    let tile = [1 + (half >> 16), 1];
                    let region = RegionControl(tile[1] << 8 | tile[0] << 2);
                    write_tile_with(&registers, region, buffers, &mut memory, geometry);
                    store_by_pixel(&registers, tile, buffers, &mut expected, geometry);
                    let place = |at| geometry.place_fb_write(start + at, path != 0);
                    for at in (0x2000..0x4400).step_by(4).map(place) {
                        let words = [&memory, &expected].map(|from| &from[at..at + 4]);
                        assert_eq!(words[0], words[1], "{at:#x} {registers:?}");
                    }
                    cases += 1;
                }
                assert!(memory == expected, "outside the tile, {control}");
            }
        }
    }
    assert_eq!(cases, 2 * 12 * 16 * 14);
}
