// SPDX-License-Identifier: MPL-2.0
//! Results that can be worked out by hand, and the cost table.

use top_rdp::cost::{COST_REVISION, command, line, load_row};
use top_rdp::{
    Dram, Noise, Opcode, PIPELINE_CHUNK, PIPELINE_VERSION, Pipeline, TextureSource, Walker,
    command::CycleType,
};
use top_state::file::{assert_locked_layout, layout};

/// A 16-bit image, 32 pixels wide, at address 0.
struct Ram {
    halves: [u16; 512],
    hidden: [u8; 512],
}

impl Ram {
    const fn new() -> Self {
        Self {
            halves: [0; 512],
            hidden: [0; 512],
        }
    }

    /// Pixels of a line that are not zero, as one bit each.
    fn drawn(&self, y: usize) -> u32 {
        (0..32).fold(0, |bits, x| {
            bits | u32::from(self.halves[32 * y + x] != 0) << x
        })
    }
}

impl TextureSource for Ram {
    fn read(&mut self, _address: u32) -> [u8; 8] {
        [0; 8]
    }
}

impl Dram for Ram {
    fn read_half(&mut self, address: u32) -> (u16, u8) {
        let at = address as usize / 2;
        (self.halves[at], self.hidden[at])
    }

    fn write_half(&mut self, address: u32, value: u16, hidden: u8) {
        let at = address as usize / 2;
        (self.halves[at], self.hidden[at]) = (value, hidden);
    }

    fn write_byte(&mut self, _address: u32, _value: u8, _hidden: bool) {
        unreachable!("the image has 16-bit pixels");
    }
}

const IMAGE: u64 = 0x3f << 56 | 2 << 51 | 31 << 32;
/// 32 by 16 pixels.
const SCISSOR: u64 = 0x2d << 56 | 128 << 12 | 64;
const FILL_MODE: u64 = 0x2f << 56 | 3 << 52;

/// `FillRectangle` with bounds in quarter pixels.
const fn rectangle(left: u64, top: u64, right: u64, bottom: u64) -> u64 {
    0x36 << 56 | right << 44 | bottom << 32 | left << 12 | top
}

#[test]
fn cost_revision_one() {
    assert_eq!(COST_REVISION, 1);
    let commands = [
        (Opcode::NoOp, 1),
        (Opcode::SyncLoad, 25),
        (Opcode::SyncTile, 33),
        (Opcode::SyncPipe, 50),
        (Opcode::SyncFull, 1),
        (Opcode::SetTile, 1),
        (Opcode::TextureRectangle, 2),
        (Opcode::Triangle, 4),
        (Opcode::TriangleShadeTextureZ, 22),
    ];
    for (opcode, clocks) in commands {
        assert_eq!(command(opcode), clocks, "{opcode:?}");
    }
    assert_eq!(line(CycleType::OneCycle, 2, 10), 11);
    assert_eq!(line(CycleType::TwoCycle, 2, 10), 21);
    // Groups of 64 bits: ten pixels of 8, 16 and 32 bits.
    assert_eq!(
        [1, 2, 3].map(|size| line(CycleType::Fill, size, 10)),
        [3, 4, 6]
    );
    assert_eq!([1, 2].map(|size| line(CycleType::Copy, size, 10)), [3, 4]);
    // Outside the scissor.
    assert_eq!(line(CycleType::TwoCycle, 2, 0), 1);
    assert_eq!(load_row(8), 9);
}

#[test]
fn a_filled_rectangle_includes_its_last_line() {
    let mut ram = Ram::new();
    let mut pipeline = Pipeline::default();
    let list = [
        IMAGE,
        SCISSOR,
        FILL_MODE,
        0x37 << 56 | 0x8421_7ffe,
        rectangle(8, 4, 20, 12),
    ];
    let clocks = pipeline.run(&list, &mut ram);
    // Columns 2 to 5 of lines 1 to 3.
    let lines: Vec<u32> = (0..16).map(|y| ram.drawn(y)).collect();
    let mut expected = vec![0; 16];
    expected[1..4].fill(0x3c);
    assert_eq!(lines, expected);
    // The colour repeats by address, and hidden bits repeat the lowest bit.
    assert_eq!(ram.halves[34..38], [0x8421, 0x7ffe, 0x8421, 0x7ffe]);
    assert_eq!(ram.hidden[34..38], [3, 0, 3, 0]);
    // Five words, and three lines of one 64-bit group.
    assert_eq!(clocks, 5 + 3 * 2);
}

#[test]
fn the_noise_moves_on_by_the_clocks_of_each_command() {
    let mut ram = Ram::new();
    let mut pipeline = Pipeline::default();
    let mode = |cycle: u64| 0x2f << 56 | cycle << 52 | 1;
    // Its second word steps the texture by one texel for each group.
    let textured = [0x24 << 56 | 80 << 44 | 40 << 32, 1 << 26 | 1 << 10];
    let mut clocks = 0;
    for words in [
        &[IMAGE][..],
        &[SCISSOR],
        &[0x27 << 56],
        // A texture image and a tile of 16 bits; a load from 4 bits stops.
        &[0x3d << 56 | 2 << 51 | 7 << 32],
        &[0x35 << 56 | 2 << 51 | 2 << 41],
        &[0x34 << 56 | 28 << 12 | 3 << 2],
        &[mode(0)],
        &rectangle_words(),
        &[mode(1)],
        &rectangle_words(),
        &[mode(2)],
        &textured,
        &[FILL_MODE],
        &rectangle_words(),
    ] {
        clocks += pipeline.execute(words, &mut ram);
        let mut expected = Noise::default();
        expected.pass(u64::from(clocks));
        assert_eq!(pipeline.rasterizer.noise, expected, "{words:x?}");
        assert!(!pipeline.rasterizer.hung, "{words:x?}");
    }
}

/// Some lines are outside the scissor.
const fn rectangle_words() -> [u64; 1] {
    [rectangle(8, 0, 90, 80)]
}

#[test]
fn a_fill_that_reads_the_image_stops_the_chip() {
    let mut ram = Ram::new();
    let mut pipeline = Pipeline::default();
    let list = [
        IMAGE,
        SCISSOR,
        FILL_MODE | 1 << 6,
        0x37 << 56 | 0xffff_ffff,
        rectangle(0, 0, 40, 40),
        FILL_MODE,
        rectangle(0, 0, 40, 40),
    ];
    pipeline.run(&list, &mut ram);
    assert!(pipeline.rasterizer.hung);
    assert_eq!(ram.halves, [0; 512]);
}

#[test]
fn neighbours_share_an_edge_without_gap_or_overlap() {
    // Two triangles that split the square (4, 2) to (12, 10) along its
    // diagonal. Antialiased, they cover each pixel eight times in all.
    let corner = |x: u64| x << 48;
    let diagonal = corner(4) | 0x1_0000;
    let height = |yl: u64, ym: u64, yh: u64| yl << 34 | ym << 18 | yh << 2;
    let list_of = |triangle: [u64; 4]| {
        let mut list = vec![
            IMAGE,
            SCISSOR,
            // One cycle, coverage "wrap", image read, antialiasing.
            0x2f << 56 | 1 << 8 | 1 << 6 | 1 << 3,
            // The primitive colour.
            0x3c << 56 | 3 << 6 | 3,
            0x3a << 56 | 0xffff_ffff,
        ];
        list.extend(triangle);
        list
    };
    // Below the diagonal the major edge is the vertical one on the left; above
    // it, the diagonal is on the left and the vertical edge is on the right.
    let lower = [
        0x08 << 56 | 1 << 55 | height(10, 10, 2),
        corner(12),
        corner(4),
        diagonal,
    ];
    let upper = [
        0x08 << 56 | 1 << 55 | height(10, 10, 2),
        corner(12),
        diagonal,
        corner(12),
    ];
    let mut sums = [0; 512];
    for triangle in [lower, upper] {
        let mut ram = Ram::new();
        Pipeline::default().run(&list_of(triangle), &mut ram);
        for (index, sum) in sums.iter_mut().enumerate() {
            if ram.halves[index] != 0 {
                // Stored coverage, zero before the triangle, is the count.
                let stored = (ram.halves[index] & 1) << 2 | u16::from(ram.hidden[index]);
                *sum += if stored == 0 { 8 } else { stored };
            }
        }
    }
    for (index, sum) in sums.into_iter().enumerate() {
        let (x, y) = (index % 32, index / 32);
        let inside = (4..12).contains(&x) && (2..10).contains(&y);
        assert_eq!(sum, if inside { 8 } else { 0 }, "({x}, {y})");
    }
}

#[test]
fn the_layout_is_registered() {
    let found = layout::<Pipeline>();
    assert_locked_layout(PIPELINE_CHUNK, PIPELINE_VERSION, found);
}

#[test]
fn a_load_that_stops_the_reference_stops_the_chip() {
    // Pins the behaviour of the reference, not a console result: U-5143.
    let image = |size: u64| 0x3d << 56 | size << 51;
    let two_rows = 0x30 << 56 | 15 << 14 | 1 << 2;
    for (size, load) in [
        (0, 0x34 << 56),
        (0, 0x33 << 56),
        (0, 0x30 << 56),
        (2, two_rows),
    ] {
        let (mut ram, mut pipeline) = (Ram::new(), Pipeline::default());
        pipeline.run(&[image(size), load], &mut ram);
        assert!(pipeline.rasterizer.hung);
        // Nothing after it counts.
        assert_eq!(pipeline.run(&[image(2)], &mut ram), 0);
        assert_eq!(u64::from(pipeline.attributes.texture_image().size), size);
    }
    let (mut ram, mut pipeline) = (Ram::new(), Pipeline::default());
    pipeline.run(&[image(2), 0x30 << 56 | 15 << 14], &mut ram);
    assert!(!pipeline.rasterizer.hung);
}

#[test]
fn the_walker_gives_one_line_for_each_line_of_the_primitive() {
    let words = [rectangle(8, 4, 20, 12)];
    let primitive = top_rdp::Primitive::decode(&words, CycleType::OneCycle).expect("a primitive");
    let mut walker = Walker::new(primitive, SCISSOR, false);
    let lines: Vec<_> = std::iter::from_fn(|| walker.next_line()).collect();
    assert_eq!(lines.len(), 2);
    for (index, line) in lines.iter().enumerate() {
        assert_eq!(usize::try_from(line.y), Ok(index + 1));
        assert!(line.visible);
        // The right bound is on a pixel edge; that pixel has no coverage.
        assert_eq!((line.first, line.last), (2, 5));
    }
}
