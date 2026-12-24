// SPDX-License-Identifier: MPL-2.0
//! Whole parameter streams and the object lists they must give. The set-up is
//! the example of the system architecture document that sends the lists in two
//! passes (§3.7.1.2 to §3.7.1.4). Its addresses are used as they are printed.
use top_holly::core_regs::{
    CoreRegs, TA_ALLOC_CTRL, TA_GLOB_TILE_CLIP, TA_ISP_BASE, TA_ISP_LIMIT, TA_ITP_CURRENT,
    TA_NEXT_OPB, TA_NEXT_OPB_INIT, TA_OL_BASE, TA_OL_LIMIT,
};
use top_holly::sb::{Interrupts, SB_ISTERR, SB_ISTNRM, error};
use top_holly::ta_bin::TileAccelerator;
use top_holly::vram::{self, Path};

const POLYGON: u32 = 0x8080_0000;
const VOLUME: u32 = 0x8100_0000;
const VERTEX: u32 = 0xE000_0000;
const LAST: u32 = 0xF000_0000;
/// Strip length 2 in the control word.
const PAIRS: u32 = 1 << 18;
const END: u32 = 0xF000_0000;
const LINK: u32 = 0xE000_0000;
const UNTOUCHED: u32 = 0xEEEE_EEEE;

const OPAQUE: u32 = 0;
const OPAQUE_VOLUME: u32 = 1;
const TRANSLUCENT: u32 = 2;
const TRANSLUCENT_VOLUME: u32 = 3;
const PUNCH_THROUGH: u32 = 4;

/// List pointers of the tile in column 0 and row 1, in the order of the list
/// types.
const FIRST_PASS: [u32; 5] = [
    0x0020_0080,
    0x0020_0140,
    0x0020_0200,
    0x0020_02C0,
    0x0020_0380,
];
/// Words of a block in the first pass.
const BLOCK: [u32; 5] = [16, 8, 16, 8, 16];
/// An object entry with offset 0: one triangle with a colour, or two triangles
/// of a strip.
const TRIANGLE: u32 = 0x8020_0000;
const STRIP: u32 = 0x6020_0000;
/// Offset of the first parameters in words from 200000.
const PARAMETERS: u32 = 0x2_0000;

struct Bench {
    ta: TileAccelerator,
    regs: CoreRegs,
    memory: Vec<u8>,
    irq: Interrupts,
}

impl Bench {
    fn new() -> Self {
        let mut regs = CoreRegs::power_on();
        for (register, value) in [
            (TA_OL_BASE, 0x0020_0000),
            (TA_OL_LIMIT, 0x0027_FFE0),
            (TA_ISP_BASE, 0x0028_0000),
            (TA_ISP_LIMIT, 0x0030_0000),
            (TA_GLOB_TILE_CLIP, 0x0001_0001),
            (TA_ALLOC_CTRL, 0x0002_1212),
            (TA_NEXT_OPB_INIT, 0x0020_0600),
        ] {
            regs.write(register, value);
        }
        let mut ta = TileAccelerator::new();
        ta.list_init(&mut regs);
        Self {
            ta,
            regs,
            memory: vec![0xEE; vram::SIZE as usize],
            irq: Interrupts::default(),
        }
    }

    /// The second pass: opaque and punch-through polygons.
    fn second_pass(&mut self) {
        self.regs.write(TA_OL_BASE, 0x0020_0400);
        self.regs.write(TA_ALLOC_CTRL, 0x0002_0002);
        self.ta.list_continue();
    }

    fn send(&mut self, units: &[[u32; 8]]) {
        for unit in units {
            self.ta
                .feed(unit, &mut self.regs, &mut self.memory[..], &mut self.irq);
        }
    }

    /// A list with `count` strips in the tile at `corner`.
    fn list(&mut self, kind: u32, corner: [f32; 2], count: usize) {
        self.send(&[[POLYGON | PAIRS | kind << 24, 0, 0, 0, 0, 0, 0, 0]]);
        for _ in 0..count {
            self.send(&strip(corner));
        }
        self.send(&[[0; 8]]);
    }

    fn word(&self, address: u32) -> u32 {
        u32::from_le_bytes(vram::read(&self.memory, Path::Narrow, address))
    }

    fn words<const N: usize>(&self, address: u32) -> [u32; N] {
        let mut words = [0; N];
        for (address, word) in (address..).step_by(4).zip(&mut words) {
            *word = self.word(address);
        }
        words
    }

    fn errors(&self) -> u32 {
        self.irq.read(SB_ISTERR).unwrap()
    }
}

fn vertex(pcw: u32, x: f32, y: f32) -> [u32; 8] {
    [pcw, x.to_bits(), y.to_bits(), 1.0f32.to_bits(), 0, 0, 7, 0]
}

/// Two triangles: 19 stored words when pieces of two are allowed.
fn strip([x, y]: [f32; 2]) -> [[u32; 8]; 4] {
    [
        vertex(VERTEX, x, y),
        vertex(VERTEX, x, y + 9.0),
        vertex(VERTEX, x + 5.0, y),
        vertex(LAST, x + 5.0, y + 9.0),
    ]
}

/// A volume triangle inside the tile in column 0 and row 1.
fn volume(kind: u32) -> [[u32; 8]; 3] {
    let [x, y, z] = [1.0f32, 40.0, 1.0].map(f32::to_bits);
    let right = 9.0f32.to_bits();
    [
        [VOLUME | kind << 24, 0, 0, 0, 0, 0, 0, 0],
        [LAST, x, y, z, right, y, z, x],
        [50.0f32.to_bits(), z, 0, 0, 0, 0, 0, 0],
    ]
}

const LOWER_LEFT: [f32; 2] = [1.0, 40.0];
const UPPER_RIGHT: [f32; 2] = [40.0, 1.0];

#[test]
fn five_lists_in_any_order() {
    let mut bench = Bench::new();
    bench.list(PUNCH_THROUGH, LOWER_LEFT, 1);
    bench.list(OPAQUE, LOWER_LEFT, 2);
    bench.send(&volume(TRANSLUCENT_VOLUME));
    bench.send(&[[0; 8]]);
    bench.list(TRANSLUCENT, LOWER_LEFT, 1);
    bench.send(&volume(OPAQUE_VOLUME));
    bench.send(&[[0; 8]]);

    // Parameters follow each other in the order of the stream: 19 words for a
    // strip and 12 for a volume triangle, which has nothing after X, Y and Z.
    let strip = STRIP + PARAMETERS;
    let volume = 0x8000_0000 + PARAMETERS;
    let [
        opaque,
        opaque_volume,
        translucent,
        translucent_volume,
        punch_through,
    ] = FIRST_PASS;
    assert_eq!(bench.words(punch_through), [strip, END, UNTOUCHED]);
    assert_eq!(bench.words(opaque), [strip + 19, strip + 38, END]);
    assert_eq!(bench.words(translucent_volume), [volume + 57, END]);
    assert_eq!(bench.words(translucent), [strip + 69, END]);
    assert_eq!(bench.words(opaque_volume), [volume + 88, END]);
    assert_eq!(bench.regs.read(TA_ITP_CURRENT), 0x0028_0000 + 4 * 100);
    // The other three tiles have empty lists.
    for (pointer, block) in FIRST_PASS.into_iter().zip(BLOCK) {
        for tile in [0, 1, 3] {
            let address = pointer + 4 * block * tile - 4 * block * 2;
            assert_eq!(bench.words(address), [END, UNTOUCHED], "{address:X}");
        }
    }
    // The five list interrupts, and no error.
    let lists = 0xF << 7 | 1 << 21;
    assert_eq!(bench.irq.read(SB_ISTNRM).unwrap() & 0x3FFF_FFFF, lists);
    assert_eq!(bench.errors(), 0);
}

#[test]
fn the_second_pass_goes_on_behind_the_first() {
    let mut bench = Bench::new();
    // One strip more than the 15 entries of a block.
    bench.list(OPAQUE, LOWER_LEFT, 16);
    let strip = |n: u32| STRIP + PARAMETERS + 19 * n;
    let [opaque, ..] = FIRST_PASS;
    let first: [u32; 16] = bench.words(opaque);
    assert_eq!(first[14..], [strip(14), LINK | 0x0020_0600]);
    assert_eq!(bench.words(0x0020_0600), [strip(15), END]);
    assert_eq!(bench.regs.read(TA_NEXT_OPB), 0x0020_0640 / 4);

    bench.second_pass();
    assert_eq!(bench.regs.read(TA_NEXT_OPB), 0x0020_0640 / 4);
    assert_eq!(bench.regs.read(TA_ITP_CURRENT), 0x0028_0000 + 4 * 19 * 16);
    // The same list types may come again.
    bench.list(OPAQUE, LOWER_LEFT, 17);
    bench.list(PUNCH_THROUGH, UPPER_RIGHT, 1);
    // Opaque blocks from 200400, punch-through blocks right behind the four.
    let second: [u32; 16] = bench.words(0x0020_0480);
    assert_eq!(second[0], strip(16));
    assert_eq!(second[14..], [strip(30), LINK | 0x0020_0640]);
    assert_eq!(bench.words(0x0020_0640), [strip(31), strip(32), END]);
    assert_eq!(bench.words(0x0020_0540), [strip(33), END]);
    for empty in [0x0020_0400, 0x0020_0440, 0x0020_04C0, 0x0020_0500] {
        assert_eq!(bench.words(empty), [END, UNTOUCHED], "{empty:X}");
    }
    // The lists of the first pass stay.
    assert_eq!(bench.words(opaque), first);
    assert_eq!(bench.words(0x0020_0600), [strip(15), END]);
    assert_eq!(bench.errors(), 0);
}

#[test]
fn a_pass_starts_with_a_fresh_input() {
    let mut bench = Bench::new();
    // Pieces of two triangles, then a list that ends inside a strip.
    bench.list(OPAQUE, LOWER_LEFT, 1);
    bench.send(&[
        [POLYGON | TRANSLUCENT << 24, 0, 0, 0, 0, 0, 0, 0],
        vertex(VERTEX, 1.0, 40.0),
        [0; 8],
    ]);
    assert_eq!(bench.errors(), 1 << error::TA_ILLEGAL_PARAMETER);
    bench.second_pass();
    // The group bit is clear, and strips are single triangles again.
    bench.send(&[[0x8000_0000, 0, 0, 0, 0, 0, 0, 0]]);
    bench.send(&strip(LOWER_LEFT));
    // Two triangles in one array entry, behind the 19 words of the first pass.
    let entry = TRIANGLE + PARAMETERS + 19 + 0x0200_0000;
    assert_eq!(bench.words(0x0020_0480), [entry, END]);
    assert_eq!(
        bench.regs.read(TA_ITP_CURRENT),
        0x0028_0000 + 4 * (19 + 2 * 15)
    );
}
