// SPDX-License-Identifier: MPL-2.0
//! Lines, polygons, scaled and distorted sprites and colour calculation. The
//! expected pixels are worked out by hand from the rules of `draw.rs`.

use super::draw::Step;
use super::draw_tests::{CLIP_320, pixels, put, run, sprite};
use super::*;

const POLYGON: u16 = 4;
const POLYLINE: u16 = 5;
const LINE: u16 = 6;

/// A part without a pattern, or with the 8 x 1 pattern at `1000h`.
fn part(ctrl: u16, pmod: u16, colr: u16, vertices: [i16; 8]) -> [u16; 16] {
    let mut table = [0; 16];
    table[0] = ctrl;
    table[2] = pmod;
    table[3] = colr;
    table[4] = 0x1000 / 8;
    table[5] = 1 << 8 | 1;
    for (word, value) in table[6..].iter_mut().zip(vertices) {
        *word = u16::from_ne_bytes(value.to_ne_bytes());
    }
    table[14] = 0x3000 / 8;
    table
}

/// The parts drawn on an empty screen.
fn drawn(parts: &[[u16; 16]]) -> Vdp1 {
    let mut chip = Vdp1::new(Config);
    chip.state.system_clip = [319, 223];
    run(&mut chip, parts);
    chip
}

/// The upper left corner of the screen as text, one string per line.
fn picture<const WIDTH: usize, const HEIGHT: usize>(chip: &Vdp1) -> [[u8; WIDTH]; HEIGHT] {
    core::array::from_fn(|y| {
        pixels::<WIDTH>(chip, 0, y).map(|pixel| if pixel == 0 { b'.' } else { b'#' })
    })
}

#[test]
fn a_line_takes_a_tie_late_and_covers_the_same_pixels_backwards() {
    let line = drawn(&[part(LINE, 0xC0, 1, [0, 0, 4, 2, 0, 0, 0, 0])]);
    assert_eq!(picture(&line), [*b"##...", *b"..##.", *b"....#", *b"....."]);
    for end in 0..=20 {
        for (x, y) in [(20, end), (end, 20)] {
            for (from, to) in [([0, 0], [x, y]), ([0, y], [x, 0])] {
                let [there, back] = [[from, to], [to, from]].map(|[[xa, ya], [xb, yb]]| {
                    picture::<24, 24>(&drawn(&[part(LINE, 0xC0, 1, [xa, ya, xb, yb, 0, 0, 0, 0])]))
                });
                assert_eq!(there, back, "{from:?} {to:?}");
                let count = there.iter().flatten().filter(|&&dot| dot == b'#').count();
                assert_eq!(count, 21);
            }
        }
    }
}

#[test]
fn a_line_of_a_shape_fills_the_corner_of_a_diagonal_step() {
    let shape = |from: [i16; 2], to: [i16; 2]| {
        let [[xa, ya], [xb, yb]] = [from, to];
        picture::<5, 3>(&drawn(&[part(
            POLYGON,
            0xC0,
            1,
            [xa, ya, xb, yb, xb, yb, xa, ya],
        )]))
    };
    assert_eq!(shape([0, 0], [4, 2]), [*b"###..", *b"..###", *b"....#"]);
    assert_eq!(shape([4, 2], [0, 0]), [*b"#....", *b"###..", *b"..###"]);
    // Up and to the right, the extra pixel is in the old column.
    assert_eq!(shape([0, 2], [4, 0]), [*b"...##", *b".###.", *b"##..."]);
}

#[test]
fn a_polyline_closes_and_a_polygon_fills_its_outline() {
    let corners = [1, 1, 5, 1, 5, 4, 1, 4];
    let outline = [
        *b".......",
        *b".#####.",
        *b".#...#.",
        *b".#...#.",
        *b".#####.",
        *b".......",
    ];
    assert_eq!(
        picture(&drawn(&[part(POLYLINE, 0xC0, 1, corners)])),
        outline
    );
    let filled = outline.map(|line| if line[1] == b'#' { *b".#####." } else { line });
    assert_eq!(picture(&drawn(&[part(POLYGON, 0xC0, 1, corners)])), filled);
}

#[test]
fn distorted_shapes_have_no_holes() {
    for (at, bend) in (0..12).flat_map(|at| (0..12).map(move |bend| (at, bend))) {
        let corners = [at, 0, 30, bend, 31 - at, 31, 0, 31 - bend];
        let picture = picture::<32, 32>(&drawn(&[part(POLYGON, 0xC0, 1, corners)]));
        for line in &picture {
            let first = line.iter().position(|&dot| dot == b'#');
            let last = line.iter().rposition(|&dot| dot == b'#');
            let (first, last) = (first.expect("a pixel"), last.expect("a pixel"));
            let whole = line[first..=last].iter().all(|&dot| dot == b'#');
            assert!(whole, "{corners:?}");
        }
    }
}

/// The colours of a line of a scaled sprite with the pattern 1 to 8.
fn scaled(ctrl: u16, pmod: u16, fbcr: u16, pattern: &[u16], width: i16) -> [u16; 8] {
    let mut chip = Vdp1::new(Config);
    chip.write(reg::FBCR, fbcr);
    put(&mut chip, 0x1000, pattern);
    let table = part(0x501 | ctrl, pmod, 0, [0, 0, width, 0, 0, 0, 0, 0]);
    run(&mut chip, &[CLIP_320, table]);
    pixels::<8>(&chip, 0, 0)
}

const RISING: &[u16] = &[0x1234, 0x5678];

#[test]
fn a_shrunk_line_skips_columns_evenly_or_by_parity() {
    assert_eq!(scaled(0, 0, 0, RISING, 7), [1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(scaled(0, 0, 0, RISING, 3), [2, 4, 6, 8, 0, 0, 0, 0]);
    assert_eq!(scaled(0x10, 0, 0, RISING, 3), [8, 6, 4, 2, 0, 0, 0, 0]);
    let fast = pmod::HSS;
    assert_eq!(scaled(0, fast, 0, RISING, 3), [1, 3, 5, 7, 0, 0, 0, 0]);
    let odd = scaled(0, fast, fbcr::EOS, RISING, 3);
    assert_eq!(odd, [2, 4, 6, 8, 0, 0, 0, 0]);
    assert_eq!(scaled(0, fast, 0, RISING, 7), [1, 2, 3, 4, 5, 6, 7, 8]);
}

#[test]
fn skipped_end_codes_count_unless_the_shrink_is_fast() {
    let pattern = &[0x12F4, 0xF678];
    assert_eq!(scaled(0, 0, 0, pattern, 3), [2, 4, 0, 0, 0, 0, 0, 0]);
    let fast = scaled(0, pmod::HSS, fbcr::EOS, pattern, 3);
    assert_eq!(fast, [2, 4, 6, 8, 0, 0, 0, 0]);
}

#[test]
fn an_enlarged_line_repeats_columns_and_keeps_the_ends() {
    let mut chip = Vdp1::new(Config);
    put(&mut chip, 0x1000, RISING);
    let table = part(0x501, 0, 0, [0, 0, 23, 0, 0, 0, 0, 0]);
    run(&mut chip, &[CLIP_320, table]);
    let line = pixels::<24>(&chip, 0, 0);
    assert!(line.is_sorted());
    for column in 1..=8 {
        let count = line.iter().filter(|&&pixel| pixel == column).count();
        assert!((2..=4).contains(&count), "{line:?}");
    }
}

#[test]
fn zoom_points_place_the_rectangle() {
    // Zoom point code, then the first and the last pixel of each axis for a
    // size of 5 at 20 and an opposite corner at 30.
    let spans = [(20, 30), (20, 25), (18, 23), (15, 20)];
    for (across, (left, right)) in (0..).zip(spans) {
        for (down, (top, bottom)) in (0..).zip(spans) {
            let zoom = down << 2 | across;
            let mut chip = Vdp1::new(Config);
            put(&mut chip, 0x1000, &[0x1111, 0x1111]);
            let corners = [20, 20, 5, 5, 30, 30, 0, 0];
            run(&mut chip, &[CLIP_320, part(zoom << 8 | 1, 0, 0, corners)]);
            for y in 0..32 {
                let expected: [u16; 32] = core::array::from_fn(|x| {
                    u16::from((left..=right).contains(&x) && (top..=bottom).contains(&y))
                });
                assert_eq!(pixels::<32>(&chip, 0, y), expected, "zoom {zoom:X}");
            }
        }
    }
}

#[test]
fn a_distorted_sprite_maps_its_corners() {
    let mut chip = Vdp1::new(Config);
    // Two lines of 8 pixels, turned by 90 degrees to the right.
    put(&mut chip, 0x1000, &[0x1234, 0x5678, 0x9ABC, 0xDE11]);
    let mut table = part(2, 0, 0, [1, 0, 1, 7, 0, 7, 0, 0]);
    table[5] = 1 << 8 | 2;
    run(&mut chip, &[CLIP_320, table]);
    let columns: [[u16; 2]; 8] = core::array::from_fn(|y| pixels(&chip, 0, y));
    assert_eq!(
        columns,
        [
            [9, 1],
            [10, 2],
            [11, 3],
            [12, 4],
            [13, 5],
            [14, 6],
            [1, 7],
            [1, 8]
        ]
    );
}

#[test]
fn a_gouraud_line_goes_through_every_value() {
    let mut chip = Vdp1::new(Config);
    // Red rises from 0 to 1Fh, green falls, blue stays at no change.
    put(
        &mut chip,
        0x3000,
        &[0x1F << 5 | 0x10 << 10, 0x1F | 0x10 << 10],
    );
    let grey = 0x8000 | 0x10 << 10 | 0x10 << 5 | 0x10;
    let table = part(LINE, 0xC4, grey, [0, 0, 31, 0, 0, 0, 0, 0]);
    run(&mut chip, &[CLIP_320, table]);
    let expected: [u16; 32] = core::array::from_fn(|at| {
        let red = u16::try_from(at).expect("a channel");
        0x8000 | 0x10 << 10 | (0x1F - red) << 5 | red
    });
    assert_eq!(pixels::<32>(&chip, 0, 0), expected);
}

#[test]
fn a_gouraud_polygon_goes_between_its_corner_values() {
    let mut chip = Vdp1::new(Config);
    put(&mut chip, 0x3000, &[0x00, 0x08, 0x18, 0x1F]);
    let table = part(POLYGON, 0xC4, 0x8010, [0, 0, 9, 0, 9, 9, 0, 9]);
    run(&mut chip, &[CLIP_320, table]);
    let red = |x, y| pixels::<1>(&chip, x, y)[0] & 0x1F;
    // 0 to 1Fh in ten lines: each line shows the middle of its three values,
    // so the ends do not show. The right edge, 8 to 18h, is as steep as 17
    // values in ten lines and still shows its ends.
    assert_eq!(
        [red(0, 0), red(9, 0), red(9, 9), red(0, 9)],
        [0x01, 0x08, 0x18, 0x1E]
    );
}

#[test]
fn each_colour_calculation_follows_its_formula() {
    // Red 1Fh, green 5, blue 2 on red 1, green 5, blue 1Fh; no Gouraud change.
    let front = 0x8000 | 2 << 10 | 5 << 5 | 0x1F;
    let below: u16 = 0x8000 | 0x1F << 10 | 5 << 5 | 1;
    let half_front = 0x8000 | 1 << 10 | 2 << 5 | 0xF;
    let half_below = 0x8000 | 0xF << 10 | 2 << 5;
    let mean = 0x8000 | 0x10 << 10 | 5 << 5 | 0x10;
    let clear = below & 0x7FFF;
    for (code, on_filled, on_clear) in [
        (0, front, front),
        (1, half_below, clear),
        (2, half_front, half_front),
        (3, mean, front),
        (4, front, front),
        (5, 0, 0),
        (6, half_front, half_front),
        (7, mean, front),
    ] {
        for (background, expected) in [(below, on_filled), (clear, on_clear)] {
            let mut chip = Vdp1::new(Config);
            assert!(chip.write_draw_buffer(0, &background.to_be_bytes()));
            put(&mut chip, 0x3000, &[0x4210; 4]);
            run(
                &mut chip,
                &[CLIP_320, part(LINE, 0xC0 | code, front, [0; 8])],
            );
            assert_eq!(pixels::<1>(&chip, 0, 0), [expected], "code {code}");
        }
    }
}

#[test]
fn double_interlace_draws_one_parity_at_half_the_height() {
    for (fbcr, lines) in [(fbcr::DIE, [1, 3]), (fbcr::DIE | fbcr::DIL, [2, 4])] {
        let mut chip = Vdp1::new(Config);
        chip.write(reg::FBCR, fbcr);
        let pattern = [
            0x1111, 0x1111, 0x2222, 0x2222, 0x3333, 0x3333, 0x4444, 0x4444,
        ];
        put(&mut chip, 0x1000, &pattern);
        run(&mut chip, &[CLIP_320, sprite(0, 0, 0, 4, 0, 0)]);
        assert_eq!(pixels::<8>(&chip, 0, 0), [lines[0]; 8]);
        assert_eq!(pixels::<8>(&chip, 0, 1), [lines[1]; 8]);
        assert_eq!(pixels::<8>(&chip, 0, 2), [0; 8]);
    }
}

#[test]
fn pre_clipping_draws_from_the_end_inside() {
    let draw = |pmod: u16| {
        let mut chip = Vdp1::new(Config);
        put(&mut chip, 0x1000, &[0x1FF4, 0x5678]);
        run(&mut chip, &[CLIP_320, sprite(0, pmod, 0, 1, 0xFFFC, 0)]);
        pixels::<5>(&chip, 0, 0)
    };
    assert_eq!(draw(0), [5, 6, 7, 8, 0]);
    // From the left end, two end codes stop the line before the screen.
    assert_eq!(draw(pmod::PRE_CLIP_OFF), [0; 5]);
}

#[test]
fn a_pattern_without_a_size_draws_one_pixel() {
    let mut table = sprite(0, 0, 0, 0, 3, 0);
    table[5] = 0;
    let mut chip = Vdp1::new(Config);
    put(&mut chip, 0x1000, &[0x1234]);
    run(&mut chip, &[CLIP_320, table]);
    assert_eq!(pixels::<6>(&chip, 0, 0), [0, 0, 0, 1, 0, 0]);
}

#[test]
fn coordinates_take_thirteen_bits_and_the_largest_shape_ends() {
    // 2005h is 5, and FFFFh is -1.
    let chip = drawn(&[part(LINE, 0xC0, 1, [0x2005, 0, -1, 0, 0, 0, 0, 0])]);
    assert_eq!(pixels::<8>(&chip, 0, 0), [1, 1, 1, 1, 1, 1, 0, 0]);
    let far = [-4096, -4096, 4095, -4096, 4095, 4095, -4096, 4095];
    drawn(&[part(POLYGON, 0xC0, 1, far)]);
}

#[test]
fn an_undefined_command_stops_the_list_without_the_end_flag() {
    let mut chip = Vdp1::new(Config);
    put(&mut chip, 0, &[0x000C]);
    chip.write(reg::PTMR, 1);
    assert_eq!(chip.step_list(), Step::Stopped);
    assert_eq!(chip.step_list(), Step::Idle);
    assert_eq!(chip.read(reg::EDSR), Some(0));
}
