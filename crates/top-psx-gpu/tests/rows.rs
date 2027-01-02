// SPDX-License-Identifier: MPL-2.0
//! The chip with 2 MiB of video memory, 1024 lines (crate note 29).
#![allow(
    clippy::cast_possible_truncation,
    reason = "small coordinates and packed command words"
)]

use top_psx_gpu::{Gpu, HEIGHT, State, TALL_HEIGHT, VideoMemory, WIDTH};
use top_state::{MemId, Pod, Put};

const WHITE: u16 = 0x7fff;

/// A chip with its video memory.
struct Screen {
    gpu: Gpu<TALL_HEIGHT>,
    memory: VideoMemory<TALL_HEIGHT>,
}

impl Screen {
    fn new() -> Self {
        let mut screen = Self {
            gpu: Gpu::tall(),
            memory: VideoMemory::tall(MemId {
                path: [2, 0, 0, 0],
                key: 1,
            }),
        };
        // The whole of video memory is the drawing area.
        screen.send(&[0xe300_0000, 0xe400_0000 | 1023 | (1023 << 10)]);
        screen
    }

    fn send(&mut self, words: &[u32]) {
        for &word in words {
            assert!(self.gpu.write_port0(word));
            self.gpu.advance(u32::MAX, &mut self.memory);
        }
    }

    fn at(&self, x: usize, y: usize) -> u16 {
        self.memory.get(y * WIDTH + x)
    }

    fn set(&mut self, x: usize, y: usize, value: u16) {
        self.memory.set(y * WIDTH + x, value);
    }

    /// The lines that have a pixel other than zero.
    fn drawn(&self) -> Vec<usize> {
        (0..TALL_HEIGHT)
            .filter(|&y| (0..WIDTH).any(|x| self.at(x, y) != 0))
            .collect()
    }
}

/// A position or size word.
const fn at(x: u32, y: u32) -> u32 {
    x | y << 16
}

#[test]
fn shapes_land_below_line_512() {
    let mut screen = Screen::new();
    // A triangle, a line and a dot.
    screen.send(&[0x20ff_ffff, at(0, 600), at(4, 600), at(0, 603)]);
    screen.send(&[0x40ff_ffff, at(9, 700), at(9, 701)]);
    screen.send(&[0x68ff_ffff, at(7, 1023)]);
    assert_eq!(screen.drawn(), [600, 601, 602, 700, 701, 1023]);
    assert_eq!(screen.at(7, 1023), WHITE);
}

#[test]
fn the_drawing_area_reaches_below_line_512() {
    let mut screen = Screen::new();
    let corner = |y: u32| y << 10;
    screen.send(&[
        0xe300_0000 | corner(600),
        0xe400_0000 | corner(601) | 1023,
        // A rectangle of 16 by 16 around both edges.
        0x78ff_ffff,
        at(0, 592),
    ]);
    assert_eq!(screen.drawn(), [600, 601]);
}

/// The limit is a width inside the chip, not the size of the memory.
#[test]
fn the_size_limit_stays_at_511_lines() {
    for (bottom, drawn) in [(811, true), (812, false)] {
        let mut screen = Screen::new();
        screen.send(&[0x20ff_ffff, at(0, 300), at(9, 300), at(0, bottom)]);
        assert_eq!(!screen.drawn().is_empty(), drawn, "{bottom}");
    }
}

#[test]
fn fills_take_ten_bits_and_wrap_at_the_last_line() {
    let mut screen = Screen::new();
    screen.send(&[0x0200_00f8, at(0, 1022), at(16, 4)]);
    assert_eq!(screen.drawn(), [0, 1, 1022, 1023]);
    assert_eq!(screen.at(15, 1023), 0x1f);
    let mut screen = Screen::new();
    screen.send(&[0x0200_00f8, at(0, 300), at(16, 512)]);
    assert_eq!(screen.drawn(), (300..812).collect::<Vec<_>>());
}

#[test]
fn copies_inside_the_memory_reach_all_lines() {
    let mut screen = Screen::new();
    screen.set(3, 600, 0x1111);
    screen.set(3, 601, 0x2222);
    screen.send(&[0x8000_0000, at(3, 600), at(8, 1023), at(1, 2)]);
    assert_eq!(screen.drawn(), [0, 600, 601, 1023]);
    assert_eq!([screen.at(8, 1023), screen.at(8, 0)], [0x1111, 0x2222]);
}

#[test]
fn copies_from_and_to_the_cpu_reach_all_lines() {
    let mut screen = Screen::new();
    let data = [0x0002_0001, 0x0004_0003];
    screen.send(&[0xa000_0000, at(5, 1023), at(2, 2), data[0], data[1]]);
    assert_eq!(screen.drawn(), [0, 1023]);
    assert_eq!([screen.at(6, 1023), screen.at(5, 0)], [2, 3]);
    screen.send(&[0xc000_0000, at(5, 1023), at(2, 2)]);
    assert_eq!(
        [(); 2].map(|()| screen.gpu.read_port0(&screen.memory)),
        data
    );
}

/// Height zero is the whole height: 1024 lines of two pixels, a word each.
#[test]
fn a_copy_of_height_zero_has_1024_lines() {
    let mut screen = Screen::new();
    screen.send(&[0xa000_0000, 0, at(2, 0)]);
    for line in 1..=TALL_HEIGHT as u32 {
        screen.send(&[line]);
    }
    assert_eq!(screen.at(0, 512), 513);
    assert_eq!(screen.at(0, 1023), 1024);
    // The next word is a command again.
    screen.send(&[0x68ff_ffff, at(9, 9)]);
    assert_eq!(screen.at(9, 9), WHITE);
}

#[test]
fn textures_need_the_second_bank_for_the_lower_half() {
    let mut screen = Screen::new();
    // A direct page at (64, 768) or (64, 256).
    screen.set(64, 768, 0x1234);
    screen.set(64, 256, 0x4321);
    // An indexed page at the same place uses the low four bits of these,
    // with the palette at (32, 600) or (32, 88).
    screen.set(32 + 4, 600, 0x0aaa);
    screen.set(32 + 1, 88, 0x0555);
    let palette = (600 << 6 | 2) << 16;
    for (enable, direct, indexed) in [
        (0, 0x4321, 0x0555),
        (1, 0x1234, 0x0aaa),
        (0, 0x4321, 0x0555),
    ] {
        screen.gpu.write_port1(0x0900_0000 | enable);
        screen.send(&[0xe100_0911, 0x6d00_0000, at(0, 900), 0]);
        screen.send(&[0xe100_0811, 0x6d00_0000, at(1, 900), palette]);
        assert_eq!(
            [screen.at(0, 900), screen.at(1, 900)],
            [direct, indexed],
            "{enable}"
        );
    }
}

#[test]
fn the_display_starts_below_line_512() {
    let mut screen = Screen::new();
    screen.set(2, 700, 0x001f);
    screen.gpu.write_port1(0x0500_0000 | 700 << 10 | 2);
    let display = screen.gpu.display();
    let line = |row| display.memory_line(&screen.memory, row, false);
    assert_eq!([line(0), line(323), line(324)], [700, 1023, 0]);
    let mut shown = [[0; 3]; 2];
    display.colours(&screen.memory, line(0), &mut shown, |colour| colour);
    assert_eq!(shown, [[248, 0, 0], [0, 0, 0]]);
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn a_state_belongs_to_one_size() {
    let mut screen = Screen::new();
    // A copy from the CPU to line 900 waits for its second word.
    screen.send(&[0xa000_0000, at(0, 900), at(2, 2), 7]);
    let mut bytes = Bytes(Vec::new());
    screen.gpu.state().put(&mut bytes);

    let mut state = State::<TALL_HEIGHT>::default();
    let mut reader = bytes.0.as_slice();
    state.get(&mut reader).expect("same layout");
    assert!(reader.is_empty());
    let mut copy = Gpu::tall();
    copy.restore(&state).expect("valid state");
    assert_eq!(copy, screen.gpu);

    // The values do not fit a console, and neither does the layout.
    let mut console = State::<HEIGHT>::default();
    assert!(console.get(&mut bytes.0.as_slice()).is_err());
    let layouts = [
        State::<HEIGHT>::describe,
        State::<TALL_HEIGHT>::describe,
        State::<HEIGHT>::describe_file,
        State::<TALL_HEIGHT>::describe_file,
    ]
    .map(|describe| {
        let mut layout = Bytes(Vec::new());
        describe(&mut layout);
        layout.0
    });
    assert_ne!(layouts[0], layouts[1]);
    assert_ne!(layouts[2], layouts[3]);
}
