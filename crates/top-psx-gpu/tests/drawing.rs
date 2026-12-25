// SPDX-License-Identifier: MPL-2.0
//! The rasteriser against the rules in the crate header (notes 12 to 21).
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "small coordinates and packed command words"
)]

use top_psx_gpu::{Generation, Gpu, HEIGHT, Step, VideoMemory, WIDTH};
use top_state::MemId;

/// Draw mode bits.
const DITHER: u32 = 0x200;
const WHITE: u16 = 0x7fff;

/// A chip with its video memory.
struct Screen {
    gpu: Gpu,
    memory: VideoMemory,
}

impl Screen {
    fn new(generation: Generation) -> Self {
        let mut screen = Self {
            gpu: Gpu::new(generation),
            memory: VideoMemory::new(MemId {
                path: [2, 0, 0, 0],
                key: 1,
            }),
        };
        // The whole of video memory is the drawing area.
        screen.send(&[0xe300_0000, 0xe400_0000 | 1023 | (511 << 10)]);
        screen
    }

    fn later() -> Self {
        Self::new(Generation::Later)
    }

    fn send(&mut self, words: &[u32]) {
        for &word in words {
            assert!(self.gpu.write_port0(word));
            loop {
                match self.gpu.step(&mut self.memory) {
                    Step::Waiting => break,
                    Step::Taken | Step::Worked(_) => {}
                    Step::Draw(packet) => self.gpu.draw(&packet, &mut self.memory),
                }
            }
        }
    }

    fn at(&self, x: usize, y: usize) -> u16 {
        self.memory.get(y * WIDTH + x)
    }

    fn set(&mut self, x: usize, y: usize, value: u16) {
        self.memory.set(y * WIDTH + x, value);
    }

    /// The columns of a line that are not zero.
    fn drawn(&self, y: usize) -> Vec<usize> {
        (0..WIDTH).filter(|&x| self.at(x, y) != 0).collect()
    }

    fn count(&self) -> usize {
        self.memory.iter().filter(|&pixel| pixel != 0).count()
    }
}

/// A position word.
const fn at(x: i32, y: i32) -> u32 {
    (x as u32 & 0xffff) | ((y as u32) << 16)
}

#[test]
fn a_triangle_leaves_out_its_right_and_lower_edge() {
    let mut screen = Screen::later();
    screen.send(&[0x20ff_ffff, at(0, 0), at(4, 0), at(0, 4)]);
    assert_eq!(screen.drawn(0), [0, 1, 2, 3]);
    assert_eq!(screen.drawn(1), [0, 1, 2]);
    assert_eq!(screen.drawn(2), [0, 1]);
    assert_eq!(screen.drawn(3), [0]);
    assert_eq!(screen.count(), 10);
    assert_eq!(screen.at(0, 0), WHITE);
}

#[test]
fn sloped_edges_round_up() {
    // Left edge x = 2y / 3, right edge x = 9 - y / 3 around it.
    let mut screen = Screen::later();
    screen.send(&[0x20ff_ffff, at(0, 0), at(9, 0), at(2, 3)]);
    assert_eq!(screen.drawn(0), (0..9).collect::<Vec<_>>());
    // Edges at 2/3 and 6 2/3, then at 4/3 and 4 1/3.
    assert_eq!(screen.drawn(1), (1..7).collect::<Vec<_>>());
    assert_eq!(screen.drawn(2), (2..5).collect::<Vec<_>>());
    assert!(screen.drawn(3).is_empty());
}

#[test]
fn corner_order_does_not_change_the_area() {
    let corners = [at(13, 7), at(90, 31), at(41, 77)];
    let mut pictures = Vec::new();
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let mut screen = Screen::later();
        screen.send(&[0x20ff_ffff]);
        screen.send(&order.map(|corner: usize| corners[corner]));
        pictures.push(screen.memory.iter().collect::<Vec<_>>());
    }
    assert!(pictures.iter().all(|picture| *picture == pictures[0]));
}

#[test]
fn a_quad_covers_its_diagonal_once() {
    // Adding one step of red shows a pixel drawn twice.
    let mut screen = Screen::later();
    screen.send(&[0xe100_0020]);
    screen.send(&[0x2a00_0008, at(3, 5), at(40, 5), at(3, 29), at(40, 29)]);
    assert!(screen.memory.iter().all(|pixel| pixel <= 1));
    assert_eq!(screen.count(), 37 * 24);
}

#[test]
fn shapes_over_the_size_limit_are_not_drawn() {
    for (corners, drawn) in [
        ([at(-1, 0), at(1022, 0), at(0, 9)], true),
        ([at(-1, 0), at(1023, 0), at(0, 9)], false),
        ([at(0, 0), at(9, 0), at(0, 511)], true),
        ([at(0, 0), at(9, 0), at(0, 512)], false),
    ] {
        let mut screen = Screen::later();
        screen.send(&[0x20ff_ffff]);
        screen.send(&corners);
        assert_eq!(screen.count() > 0, drawn, "{corners:x?}");
    }
    // Only the second triangle of this quad is too large.
    let mut screen = Screen::later();
    screen.send(&[0x28ff_ffff, at(0, 0), at(8, 0), at(0, 8), at(8, 600)]);
    assert_eq!(screen.count(), 36);
}

#[test]
fn the_drawing_area_and_offset_apply() {
    let mut screen = Screen::later();
    screen.send(&[
        0xe300_0000 + 10 + (20 << 10),
        0xe400_0000 + 12 + (21 << 10),
        0xe500_0000 | 5 | (0x7ff << 11),
    ]);
    screen.send(&[0x60ff_ffff, at(0, 0), at(100, 100)]);
    assert_eq!(screen.drawn(20), [10, 11, 12]);
    assert_eq!(screen.drawn(21), [10, 11, 12]);
    assert_eq!(screen.count(), 6);
    let mut moved = Screen::later();
    moved.send(&[0xe500_0000 | 5 | (0x7ff << 11), 0x68ff_ffff, at(0, 4)]);
    assert_eq!((moved.drawn(3), moved.count()), (vec![5], 1));
}

#[test]
fn colours_run_from_the_leftmost_corner() {
    let mut screen = Screen::later();
    // Red from 0 to 0x80 over 16 columns: eight units each, so one step.
    screen.send(&[0x3000_0000, at(0, 0), 0x0000_0080, at(16, 0), 0, at(0, 16)]);
    for x in 0..16 {
        assert_eq!(screen.at(x, 0), x as u16);
    }
    assert_eq!(screen.at(3, 9), 3);
}

#[test]
fn dither_applies_to_shaded_and_modulated_polygons_and_to_lines() {
    let grey = 0x0010_1010;
    // 0x10 is 2 after the cut; an offset below zero makes it 1.
    let pattern = |y: usize, x: usize| {
        let low = [[0, 2], [1, 3], [0, 2], [1, 3]][y];
        if low.contains(&x) { 1u16 } else { 2 }
    };
    let mut shaded = Screen::later();
    shaded.send(&[0xe100_0000 | DITHER]);
    shaded.send(&[
        0x3800_0000 | grey,
        at(0, 0),
        grey,
        at(4, 0),
        grey,
        at(0, 4),
        grey,
        at(4, 4),
    ]);
    for y in 0..4 {
        for x in 0..4 {
            assert_eq!(shaded.at(x, y), pattern(y, x) * 0x421, "{x} {y}");
        }
    }
    let mut flat = Screen::later();
    flat.send(&[0xe100_0000 | DITHER]);
    flat.send(&[0x2800_0000 | grey, at(0, 0), at(4, 0), at(0, 4), at(4, 4)]);
    flat.send(&[0x7000_0000 | grey, at(8, 0)]);
    assert!((0..4).all(|x| flat.at(x, 0) == 0x842 && flat.at(x + 8, 0) == 0x842));
    let mut line = Screen::later();
    line.send(&[0xe100_0000 | DITHER, 0x4000_0000 | grey, at(0, 0), at(3, 0)]);
    assert_eq!([0, 1, 2, 3].map(|x| line.at(x, 0) & 0x1f), [1, 2, 1, 2]);
}

#[test]
fn lines_include_both_ends() {
    let mut screen = Screen::later();
    screen.send(&[0x40ff_ffff, at(2, 2), at(2, 2)]);
    assert_eq!((screen.count(), screen.at(2, 2)), (1, WHITE));
    screen.send(&[0x40ff_ffff, at(9, 10), at(4, 10)]);
    assert_eq!(screen.drawn(10), [4, 5, 6, 7, 8, 9]);
}

#[test]
fn line_ties_go_left_and_along_the_walk() {
    // Four columns, two lines: the ties are at the odd columns.
    let mut down = Screen::later();
    down.send(&[0x40ff_ffff, at(0, 10), at(4, 12)]);
    assert_eq!(
        (down.drawn(10), down.drawn(11), down.drawn(12)),
        (vec![0], vec![1, 2], vec![3, 4])
    );
    let mut up = Screen::later();
    up.send(&[0x40ff_ffff, at(0, 12), at(4, 10)]);
    assert_eq!(
        (up.drawn(12), up.drawn(11), up.drawn(10)),
        (vec![0], vec![1, 2], vec![3, 4])
    );
    let mut steep = Screen::later();
    steep.send(&[0x40ff_ffff, at(0, 0), at(2, 4)]);
    assert_eq!([0, 1, 2, 3, 4].map(|y| steep.drawn(y)[0]), [0, 0, 1, 1, 2]);
}

#[test]
fn a_polyline_draws_each_segment_with_its_colours() {
    let mut screen = Screen::later();
    screen.send(&[
        0x5800_0000,
        at(0, 0),
        0x80,
        at(16, 0),
        0x8000,
        at(16, 8),
        0x5555_5555,
    ]);
    assert_eq!([0, 8, 15].map(|x| screen.at(x, 0)), [0, 8, 15]);
    assert_eq!(screen.at(16, 0), 0x10);
    assert_eq!(screen.at(16, 8), 0x10 << 5);
}

#[test]
fn texture_depths_and_palette() {
    let mut screen = Screen::later();
    // Page at column 64; palette at column 32, line 300.
    let palette = 2 | (300 << 6);
    screen.set(64, 0, 0x4321);
    for entry in 0..256 {
        screen.set(32 + entry, 300, 0x1000 + entry as u16);
    }
    for (mode, expected) in [
        (0x001, [0x1001, 0x1002, 0x1003, 0x1004]),
        (0x081, [0x1021, 0x1043, 0x1000, 0x1000]),
        (0x101, [0x4321, 0, 0, 0]),
    ] {
        screen.send(&[0xe100_0000 | mode]);
        screen.send(&[0x65ff_ffff, at(500, 100), palette << 16, at(4, 1)]);
        assert_eq!(
            [0, 1, 2, 3].map(|x| screen.at(500 + x, 100)),
            expected,
            "{mode:x}"
        );
        screen.send(&[0x0200_0000, at(496, 100), at(16, 1)]);
    }
}

#[test]
fn a_textured_polygon_follows_its_coordinates() {
    let mut screen = Screen::later();
    for u in 0..32 {
        for v in 0..32 {
            screen.set(512 + u, v, (u | v << 5) as u16 | 0x4000);
        }
    }
    let page = 8 | 0x100;
    screen.send(&[
        0x2dff_ffff,
        at(0, 0),
        0,
        at(32, 0),
        page << 16 | 32,
        at(0, 32),
        32 << 8,
    ]);
    screen.send(&[at(32, 32), 32 << 8 | 32]);
    for v in 0..32 {
        for u in 0..32 {
            assert_eq!(screen.at(u, v), screen.at(512 + u, v), "{u} {v}");
        }
    }
}

#[test]
fn modulation_differs_between_the_generations() {
    for (generation, colour, expected) in [
        (Generation::Later, 0x80, 21),
        (Generation::Early, 0x80, 21),
        (Generation::Later, 0xff, 31),
        // 21 * 0x47 / 16 = 93 gives 11; (0x47 / 8) * 21 / 2 = 84 gives 10.
        (Generation::Later, 0x47, 11),
        (Generation::Early, 0x47, 10),
    ] {
        let mut screen = Screen::new(generation);
        screen.set(64, 0, 0x8000 + 21);
        screen.send(&[0xe100_0101, 0x6c00_0000 | colour, at(0, 9), 0]);
        assert_eq!(
            screen.at(0, 9),
            0x8000 | expected,
            "{generation:?} {colour:x}"
        );
    }
}

#[test]
fn mixing_rules() {
    let (old, new) = (0x7c0a, 0x0013);
    for (mode, expected) in [(0, 0x3c0e), (1, 0x7c1d), (2, 0x7c00), (3, 0x7c0e)] {
        let mut screen = Screen::later();
        screen.set(0, 0, old);
        // An 8-bit colour of 0x98 is the 5-bit value 0x13.
        screen.send(&[0xe100_0000 | mode << 5, 0x6a00_0098, at(0, 0)]);
        assert_eq!(screen.at(0, 0), expected, "{mode}");
        // A texel without bit 15 replaces the pixel, one with it mixes.
        for (texel, result) in [(new, new), (new | 0x8000, expected | 0x8000)] {
            screen.set(0, 0, old);
            screen.set(64, 0, texel);
            screen.send(&[0xe100_0101 | mode << 5, 0x6f00_0000, at(0, 0), 0]);
            assert_eq!(screen.at(0, 0), result, "{mode} {texel:x}");
        }
    }
}

#[test]
fn the_mask_settings_apply_to_drawing() {
    let mut screen = Screen::later();
    screen.set(1, 0, 0x8001);
    screen.send(&[0xe600_0003, 0x60ff_ffff, at(0, 0), at(3, 1)]);
    assert_eq!([0, 1, 2].map(|x| screen.at(x, 0)), [0xffff, 0x8001, 0xffff]);
}

#[test]
fn rectangles_flip_on_the_later_chip() {
    for (generation, expected) in [
        (Generation::Later, [8, 7, 6, 5]),
        (Generation::Early, [7, 8, 9, 10]),
    ] {
        let mut screen = Screen::new(generation);
        for u in 0..16 {
            screen.set(64 + u, 0, u as u16 + 1);
        }
        screen.send(&[0xe100_1101, 0x65ff_ffff, at(0, 9), 6, at(4, 1)]);
        assert_eq!([0, 1, 2, 3].map(|x| screen.at(x, 9)), expected);
    }
}

#[test]
fn rectangles_cut_at_the_left_keep_their_texture_in_place() {
    let mut screen = Screen::later();
    for u in 0..16 {
        screen.set(64 + u, 0, u as u16 + 1);
    }
    screen.send(&[0xe100_0101, 0x75ff_ffff, at(-3, 9), 0]);
    assert_eq!([0, 1, 4].map(|x| screen.at(x, 9)), [4, 5, 8]);
    assert_eq!(screen.drawn(9).len(), 5);
}

#[test]
fn shapes_below_video_memory_wrap() {
    // The later chip has ten bits for the lines of the drawing area.
    let mut screen = Screen::later();
    screen.send(&[0xe400_0000 | 1023 | (1023 << 10), 0x68ff_ffff, at(7, 515)]);
    assert_eq!(screen.at(7, 515 - HEIGHT), WHITE);
}

/// The clocks the last of these words gives the chip.
fn clocks(screen: &mut Screen, words: &[u32]) -> u32 {
    let mut clocks = 0;
    for &word in words {
        assert!(screen.gpu.write_port0(word));
        loop {
            clocks = match screen.gpu.step(&mut screen.memory) {
                Step::Waiting => break,
                Step::Taken => continue,
                Step::Worked(clocks) => clocks,
                Step::Draw(packet) => screen.gpu.drawing_clocks(&packet),
            }
        }
    }
    clocks
}

#[test]
fn a_command_takes_time_for_its_pixels() {
    let mut screen = Screen::later();
    let far = 480 << 16 | 640;
    // Half a clock for a flat pixel, and two for each line of a triangle.
    let quad = [0x2800_00ff, 0, 640, 480 << 16, far];
    let flat = 50 + 2 * (640 * 480 / 2 / 2 + 480 * 2);
    assert_eq!(clocks(&mut screen, &quad), flat);
    // Mixing reads the pixel below: three quarters, and five for a line.
    let mixed = [0x2a00_00ff, 0, 640, 480 << 16, far];
    let slower = 50 + 2 * (640 * 480 / 2 * 3 / 4 + 480 * 5);
    assert_eq!(clocks(&mut screen, &mixed), slower);
    // So does the test of the mask bit.
    screen.send(&[0xe600_0002]);
    assert_eq!(clocks(&mut screen, &quad), slower);
    screen.send(&[0xe600_0000]);
    // Shaded: a whole clock for each pixel.
    let shaded = [0x3800_00ff, 0, 0, 640, 0, 480 << 16, 0, far];
    assert_eq!(
        clocks(&mut screen, &shaded),
        335 + 2 * (640 * 480 / 2 + 480 * 2)
    );
    let rectangle = [0x6000_00ff, 0, far];
    assert_eq!(clocks(&mut screen, &rectangle), 50 + 480 * (2 + 320));
    // Three lines, eleven columns.
    let line = [0x4000_00ff, 0, 2 << 16 | 10];
    assert_eq!(clocks(&mut screen, &line), 60 + 11 + 3 * 4);
    let fill = [0x0200_00ff, 0, far];
    assert_eq!(clocks(&mut screen, &fill), 10 + 5 * 480 + 640 * 480 / 12);
    let copy = [0x8000_0000, 0, 0, 9 << 16 | 256];
    assert_eq!(
        clocks(&mut screen, &copy),
        80 + 24 * 9 * 2 + 256 * 9 * 10 / 9
    );
}

#[test]
fn what_lies_outside_the_drawing_area_takes_no_time_for_pixels() {
    let mut screen = Screen::later();
    screen.send(&[0xe300_0000 | 100, 0xe400_0000 | 9 << 10 | 109]);
    let far = 480 << 16 | 640;
    assert_eq!(
        clocks(&mut screen, &[0x6000_00ff, 0, far]),
        50 + 10 * (2 + 5)
    );
    assert_eq!(clocks(&mut screen, &[0x6000_00ff, 0, 1 << 16 | 50]), 52);
    assert_eq!(clocks(&mut screen, &[0x4000_00ff, 0, 5 << 16 | 50]), 60);
}
