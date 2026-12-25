// SPDX-License-Identifier: MPL-2.0
//! Output stage of the tile accelerator. The expected words are built by hand
//! from the layouts of the system architecture document and the quirks of
//! `ta_bin.rs`, which cites the measurements.
use top_holly::core_regs::{
    CoreRegs, TA_ALLOC_CTRL, TA_GLOB_TILE_CLIP, TA_ISP_BASE, TA_ISP_LIMIT, TA_ITP_CURRENT,
    TA_NEXT_OPB, TA_NEXT_OPB_INIT, TA_OL_BASE, TA_OL_LIMIT,
};
use top_holly::sb::{Interrupts, SB_ISTERR, error};
use top_holly::ta_bin::TileAccelerator;
use top_holly::vram::{self, Path};

const POLYGON: u32 = 0x8080_0000;
const SPRITE: u32 = 0xA000_0000;
const VOLUME: u32 = 0x8100_0000;
const VERTEX: u32 = 0xE000_0000;
const LAST: u32 = 0xF000_0000;
/// Strip lengths 2 and 4 in the control word.
const PAIRS: u32 = 1 << 18;
const FOURS: u32 = 2 << 18;
const END: u32 = 0xF000_0000;
const UNTOUCHED: u32 = 0xEEEE_EEEE;

const PARAMETERS: u32 = 0x0010_0000;
const LISTS: u32 = 0x0020_0000;
const OVERFLOW: u32 = 0x0030_0000;
const COLUMNS: u32 = 20;
const ROWS: u32 = 15;

struct Bench {
    ta: TileAccelerator,
    regs: CoreRegs,
    memory: Vec<u8>,
    irq: Interrupts,
}

impl Bench {
    /// A 640 by 480 grid, blocks of 8 words, growth toward higher addresses.
    fn new() -> Self {
        Self::with(&[])
    }

    fn with(changes: &[(u32, u32)]) -> Self {
        let mut regs = CoreRegs::power_on();
        let usual = [
            (TA_GLOB_TILE_CLIP, ((ROWS - 1) << 16) | (COLUMNS - 1)),
            (TA_ALLOC_CTRL, 0x0001_1111),
            (TA_ISP_BASE, PARAMETERS),
            (TA_ISP_LIMIT, PARAMETERS + 0x1_0000),
            (TA_OL_BASE, LISTS),
            (TA_OL_LIMIT, OVERFLOW + 0x1_0000),
            (TA_NEXT_OPB_INIT, OVERFLOW),
        ];
        for &(register, value) in usual.iter().chain(changes) {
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

    fn unit(&mut self, unit: [u32; 8]) {
        self.ta
            .feed(&unit, &mut self.regs, &mut self.memory[..], &mut self.irq);
    }

    fn global(&mut self, pcw: u32) {
        self.unit([pcw, 0xE000_0000, 0x22, 0x33, 0, 0, 0, 0]);
    }

    fn vertex(&mut self, pcw: u32, x: f32, y: f32, colour: u32) {
        let (x, y) = (x.to_bits(), y.to_bits());
        self.unit([pcw, x, y, 1.0f32.to_bits(), 0, 0, colour, 0]);
    }

    /// An untextured strip with packed colours 1, 2, 3 and so on.
    fn strip(&mut self, points: &[(f32, f32)]) {
        for (n, &(x, y)) in (1u32..).zip(points) {
            let pcw = if n as usize == points.len() {
                LAST
            } else {
                VERTEX
            };
            self.vertex(pcw, x, y, n);
        }
    }

    fn end(&mut self) {
        self.unit([0; 8]);
    }

    fn words(&self, address: u32, count: u32) -> Vec<u32> {
        (0..count)
            .map(|n| u32::from_le_bytes(vram::read(&self.memory, Path::Narrow, address + 4 * n)))
            .collect()
    }

    /// The block of a tile of list type `list`.
    fn tile(&self, list: u32, x: u32, y: u32) -> Vec<u32> {
        self.words(LISTS + 32 * (COLUMNS * (ROWS * list + y) + x), 8)
    }

    /// Entries of a tile's first block up to the end mark.
    fn entries(&self, x: u32, y: u32) -> Vec<u32> {
        let block = self.tile(0, x, y);
        block.into_iter().take_while(|&word| word != END).collect()
    }

    /// Everything stored in the parameter area.
    fn stored(&self) -> Vec<u32> {
        let end = self.regs.read(TA_ITP_CURRENT);
        self.words(PARAMETERS, (end - PARAMETERS) / 4)
    }

    fn errors(&self) -> u32 {
        self.irq.read(SB_ISTERR).unwrap()
    }
}

/// X, Y, Z and a colour as they are stored.
fn point(x: f32, y: f32, colour: u32) -> [u32; 4] {
    [x.to_bits(), y.to_bits(), 1.0f32.to_bits(), colour]
}

const SMALL: [(f32, f32); 3] = [(1.0, 1.0), (30.0, 1.0), (1.0, 30.0)];

#[test]
fn a_triangle_is_stored_and_listed_in_its_tile() {
    let mut bench = Bench::new();
    bench.global(POLYGON);
    assert_eq!(bench.tile(0, 0, 0)[..2], [END, UNTOUCHED]);
    assert_eq!(bench.tile(0, 19, 14)[..2], [END, UNTOUCHED]);
    assert_eq!(bench.tile(1, 0, 0)[0], UNTOUCHED);
    bench.strip(&SMALL);
    // The texture control word is dropped: the polygon has no texture.
    let mut expected = vec![0xE020_0000, 0x22, 0];
    expected.extend(point(1.0, 1.0, 1));
    expected.extend(point(30.0, 1.0, 2));
    expected.extend(point(1.0, 30.0, 3));
    assert_eq!(bench.stored(), expected);
    // One word after X, Y and Z: skip 1.
    assert_eq!(bench.tile(0, 0, 0)[..3], [0x8020_0000, END, UNTOUCHED]);
    assert_eq!(bench.entries(1, 0), []);
    assert_eq!(bench.errors(), 0);
}

#[test]
fn the_bounding_box_selects_the_tiles() {
    let mut bench = Bench::new();
    bench.global(POLYGON);
    // 32.0 is the first pixel of the next tile.
    bench.strip(&[(31.9, 33.0), (64.0, 33.0), (31.9, 63.9)]);
    for x in 0..=2 {
        assert_eq!(bench.entries(x, 1), [0x8020_0000]);
        assert_eq!(bench.entries(x, 0), []);
        assert_eq!(bench.entries(x, 2), []);
    }
    assert_eq!(bench.entries(3, 1), []);
    // More than one tile: bit 21 is clear.
    assert_eq!(bench.stored()[0], 0xE000_0000);
}

#[test]
fn coordinates_outside_the_grid_are_cut() {
    let mut bench = Bench::new();
    bench.global(POLYGON);
    bench.strip(&[(-5.0, 470.0), (f32::NEG_INFINITY, 1.0e30), (10.0, 470.0)]);
    assert_eq!(bench.entries(0, 14), [0x8020_0000]);
    assert_eq!(bench.entries(0, 13), []);
    assert_eq!(bench.stored()[0], 0xE020_0000);
    // Nothing visible: nothing stored.
    let before = bench.regs.read(TA_ITP_CURRENT);
    bench.strip(&[(-1.0, 1.0), (-0.5, 1.0), (-1.0, 9.0)]);
    bench.strip(&[(640.0, 1.0), (f32::INFINITY, 1.0), (700.0, 9.0)]);
    assert_eq!(bench.regs.read(TA_ITP_CURRENT), before);
}

#[test]
fn arrays_count_up_to_sixteen() {
    let mut bench = Bench::new();
    bench.global(POLYGON);
    for _ in 0..17 {
        bench.strip(&SMALL);
    }
    // 15 words per triangle.
    assert_eq!(bench.entries(0, 0), [0x9E20_0000, 0x8020_0000 + 16 * 15]);
}

#[test]
fn an_array_needs_the_previous_triangle_in_the_same_tile() {
    let mut bench = Bench::new();
    bench.global(POLYGON);
    bench.strip(&SMALL);
    bench.strip(&[(33.0, 1.0), (60.0, 1.0), (33.0, 30.0)]);
    bench.strip(&SMALL);
    assert_eq!(bench.entries(0, 0), [0x8020_0000, 0x8020_001E]);
    assert_eq!(bench.entries(1, 0), [0x8020_000F]);
}

#[test]
fn a_strip_marks_the_triangles_of_each_tile() {
    let mut bench = Bench::new();
    bench.global(POLYGON | FOURS);
    // Triangles 0 and 1 touch column 0, all but triangle 0 touch column 1.
    bench.strip(&[
        (1.0, 1.0),
        (1.0, 30.0),
        (20.0, 1.0),
        (40.0, 30.0),
        (50.0, 1.0),
        (60.0, 30.0),
    ]);
    // Bits 30 to 27 are triangles 0 to 3; triangle 2 starts at x = 20.
    assert_eq!(bench.entries(0, 0), [0x7020_0000]);
    assert_eq!(bench.entries(1, 0), [0x3820_0000]);
}

#[test]
fn single_triangles_of_a_strip_keep_their_winding() {
    let mut bench = Bench::new();
    bench.global(POLYGON);
    bench.strip(&[(1.0, 1.0), (1.0, 9.0), (5.0, 1.0), (5.0, 9.0), (9.0, 1.0)]);
    let stored = bench.stored();
    let colours: Vec<_> = stored.chunks(15).map(|t| [t[6], t[10], t[14]]).collect();
    assert_eq!(colours, [[1, 2, 3], [3, 2, 4], [3, 4, 5]]);
    assert_eq!(bench.entries(0, 0), [0x8420_0000]);
}

#[test]
fn longer_pieces_share_two_vertices_and_the_length_stays() {
    let mut bench = Bench::new();
    bench.global(POLYGON | PAIRS);
    // Without the group bit the length field is ignored.
    bench.global(0x8000_0000 | FOURS);
    let points = [(1.0, 1.0), (1.0, 9.0), (5.0, 1.0), (5.0, 9.0), (9.0, 1.0)];
    bench.strip(&points);
    // Four vertices, then a rest of one triangle.
    let stored = bench.stored();
    assert_eq!(stored.len(), 19 + 15);
    assert_eq!(
        [stored[19 + 6], stored[19 + 10], stored[19 + 14]],
        [3, 4, 5]
    );
    assert_eq!(bench.entries(0, 0), [0x6020_0000, 0x8020_0013]);
}

#[test]
fn texture_words_follow_the_control_bits() {
    let mut bench = Bench::new();
    // Shadow, texture, offset, Gouraud, 16-bit U and V.
    bench.global(POLYGON | 0x8F);
    for pcw in [VERTEX, VERTEX, LAST] {
        bench.unit([pcw, 0, 0, 0, 0x3F80_4000, 0xBAD, 0xAABB_CCDD, 0x1122_3344]);
    }
    let stored = bench.stored();
    assert_eq!(stored[..3], [0xE3E0_0000, 0x22, 0x33]);
    let words = [0x3F80_4000, 0xAABB_CCDD, 0x1122_3344];
    assert_eq!(stored[6..9], words);
    assert_eq!(stored.len(), 3 + 3 * 6);
    // Skip 3 and the shadow bit.
    assert_eq!(bench.entries(0, 0), [0x8160_0000]);
}

#[test]
fn two_volumes_store_both_sets() {
    let mut bench = Bench::new();
    bench.unit([POLYGON | 0xC8, 0xE000_0000, 1, 2, 3, 4, 0, 0]);
    for pcw in [VERTEX, VERTEX, LAST] {
        bench.unit([pcw, 0, 0, 0, 10, 11, 12, 13]);
        bench.unit([20, 21, 22, 23, 0, 0, 0, 0]);
    }
    let stored = bench.stored();
    assert_eq!(stored[..5], [0xE220_0000, 1, 2, 3, 4]);
    assert_eq!(stored[8..14], [10, 11, 12, 20, 21, 22]);
    assert_eq!(stored.len(), 5 + 3 * 9);
    assert_eq!(bench.entries(0, 0), [0x8160_0000]);
}

#[test]
fn floating_colours_are_packed() {
    let mut bench = Bench::new();
    bench.global(POLYGON | 0x10);
    let f = f32::to_bits;
    bench.unit([VERTEX, 0, 0, 0, f(1.0), f(0.5), f(0.0), f(-1.0)]);
    bench.unit([VERTEX, 0, 0, 0, f(0.25), f(9.0), f(0.001), f(0.3)]);
    let (inf, nan) = (f(f32::INFINITY), 0x7FC0_0000);
    bench.unit([LAST, 0, 0, 0, inf, nan, nan | 0x8000_0000, 0xFF80_0000]);
    let stored = bench.stored();
    // 256 * 0.3 is 76.8.
    assert_eq!([stored[6], stored[10]], [0xFF7F_0000, 0x3FFF_004B]);
    assert_eq!(stored[14], 0xFFFF_0000);
}

#[test]
fn intensity_scales_the_face_colour() {
    let mut bench = Bench::new();
    let f = f32::to_bits;
    // Face colour FF, FF, 7F, 3F.
    let face = [f(1.0), f(1.0), f(0.5), f(0.25)];
    bench.unit([POLYGON | 0x20, 0, 0, 0, face[0], face[1], face[2], face[3]]);
    for (pcw, i) in [(VERTEX, 0.5), (VERTEX, 0.0), (LAST, 2.0)] {
        bench.vertex(pcw, 0.0, 0.0, f(i));
    }
    // The next polygon asks for the previous face colour, in the next frame.
    let first = bench.stored();
    bench.ta.list_init(&mut bench.regs);
    bench.global(POLYGON | 0x30);
    bench.strip(&SMALL);
    let colours = [first[6], first[10], first[14]];
    assert_eq!(colours, [0xFF7F_3F1F, 0xFF00_0000, 0xFFFF_7F3F]);
    // The strip helper sends tiny numbers, which are intensity 0.
    assert_eq!(bench.stored()[6], 0xFF00_0000);
}

#[test]
fn a_sprite_is_a_quad_with_its_colour_on_the_third_corner() {
    let mut bench = Bench::new();
    bench.unit([SPRITE | 0xC, 0, 0x22, 0x33, 0xAAAA, 0xBBBB, 0, 0]);
    for _ in 0..2 {
        bench.unit([LAST, 0, 0, 1, 0x4000_0000, 0, 2, 0x4000_0000]);
        bench.unit([0x4000_0000, 3, 0, 0x4000_0000, 0, 70, 71, 72]);
    }
    let two = 0x4000_0000;
    let stored = bench.stored();
    assert_eq!(stored[..3], [0x0360_0000, 0x22, 0x33]);
    assert_eq!(stored[3..9], [0, 0, 1, 70, 0, 0]);
    assert_eq!(stored[9..15], [two, 0, 2, 71, 0, 0]);
    assert_eq!(stored[15..21], [two, two, 3, 72, 0xAAAA, 0xBBBB]);
    assert_eq!(stored[21..27], [0, two, 0, 0, 0, 0]);
    // Two quads in one entry.
    assert_eq!(bench.entries(0, 0), [0xA260_0000]);
}

#[test]
fn a_modifier_volume_stores_bare_triangles() {
    let mut bench = Bench::new();
    bench.unit([VOLUME, 0x2000_0000, 9, 9, 9, 9, 9, 9]);
    bench.unit([LAST, 0, 0, 1, 0x4000_0000, 0, 2, 0x4000_0000]);
    bench.unit([0x4000_0000, 3, 9, 9, 9, 9, 9, 9]);
    let two = 0x4000_0000;
    let expected = [0x2020_0000, 0, 0, 0, 0, 1, two, 0, 2, two, two, 3];
    assert_eq!(bench.stored(), expected);
    assert_eq!(bench.tile(1, 0, 0)[..2], [0x8000_0000, END]);
}

#[test]
fn the_user_clip_keeps_or_removes_tiles() {
    let wide = [(1.0, 1.0), (90.0, 1.0), (1.0, 90.0)];
    for (field, kept) in [(1u32, true), (2, true), (3, false)] {
        let mut bench = Bench::new();
        bench.unit([0x2000_0000, 0, 0, 0, 1, 1, 1, 2]);
        // The group bit is clear.
        bench.global(0x8000_0000 | (field << 16));
        bench.strip(&wide);
        for (x, y) in (0..3).flat_map(|y| (0..3).map(move |x| (x, y))) {
            let in_clip = x == 1 && y >= 1;
            let listed = !bench.entries(x, y).is_empty();
            assert_eq!(listed, in_clip == kept, "field {field}, tile {x}, {y}");
        }
        // A triangle in tile 0, 0 is stored only when tiles outside count.
        let before = bench.stored().len();
        bench.strip(&SMALL);
        assert_eq!(bench.stored().len() == before, kept);
    }
}

/// Fills tile 0, 0 with entries that cannot be counted together.
fn fill(bench: &mut Bench, entries: usize) {
    bench.global(POLYGON | PAIRS);
    for _ in 0..entries {
        bench.strip(&[(1.0, 1.0), (1.0, 9.0), (5.0, 1.0), (5.0, 9.0)]);
    }
}

/// Entry `n` of [`fill`]: 19 words each.
fn filled(n: u32) -> u32 {
    0x6020_0000 + 19 * n
}

#[test]
fn a_full_block_links_to_a_new_one() {
    for (alloc, limit, block, next) in [
        (0x0001_1111, OVERFLOW + 0x1000, OVERFLOW, OVERFLOW + 0x20),
        (0x0011_1111, 0x1000, OVERFLOW - 0x20, OVERFLOW - 0x40),
    ] {
        let mut bench = Bench::with(&[(TA_ALLOC_CTRL, alloc), (TA_OL_LIMIT, limit)]);
        fill(&mut bench, 7);
        assert_eq!(bench.tile(0, 0, 0)[7], END);
        fill(&mut bench, 1);
        let block_words = bench.tile(0, 0, 0);
        assert_eq!(block_words[6..], [filled(6), 0xE000_0000 | block]);
        assert_eq!(bench.words(block, 3), [filled(7), END, UNTOUCHED]);
        assert_eq!(bench.regs.read(TA_NEXT_OPB) * 4, next);
        assert_eq!(bench.errors(), 0);
    }
}

#[test]
fn blocks_of_a_larger_list_do_not_overlap() {
    // Opaque blocks of 8 words, translucent blocks of 16, downward.
    let changes = [(TA_ALLOC_CTRL, 0x0010_0201), (TA_OL_LIMIT, 0x1000)];
    let mut bench = Bench::with(&changes);
    bench.global(POLYGON | PAIRS | 0x0200_0000);
    for _ in 0..=(15 + 15) {
        bench.strip(&[(1.0, 1.0), (1.0, 9.0), (5.0, 1.0), (5.0, 9.0)]);
    }
    let link = |address: u32| bench.words(address + 60, 1)[0];
    let first = OVERFLOW - 64;
    assert_eq!(link(LISTS + 32 * COLUMNS * ROWS), 0xE000_0000 | first);
    assert_eq!(link(first), 0xE000_0000 | (first - 64));
}

#[test]
fn the_object_list_limit_stops_new_blocks() {
    let run = |blocks: u32, entries| {
        let mut bench = Bench::with(&[(TA_OL_LIMIT, OVERFLOW + 32 * blocks)]);
        fill(&mut bench, entries);
        bench
    };
    let overflow = 1 << error::TA_OBJECT_LIST_OVERFLOW;
    // No room: the linked block is empty and later entries are lost.
    let bench = run(0, 12);
    assert_eq!(bench.tile(0, 0, 0)[7], 0xE000_0000 | OVERFLOW);
    assert_eq!(bench.words(OVERFLOW, 2), [END, UNTOUCHED]);
    // One block is used again and again, without the interrupt.
    let bench = run(1, 7 + 7 + 2);
    assert_eq!(bench.errors(), 0);
    let block = bench.words(OVERFLOW, 9);
    assert_eq!(block[..4], [filled(14), filled(15), END, filled(10)]);
    assert_eq!(block[7..], [0xE000_0000 | OVERFLOW, UNTOUCHED]);
    // The interrupt comes when one block is left.
    assert_eq!(run(2, 7).errors(), 0);
    assert_eq!(run(2, 8).errors(), overflow);
    assert_eq!(run(3, 8).errors(), 0);
}

#[test]
fn a_limit_on_the_wrong_side_disables_the_lists() {
    for (limit, mark) in [(LISTS, END), (LISTS - 32, UNTOUCHED)] {
        let mut bench = Bench::with(&[(TA_OL_LIMIT, limit)]);
        bench.global(POLYGON);
        bench.strip(&SMALL);
        assert_eq!(bench.tile(0, 0, 0)[0], mark);
        assert_eq!(bench.stored().len(), 15);
        assert_eq!(bench.errors(), 0);
    }
}

#[test]
fn the_parameter_limit_cuts_the_data() {
    let mut bench = Bench::with(&[(TA_ISP_LIMIT, PARAMETERS + 4 * 20)]);
    bench.global(POLYGON | PAIRS);
    bench.strip(&SMALL);
    bench.strip(&SMALL);
    bench.strip(&SMALL);
    // The second triangle has five words and an entry, the third nothing.
    assert_eq!(bench.words(PARAMETERS + 4 * 19, 2)[1], UNTOUCHED);
    assert_eq!(bench.entries(0, 0), [0x8220_0000]);
    assert_eq!(bench.errors(), 1 << error::TA_PARAMETER_OVERFLOW);
}

#[test]
fn errors_inside_a_strip() {
    let illegal = 1 << error::TA_ILLEGAL_PARAMETER;
    // Too short.
    let mut bench = Bench::new();
    bench.global(POLYGON);
    bench.strip(&SMALL[..2]);
    assert_eq!((bench.stored().len(), bench.errors()), (0, illegal));
    bench.strip(&SMALL);
    assert_eq!(bench.stored().len(), 15);

    // A new polygon fills the strip with its last vertex and hides the rest
    // of the list.
    let mut bench = Bench::new();
    bench.global(POLYGON | PAIRS);
    bench.vertex(VERTEX, 1.0, 1.0, 1);
    bench.vertex(VERTEX, 9.0, 1.0, 2);
    bench.global(POLYGON);
    assert_eq!(bench.errors(), illegal);
    bench.strip(&SMALL);
    let stored = bench.stored();
    assert_eq!(stored.len(), 19);
    assert_eq!(
        [stored[6], stored[10], stored[14], stored[18]],
        [1, 2, 2, 2]
    );
    bench.end();
    bench.global(POLYGON | 0x0200_0000);
    bench.strip(&SMALL);
    assert_eq!(bench.stored().len(), 19 + 15);

    // A clip or an object list set raises the interrupt, and the strip goes on.
    for unit in [0x2000_0000, 0x4000_0000] {
        let mut bench = Bench::new();
        bench.global(POLYGON);
        bench.vertex(VERTEX, 1.0, 1.0, 1);
        bench.unit([unit, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(bench.errors(), illegal);
        bench.strip(&SMALL[1..]);
        assert_eq!(bench.stored().len(), 15);
    }

    // An end of list stops the tile accelerator until the next frame.
    let mut bench = Bench::new();
    bench.global(POLYGON);
    bench.vertex(VERTEX, 1.0, 1.0, 1);
    bench.end();
    assert_eq!(bench.errors(), illegal);
    bench.global(POLYGON);
    bench.strip(&SMALL);
    assert_eq!(bench.stored().len(), 0);
    bench.ta.list_init(&mut bench.regs);
    bench.global(POLYGON);
    bench.strip(&SMALL);
    assert_eq!(bench.stored().len(), 15);
}

#[test]
fn parameters_past_the_memory_do_not_wrap() {
    let mut bench = Bench::with(&[(TA_ISP_BASE, 0x007F_FFF8), (TA_ISP_LIMIT, 0)]);
    bench.global(POLYGON);
    bench.strip(&SMALL);
    assert_eq!(bench.words(0x007F_FFF8, 2), [0xE020_0000, 0x22]);
    assert_eq!(bench.words(0, 1), [UNTOUCHED]);
    assert_eq!(bench.regs.read(TA_ITP_CURRENT), 0x007F_FFF8 + 60);
    // Offsets count from the start of the megabyte.
    assert_eq!(bench.entries(0, 0), [0x8020_0000 | 0x3_FFFE]);
}

#[test]
fn nothing_is_accepted_before_the_first_list_init() {
    let mut bench = Bench::new();
    bench.ta = TileAccelerator::new();
    bench.global(POLYGON);
    bench.strip(&SMALL);
    assert_eq!(bench.stored().len(), 0);
    assert_eq!(bench.tile(0, 0, 0)[0], UNTOUCHED);
}
