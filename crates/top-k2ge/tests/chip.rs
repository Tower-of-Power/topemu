// SPDX-License-Identifier: MPL-2.0
//! Synthetic checks of the K1GE/K2GE register decode, line timing and
//! composition. Every image is authored here. No game or firmware data.
use top_k2ge::{
    APERTURE, DRAW_TICKS, HEIGHT, Kge, Kind, LINE_TICKS, WIDTH, Write, register_defaults, rgb8,
};

const MAP1: usize = 0x1000;
const MAP2: usize = 0x1800;
const PATTERNS: usize = 0x2000;
const SPRITES: usize = 0x800;
const SELECTORS: usize = 0xc00;

struct Rig {
    kge: Kge,
    vram: Vec<u8>,
    kind: Kind,
    at: u64,
    lines: Vec<(u8, Vec<u16>)>,
}

impl Rig {
    fn new(kind: Kind) -> Self {
        let mut vram = vec![0; APERTURE];
        for (at, byte) in register_defaults() {
            vram[at] = byte;
        }
        Self {
            kge: Kge::new(),
            vram,
            kind,
            at: 0,
            lines: Vec::new(),
        }
    }

    fn write(&mut self, off: usize, value: u8) {
        match self.kge.write(self.kind, &self.vram, off, value, self.at) {
            Write::Store(at, byte) => self.vram[at] = byte,
            Write::Reset => {
                for (at, byte) in register_defaults() {
                    self.vram[at] = byte;
                }
            }
            Write::Ignore | Write::Control => {}
        }
    }

    fn word(&mut self, off: usize, value: u16) {
        let [low, high] = value.to_le_bytes();
        self.write(off, low);
        self.write(off + 1, high);
    }

    fn read(&self, off: usize) -> u8 {
        self.kge.read(self.kind, &self.vram, off, self.at)
    }

    fn step(&mut self) {
        self.at = self.kge.next;
        let lines = &mut self.lines;
        self.kge
            .advance(self.kind, &self.vram, self.at, &mut |line, pixels| {
                lines.push((line, pixels.to_vec()));
            });
    }

    /// Run through the next complete visible frame.
    fn frame(&mut self) -> Vec<Vec<u16>> {
        self.lines.clear();
        while self.lines.len() < HEIGHT {
            self.step();
        }
        let lines = std::mem::take(&mut self.lines);
        for (i, (line, _)) in lines.iter().enumerate() {
            assert_eq!(usize::from(*line), i);
        }
        lines.into_iter().map(|(_, pixels)| pixels).collect()
    }

    /// Advance to the start of visible line `line`, just after its latch.
    fn start_line(&mut self, line: u8) {
        while !(self.kge.line() == line && self.kge.next == self.at + DRAW_TICKS) {
            self.step();
        }
    }

    fn tile(&mut self, tile: usize, rows: [u16; 8]) {
        for (y, row) in rows.into_iter().enumerate() {
            self.word(PATTERNS + 16 * tile + 2 * y, row);
        }
    }

    fn cell(&mut self, base: usize, x: usize, y: usize, word: u16) {
        self.word(base + 2 * (32 * y + x), word);
    }

    fn sprite(&mut self, i: usize, attr: u16, x: u8, y: u8) {
        self.word(SPRITES + 4 * i, attr);
        self.write(SPRITES + 4 * i + 2, x);
        self.write(SPRITES + 4 * i + 3, y);
    }
}

/// A tile whose pixel code equals the column's code. Row words are 2 bits
/// per pixel, leftmost in bits 15:14.
const SOLID1: [u16; 8] = [0x5555; 8];
const SOLID2: [u16; 8] = [0xaaaa; 8];
const SOLID3: [u16; 8] = [0xffff; 8];
const LEFT3: [u16; 8] = [0xc000; 8];

fn k1() -> Rig {
    // Identity shades: LUT entry n holds n.
    let mut rig = Rig::new(Kind::K1ge);
    for base in [0x100, 0x108, 0x110] {
        for select in 0..2 {
            for pixel in 1..4 {
                rig.write(base + 4 * select + pixel, u8::try_from(pixel).unwrap());
            }
        }
    }
    rig
}

#[test]
fn reset_values_and_reserved_bytes() {
    let rig = Rig::new(Kind::K2ge);
    assert_eq!(rig.read(0x000), 0);
    assert_eq!(rig.read(0x004), 0xff);
    assert_eq!(rig.read(0x005), 0xff);
    assert_eq!(rig.read(0x006), 0xc6);
    assert_eq!(rig.read(0x101), 7);
    assert_eq!(rig.read(0x100), 0, "pixel-zero LUT slots are reserved");
    assert_eq!(rig.read(0x118), 7);
    assert_eq!(rig.read(0x400), 0xff);
    assert_eq!(rig.read(0x402), 0x80);
    assert_eq!(rig.read(0x7fe), 0x3f);
    assert_eq!(rig.read(0x040), 0, "unmapped");
    assert_eq!(rig.read(0x900), 0, "unmapped");
    assert_eq!(rig.read(0x8ff + 0x400), 0, "selector repeat range");
    assert_eq!(rig.read(0xc40), 0, "selector repeats read zero");

    let mut rig = rig;
    rig.write(0x100, 5);
    rig.write(0x040, 5);
    rig.write(0x7fe, 5);
    rig.write(0x009, 5);
    assert_eq!(
        (rig.read(0x100), rig.read(0x040), rig.read(0x7fe)),
        (0, 0, 0x3f)
    );
    rig.write(0x006, 1);
    assert_eq!(rig.read(0x006), 152, "REF has a floor");
    rig.write(0x006, 0xe0);
    assert_eq!(rig.read(0x006), 0xe0);
    rig.write(0x000, 0xff);
    assert_eq!(rig.read(0x000), 0xc0);
    rig.write(0x400, 0);
    assert_eq!(rig.read(0x400), 7, "LED control keeps its low bits high");
    rig.write(0x7f0, 0xaa);
    assert_eq!(rig.read(0x7f0), 0xaa);
}

#[test]
fn graphics_reset_needs_the_key_and_keeps_ram() {
    let mut rig = Rig::new(Kind::K2ge);
    rig.write(0x032, 9);
    rig.write(0x006, 0xe0);
    rig.write(0x000, 0xc0);
    rig.write(0x101, 3);
    rig.write(MAP1, 0x77);
    rig.word(0x200, 0x0abc);
    rig.write(0x7e2, 0x80);
    rig.write(0x7e0, 0x51);
    assert_eq!(rig.read(0x032), 9);
    rig.write(0x7e0, 0x52);
    assert_eq!(rig.read(0x032), 0);
    assert_eq!(rig.read(0x006), 0xc6);
    assert_eq!(rig.read(0x000), 0);
    assert_eq!(rig.read(0x101), 7);
    assert_eq!((rig.read(MAP1), rig.read(0x200)), (0x77, 0xbc));
    assert_eq!(rig.read(0x7e2), 0x80);
}

#[test]
fn palette_byte_writes_and_absent_color_apertures() {
    let mut rig = Rig::new(Kind::K2ge);
    rig.write(0x200, 0xab);
    rig.write(0x201, 0xfc);
    assert_eq!((rig.read(0x200), rig.read(0x201)), (0xab, 0x0c));
    rig.write(0x200, 0x12);
    assert_eq!((rig.read(0x200), rig.read(0x201)), (0x12, 0x0c));
    for i in 0..64 {
        rig.write(0xc00 + i, u8::try_from(i).unwrap());
    }
    rig.write(0xc40 + 0x45, 0x99);
    assert_eq!(rig.read(0xc05), 0x99);
    assert_eq!(rig.read(0xc40 + 0x45), 0);

    let mut mono = Rig::new(Kind::K1ge);
    mono.write(0x200, 0xab);
    mono.write(0xc00, 0xab);
    mono.write(0x7e2, 0x80);
    assert_eq!(
        (mono.read(0x200), mono.read(0xc00), mono.read(0x7e2)),
        (0, 0, 0)
    );
    mono.write(SPRITES, 0x44);
    assert_eq!(mono.read(SPRITES), 0x44);
}

#[test]
fn plane_pixels_flips_scroll_and_transparency() {
    let mut rig = k1();
    // Left column code 3, the rest transparent (code 0 is the 0x0000 bits).
    rig.tile(1, LEFT3);
    rig.cell(MAP1, 0, 0, 1);
    rig.cell(MAP1, 1, 0, 0x8000 | 1);
    rig.cell(MAP1, 2, 0, 0x2000 | 1);
    rig.write(0x101 + 0x08, 1); // plane 1 LUT 0: pixel 1
    rig.write(0x10b, 6); // plane 1 LUT 0: pixel 3
    rig.write(0x10f, 4); // plane 1 LUT 1: pixel 3
    rig.write(0x118, 0x80 | 2); // background enabled, shade 2
    let frame = rig.frame();
    let row = &frame[0];
    assert_eq!(row[0], 6, "unflipped column 0");
    assert_eq!(row[1], 2, "transparent shows the background");
    assert_eq!(row[8 + 7], 6, "H flip moves it to the right edge");
    assert_eq!(row[16], 4, "LUT select 1");
    assert_eq!(row[24], 2);

    // Scroll X 4 wraps column 0 to the left edge of the map and moves
    // everything four pixels left.
    rig.write(0x032, 4);
    let frame = rig.frame();
    assert_eq!(frame[0][0], 2);
    assert_eq!(
        frame[0][11], 6,
        "the flipped tile's opaque column moves left by four"
    );
    rig.write(0x032, 252);
    let frame = rig.frame();
    assert_eq!(frame[0][4], 6, "scroll 252 brings column 0 to x = 4");
}

#[test]
fn vertical_flip_and_vertical_scroll() {
    let mut rig = k1();
    rig.write(0x118, 0x40);
    // Only the top row is opaque.
    let mut rows = [0; 8];
    rows[0] = 0xffff;
    rig.tile(1, rows);
    rig.cell(MAP1, 0, 0, 1);
    rig.cell(MAP1, 1, 0, 0x4000 | 1);
    rig.write(0x10b, 6);
    rig.write(0x109, 6);
    rig.write(0x10a, 6);
    let frame = rig.frame();
    assert_eq!((frame[0][0], frame[7][0]), (6, 0));
    assert_eq!((frame[0][8], frame[7][8]), (0, 6), "V flip");
    rig.write(0x033, 2);
    let frame = rig.frame();
    assert_eq!(frame[0][0], 0, "row 0 now shows tile row 2");
    rig.write(0x033, 0xfd);
    let frame = rig.frame();
    // Line 3 shows map row (3 + 253) mod 256 = 0 line 0 of the tile.
    assert_eq!(frame[3][0], 6);
}

#[test]
fn plane_priority_and_sprite_depth_order() {
    let mut rig = k1();
    for (tile, rows) in [(1, SOLID1), (2, SOLID2), (3, SOLID3)] {
        rig.tile(tile, rows);
    }
    // Plane 1 draws shade 1, plane 2 shade 2, sprites shade 3.
    rig.write(0x109, 1);
    rig.write(0x112, 2);
    rig.write(0x103, 3);
    rig.write(0x102, 3);
    rig.write(0x101, 3);
    rig.cell(MAP1, 0, 0, 1);
    rig.cell(MAP2, 0, 0, 2);
    rig.write(0x118, 0x80 | 5);
    let at = |frame: &[Vec<u16>]| frame[0][0];
    // Plane 1 is in front by default.
    assert_eq!(at(&rig.frame()), 1);
    rig.write(0x030, 0x80);
    assert_eq!(at(&rig.frame()), 2, "priority bit swaps the planes");
    rig.write(0x030, 0);
    // Sprite 0, 8 × 8 at the origin, tile 3.
    for (depth, expected) in [(1_u16, 1), (2, 1), (3, 3)] {
        rig.sprite(0, 3 | (depth << 11), 0, 0);
        assert_eq!(
            at(&rig.frame()),
            expected,
            "depth {depth} over plane 1 in front"
        );
    }
    rig.write(0x030, 0x80);
    // Plane 2 in front, plane 1 behind. Depth 2 sits between them.
    for (depth, expected) in [(1_u16, 2), (2, 2), (3, 3)] {
        rig.sprite(0, 3 | (depth << 11), 0, 0);
        assert_eq!(
            at(&rig.frame()),
            expected,
            "depth {depth} over plane 2 in front"
        );
    }
    rig.write(0x030, 0);
    rig.sprite(0, 3, 0, 0);
    assert_eq!(at(&rig.frame()), 1, "depth zero hides the sprite");
    // Without planes the depth 1 sprite shows over the background.
    rig.cell(MAP1, 0, 0, 0);
    rig.cell(MAP2, 0, 0, 0);
    rig.sprite(0, 3 | (1 << 11), 0, 0);
    assert_eq!(at(&rig.frame()), 3);
    rig.sprite(0, 3, 0, 0);
    assert_eq!(at(&rig.frame()), 5, "depth zero shows the background");
}

#[test]
fn sprite_chain_offset_wrap_and_overlap() {
    let mut rig = k1();
    rig.tile(1, SOLID1);
    rig.tile(2, SOLID2);
    rig.write(0x109, 0);
    rig.write(0x101, 4);
    rig.write(0x102, 5);
    rig.write(0x118, 0x80 | 7);
    // Sprite 0 at (20, 10). Sprite 1 chains both axes by (+8, +8). Sprite 2
    // chains only X with an offset that wraps the coordinate.
    rig.sprite(0, 1 | (1 << 11), 20, 10);
    rig.sprite(1, 2 | (1 << 11) | 0x600, 8, 8);
    rig.sprite(2, 1 | (1 << 11) | 0x400, 244, 40);
    let frame = rig.frame();
    assert_eq!(frame[10][20], 4);
    assert_eq!(frame[17][27], 4);
    assert_eq!(frame[18][28], 5, "chained sprite starts at (28, 18)");
    assert_eq!(frame[17][28], 7);
    // Sprite 2: X = 28 + 244 = 272 wraps to 16, Y = 40 absolute.
    assert_eq!(frame[40][16], 4);
    assert_eq!(frame[40][23], 4);
    assert_eq!(frame[40][24], 7);

    // The global offset applies once and does not feed the chain.
    rig.write(0x020, 2);
    rig.write(0x021, 3);
    let frame = rig.frame();
    assert_eq!(frame[13][22], 4);
    assert_eq!(frame[21][30], 5);

    // Coordinates wrap: X = 252 exposes the right edge on the left.
    rig.write(0x020, 0);
    rig.write(0x021, 0);
    rig.sprite(0, 1 | (1 << 11), 252, 100);
    rig.sprite(1, 0, 0, 0);
    rig.sprite(2, 0, 0, 0);
    let frame = rig.frame();
    assert_eq!(frame[100][0], 4);
    assert_eq!(frame[100][3], 4);
    assert_eq!(frame[100][4], 7);

    // Lowest-numbered sprite wins across depths, even when it is behind.
    rig.write(0x109, 6);
    rig.cell(MAP1, 0, 12, 1);
    rig.tile(1, SOLID1);
    rig.sprite(0, 1 | (1 << 11), 0, 96);
    rig.sprite(1, 2 | (3 << 11), 0, 96);
    let frame = rig.frame();
    assert_eq!(
        frame[96][0], 6,
        "plane covers the depth 1 sprite 0, sprite 1 is dropped"
    );
}

#[test]
fn window_clips_and_outside_color_follows_neg() {
    let mut rig = k1();
    rig.tile(1, SOLID1);
    rig.cell(MAP1, 0, 0, 1);
    rig.cell(MAP1, 1, 0, 1);
    rig.write(0x109, 1);
    rig.write(0x118, 0x80);
    rig.write(0x002, 4);
    rig.write(0x003, 0);
    rig.write(0x004, 8);
    rig.write(0x005, 3);
    rig.write(0x012, 6);
    let frame = rig.frame();
    assert_eq!(frame[0][3], 6, "outside");
    assert_eq!(frame[0][4], 1, "inside, plane");
    assert_eq!(frame[0][11], 1);
    assert_eq!(frame[0][12], 6);
    assert_eq!(frame[2][4], 1);
    assert_eq!(frame[3][4], 6);
    rig.write(0x012, 0x80 | 6);
    let frame = rig.frame();
    assert_eq!(frame[0][3], 1, "NEG complements the outside shade");
    assert_eq!(frame[0][4], 6, "and the plane shade");
    // A zero dimension leaves only the fill. A sum above 256 is not clipped
    // below the panel edge.
    rig.write(0x004, 0);
    assert_eq!(rig.frame()[0][5], 1);
    rig.write(0x004, 255);
    rig.write(0x002, 150);
    assert_eq!(rig.frame()[0][155], 7, "background shade 0, complemented");
}

#[test]
fn background_control_modes() {
    let mut rig = k1();
    assert_eq!(rig.frame()[5][5], 0, "the reset value is not enabled");
    for (control, expected) in [(0x80 | 3, 3), (3, 0), (0x40 | 3, 0), (0xc0 | 3, 0)] {
        rig.write(0x118, control);
        assert_eq!(rig.frame()[5][5], expected, "control {control:02x}");
    }
    let mut rig = Rig::new(Kind::K2ge);
    rig.word(0x3e0 + 2 * 3, 0x0345);
    for (control, expected) in [(0x80 | 3, 0x345), (3, 0x345), (0x40 | 3, 0), (0xc0 | 3, 0)] {
        rig.write(0x118, control);
        assert_eq!(rig.frame()[5][5], expected, "K2GE control {control:02x}");
    }
    rig.write(0x7e2, 0x80);
    rig.write(0x118, 3);
    assert_eq!(rig.frame()[5][5], 0x345, "compatibility mode, control 00");
}

#[test]
fn color_native_and_compatibility_palettes() {
    let mut rig = Rig::new(Kind::K2ge);
    rig.tile(1, SOLID2);
    rig.tile(2, SOLID2);
    rig.cell(MAP1, 0, 0, 1 | (5 << 9));
    rig.cell(MAP1, 1, 0, 2 | 0x2000);
    rig.cell(MAP2, 2, 0, 1 | (1 << 9));
    // Native plane 1 palette 5, pixel 2.
    rig.word(0x280 + 2 * (4 * 5 + 2), 0x0123);
    let frame = rig.frame();
    assert_eq!(frame[0][0], 0x0123);
    assert_eq!(frame[0][8], 0, "palette 0 pixel 2 is unwritten black");

    // Compatibility: the shade LUT picks an entry of the two-bank palette.
    rig.write(0x7e2, 0x80);
    rig.write(0x10a, 3);
    rig.write(0x10e, 5);
    rig.word(0x3a0 + 2 * 3, 0x0f00);
    rig.word(0x3a0 + 2 * (8 + 5), 0x00f0);
    let frame = rig.frame();
    assert_eq!(frame[0][0], 0x0f00, "select 0, shade 3");
    assert_eq!(frame[0][8], 0x00f0, "select 1, shade 5");
    assert_eq!(rgb8(Kind::K2ge, 0x0f00), [0, 0, 255]);
    assert_eq!(rgb8(Kind::K2ge, 0x0123), [0x33, 0x22, 0x11]);

    // The background and outside fill use RGB in either mode, and NEG
    // complements each nibble.
    rig.write(0x118, 0x80 | 2);
    rig.word(0x3e0 + 4, 0x0345);
    rig.word(0x3f0 + 2 * 6, 0x0111);
    rig.write(0x012, 6);
    rig.write(0x002, 20);
    let frame = rig.frame();
    assert_eq!(frame[0][30], 0x0345);
    assert_eq!(frame[0][0], 0x0111);
    rig.write(0x012, 0x80 | 6);
    let frame = rig.frame();
    assert_eq!(frame[0][30], 0x0345 ^ 0x0fff);
    assert_eq!(frame[0][0], 0x0111 ^ 0x0fff);
}

#[test]
fn color_sprites_use_their_selector() {
    let mut rig = Rig::new(Kind::K2ge);
    rig.tile(1, SOLID3);
    rig.sprite(4, 1 | (2 << 11), 10, 10);
    rig.write(SELECTORS + 4, 0x37);
    rig.word(0x200 + 2 * (4 * 7 + 3), 0x0888);
    let frame = rig.frame();
    assert_eq!(frame[10][10], 0x0888, "selector bits 3:0, pixel 3");
    assert_eq!(frame[10][18], 0);
}

#[test]
fn line_timing_vblank_and_terminal_line() {
    let mut rig = Rig::new(Kind::K1ge);
    assert_eq!((rig.kge.line(), rig.kge.next), (151, 0));
    rig.step();
    assert_eq!((rig.kge.line(), rig.read(0x010)), (152, 0x40));
    assert!(rig.kge.vint_idle());
    rig.write(0x000, 0xc0);
    assert!(!rig.kge.vint_idle(), "VINT follows the enable immediately");
    let mut ends = Vec::new();
    let mut previous = rig.at;
    for _ in 0..46 {
        rig.step();
        ends.push(rig.at - previous);
        previous = rig.at;
    }
    assert!(ends.iter().all(|&d| d == LINE_TICKS));
    assert_eq!(rig.kge.line(), 198);
    assert!(
        !rig.kge.hint_idle(),
        "the terminal line asserts HBlank at its start"
    );
    rig.step();
    assert_eq!((rig.kge.line(), rig.read(0x010)), (0, 0));
    assert!(rig.kge.vint_idle());
    assert!(rig.kge.hint_idle());
    let start = rig.at;
    rig.step();
    assert_eq!(rig.at - start, DRAW_TICKS);
    assert!(!rig.kge.hint_idle(), "HBlank asserts when drawing ends");
    rig.step();
    assert_eq!(rig.at - start, LINE_TICKS);
    assert!(rig.kge.hint_idle());
    // Line 151 draws but raises no horizontal event.
    rig.start_line(151);
    rig.step();
    assert!(rig.kge.hint_idle());
    rig.step();
    assert_eq!(rig.kge.line(), 152);
}

#[test]
fn terminal_line_changes_frame_length() {
    let mut rig = Rig::new(Kind::K1ge);
    rig.write(0x006, 160);
    rig.start_line(0);
    let first = rig.at;
    rig.start_line(1);
    rig.start_line(0);
    assert_eq!(rig.at - first, 161 * LINE_TICKS);
}

#[test]
fn raster_counters() {
    let mut rig = Rig::new(Kind::K1ge);
    rig.start_line(10);
    let start = rig.at;
    assert_eq!(rig.read(0x009), 10);
    assert_eq!(rig.read(0x008), 128, "515 >> 2 at the first clock");
    rig.at = start + 2 * 100;
    assert_eq!(u32::from(rig.read(0x008)), (515 - 100) >> 2);
    rig.at = start + 2 * 514;
    assert_eq!(rig.read(0x008), 0);
}

#[test]
fn latches_sample_once_when_a_line_starts() {
    let mut rig = k1();
    rig.tile(1, LEFT3);
    for x in 0..32 {
        rig.cell(MAP1, x, 0, 1);
    }
    rig.write(0x10b, 6);
    rig.write(0x118, 0x80);
    rig.write(0x032, 3);
    rig.start_line(0);
    // A write after the sample waits for the next line.
    rig.write(0x032, 5);
    rig.step();
    rig.step();
    assert_eq!(rig.lines.last().unwrap().0, 0);
    let first = rig.lines.last().unwrap().1.clone();
    assert_eq!(first[5], 6, "scroll 3 put the first column at x = 5");
    // Line 1 starts with the new scroll. Line 0 of the next frame too.
    while rig.lines.len() < 2 {
        rig.step();
    }
    assert_eq!(rig.lines.last().unwrap().0, 1);
    assert_eq!(
        rig.lines.last().unwrap().1[3],
        6,
        "scroll 5 shifts to x = 3"
    );

    // Sprites snapshot with the line: a record changed mid-line does not
    // alter it.
    let mut rig = k1();
    rig.tile(1, SOLID1);
    rig.write(0x101, 4);
    rig.write(0x118, 0x80 | 7);
    rig.sprite(0, 1 | (1 << 11), 0, 0);
    rig.start_line(0);
    rig.sprite(0, 0, 0, 0);
    rig.step();
    assert_eq!(rig.lines.last().unwrap().1[0], 4);
}

#[test]
fn immediate_writes_split_a_line_at_the_pixel_clock() {
    let mut rig = k1();
    rig.tile(1, SOLID1);
    for x in 0..32 {
        rig.cell(MAP1, x, 0, 1);
    }
    rig.write(0x109, 1);
    rig.write(0x118, 0x80);
    rig.start_line(0);
    let start = rig.at;
    // Column 80 begins at clock 240, tick 480.
    rig.at = start + 480;
    rig.write(0x109, 2);
    rig.step();
    let line = rig.lines.last().unwrap().1.clone();
    assert_eq!(line[79], 1);
    assert_eq!(line[80], 2);
    assert_eq!(line[159], 2);
}

#[test]
fn restored_state_matches_a_straight_run() {
    // The scalar state is plain data, so a copy at any event resumes
    // identically.
    let mut a = k1();
    a.tile(1, SOLID1);
    a.cell(MAP1, 3, 2, 1);
    a.write(0x109, 3);
    a.start_line(20);
    let mut b = Rig {
        kge: a.kge,
        vram: a.vram.clone(),
        kind: a.kind,
        at: a.at,
        lines: a.lines.clone(),
    };
    assert!(b.kge.valid_at(b.at + 1, b.kind));
    for _ in 0..600 {
        a.step();
        b.step();
    }
    assert_eq!(a.lines, b.lines);
    assert!(a.lines.len() > HEIGHT);
}

#[test]
fn state_validation_rejects_impossible_phases() {
    let rig = Rig::new(Kind::K2ge);
    assert!(rig.kge.valid_at(0, Kind::K2ge));
    let mut bad = rig.kge;
    bad.next = LINE_TICKS;
    assert!(!bad.valid_at(0, Kind::K2ge), "next beyond the line length");
    let mut rig = Rig::new(Kind::K1ge);
    rig.start_line(40);
    assert!(rig.kge.valid_at(rig.at + 1, Kind::K1ge));
    assert!(!rig.kge.valid_at(rig.kge.next + 1, Kind::K1ge));
    assert_eq!(WIDTH, 160);
}
