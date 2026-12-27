// SPDX-License-Identifier: MPL-2.0
//! Board-contract fixtures for the shared chip (I-NG-SHARE1, #872).
//!
//! Every expected value below is written out by hand from the spec in the crate
//! header (sections 4, 5.1 and 5.2), in raw ticks, with no call into the chip
//! or a derived constant. Neo Geo CD uses 294 ticks per master clock, so one
//! dot is 1,176 ticks, one line 451,584 and one field 119,218,176. A board
//! slot label counts master clocks, so a label `c` is `c * 294` ticks here.
//!
//! The raster origin is the field cut at physical line 248. The spec places the
//! `VBlank` request on line 249 at label 58 and the animation tick on line 8 at
//! label 58, which is 1 and 24 lines after the cut.
extern crate alloc;

use super::*;
use alloc::{boxed::Box, vec};
use top_time::{DomainId, ForeignDomain, Time};

const DOT: u64 = 1_176;
const LINE: u64 = 451_584;
const MASTER: u64 = 294;
const VBLANK_SLOT: u64 = LINE + 58 * MASTER;
const ANIMATION_SLOT: u64 = 24 * LINE + 58 * MASTER;

/// Hand-derived ticks of one board grid. The CD row uses 294 ticks per master
/// clock. The synthetic row uses 7, a grid no board has, so that every figure
/// differs from the CD one. Slot labels are master-clock counts: `VBlank` at
/// 1 line plus label 58, animation at 24 lines plus label 58, render at label
/// 1,146, V advance at label 1,424, the first render 22 lines plus label 1,146.
struct Expect {
    master: u64,
    dot: u64,
    line: u64,
    field: u64,
    vblank: u64,
    animation: u64,
    line_sample: u64,
    v_advance: u64,
    first_render: u64,
    /// 16 and 12 cycles of the 68000, two master clocks each.
    wait16: u64,
    wait12: u64,
}

const CD: Expect = Expect {
    master: 294,
    dot: 1_176,
    line: 451_584,
    field: 119_218_176,
    vblank: 468_636,
    animation: 10_855_068,
    line_sample: 336_924,
    v_advance: 418_656,
    first_render: 10_271_772,
    wait16: 9_408,
    wait12: 7_056,
};

const SYNTHETIC: Expect = Expect {
    master: 7,
    dot: 28,
    line: 10_752,
    field: 2_838_528,
    vblank: 11_158,
    animation: 258_454,
    line_sample: 8_022,
    v_advance: 9_968,
    first_render: 244_566,
    wait16: 224,
    wait12: 168,
};

fn grid_of(expect: &Expect) -> BoardGrid {
    if expect.master == 294 {
        BoardGrid::NGCD
    } else {
        BoardGrid::new(DomainId::Md, expect.master)
    }
}

fn boxed<const N: usize>() -> Box<[u8; N]> {
    vec![0; N].into_boxed_slice().try_into().unwrap()
}

struct Store {
    sprites: Box<[u8; SPRITE_BYTES]>,
    fix: Box<[u8; FIX_BYTES]>,
    zoom: Box<[u8; ZOOM_BYTES]>,
}

impl Store {
    fn new() -> Self {
        Self {
            sprites: boxed(),
            fix: boxed(),
            zoom: boxed(),
        }
    }

    fn graphics(&self) -> Graphics<'_> {
        Graphics {
            sprites: &self.sprites,
            fix: &self.fix,
            zoom: &self.zoom,
        }
    }
}

/// The Neo Geo CD board rule for a byte write: the byte is stored in both halves
/// of the word. The chip takes the lanes, so a board's policy lives outside it.
fn cd_byte_write(chip: &mut Lspc, offset: usize, byte: u8) {
    chip.palette_word_write(offset, u16::from_be_bytes([byte, byte]));
}

/// A second board rule, with one write strobe per half: the CPU address bit 0
/// picks the lane. The cartridge rule is open (U-2476), so this stands for a
/// board that picks differently from the CD.
fn strobed_byte_write(chip: &mut Lspc, offset: usize, byte: u8) {
    let lanes = if offset & 1 == 0 {
        Lanes::HIGH
    } else {
        Lanes::LOW
    };
    chip.palette_write(offset, u16::from_be_bytes([byte, byte]), lanes);
}

/// Spec section 4: a CD palette byte write stores the byte in both halves of the
/// addressed word, at an even or an odd address.
#[test]
fn cd_palette_byte_write_fills_both_halves_of_the_word() {
    let mut chip = Lspc::new();
    for (offset, value) in [(0, 0x11), (3, 0x22), (4, 0x33), (4, 0x44), (7, 0x55)] {
        cd_byte_write(&mut chip, offset, value);
    }
    assert_eq!(
        chip.palette_bytes()[..10],
        [0x11, 0x11, 0x22, 0x22, 0x44, 0x44, 0x55, 0x55, 0, 0]
    );
    // The 8 KiB aperture mirrors, and bank 1 is a separate store.
    cd_byte_write(&mut chip, 0x2005, 0xaa);
    assert_eq!(chip.palette_bytes()[4..6], [0xaa, 0xaa]);
    chip.select_bank(true);
    cd_byte_write(&mut chip, 0, 0x99);
    assert_eq!(chip.palette_bytes()[0x2000..0x2002], [0x99, 0x99]);
    assert_eq!(chip.palette_bytes()[..2], [0x11, 0x11]);
}

/// The same store with another board rule: each byte address keeps its own half.
#[test]
fn a_board_that_strobes_one_lane_uses_the_same_store() {
    let mut chip = Lspc::new();
    for (offset, value) in [(0, 0x11), (1, 0x22), (3, 0x44)] {
        strobed_byte_write(&mut chip, offset, value);
    }
    assert_eq!(chip.palette_bytes()[..4], [0x11, 0x22, 0, 0x44]);
    chip.select_bank(true);
    strobed_byte_write(&mut chip, 0x2002, 0x5a);
    assert_eq!(chip.palette_bytes()[0x2002..0x2004], [0x5a, 0]);
    assert_eq!(chip.palette_bytes()[..4], [0x11, 0x22, 0, 0x44]);
}

/// Lane masks replace exactly the named half of the word and keep the other.
#[test]
fn lane_masks_replace_only_the_named_half() {
    let mut chip = Lspc::new();
    chip.palette_word_write(0, 0xbeef);
    chip.palette_write(0, 0x1234, Lanes::HIGH);
    assert_eq!(chip.palette_bytes()[..2], [0x12, 0xef]);
    chip.palette_write(0, 0x5678, Lanes::LOW);
    assert_eq!(chip.palette_bytes()[..2], [0x12, 0x78]);
    chip.palette_write(0, 0xffff, Lanes::NONE);
    assert_eq!(chip.palette_bytes()[..2], [0x12, 0x78]);
    chip.palette_write(1, 0x9abc, Lanes::BOTH);
    assert_eq!(chip.palette_bytes()[..2], [0x9a, 0xbc]);
}

/// Spec section 4: a word write updates the whole entry of the selected bank
/// and the DMA entry names a bank-qualified byte offset. Words are stored most
/// significant byte first.
#[test]
fn palette_words_are_big_endian_banked_and_mirrored() {
    let mut chip = Lspc::new();
    chip.palette_word_write(6, 0xbeef);
    assert_eq!(chip.palette_bytes()[6..8], [0xbe, 0xef]);
    chip.palette_word_write(0x2006, 0x1234);
    assert_eq!(chip.palette_bytes()[6..8], [0x12, 0x34]);
    chip.select_bank(true);
    chip.palette_word_write(0, 0xcafe);
    assert_eq!(chip.palette_bytes()[0x2000..0x2002], [0xca, 0xfe]);
    assert_eq!(chip.palette_bytes()[0..2], [0, 0]);
    // The DMA entry ignores the selected bank. 0x2008 is bank 1 word 4, and
    // the 16 KiB store mirrors above 0x4000.
    chip.palette_dma_write(0x2008, 0x0f0f);
    assert_eq!(chip.palette_bytes()[0x2008..0x200a], [0x0f, 0x0f]);
    chip.palette_dma_write(0x4008, 0xa5a5);
    assert_eq!(chip.palette_bytes()[8..0xa], [0xa5, 0xa5]);
    assert_eq!(chip.palette_bytes()[0x2008..0x200a], [0x0f, 0x0f]);
}

/// Spec section 5.2: only a write to the acknowledge port returns a clear
/// mask, and it returns the written word unchanged. The board owns what the
/// bits mean (bit 1 timer, bit 2 `VBlank`).
#[test]
fn only_the_acknowledge_port_returns_a_clear_mask() {
    let mut chip = Lspc::new();
    for port in [0, 2, 4, 6, 8, 10, 14] {
        assert_eq!(chip.port_write(port, 0xffff, 0), 0, "port {port}");
    }
    assert_eq!(chip.port_write(12, 0x0000, 0), 0);
    assert_eq!(chip.port_write(12, 0x0002, 0), 0x0002);
    assert_eq!(chip.port_write(12, 0x0006, 0), 0x0006);
}

/// Spec section 5.2 in ticks: `VBlank` at 1 line plus label 58 after the field
/// cut, the animation tick 24 lines plus label 58 after it, and a timer that
/// expires R dots after a load.
#[test]
fn cd_event_slots_in_ticks() {
    let store = Store::new();
    let graphics = store.graphics();
    let mut chip = Lspc::new();
    assert_eq!(chip.next(0), 468_636);
    assert_eq!(chip.next(0), VBLANK_SLOT);
    assert_eq!(
        chip.service(468_636, &graphics),
        Events {
            timer: false,
            vblank: true
        }
    );
    assert_eq!(chip.next(468_637), 10_855_068);
    assert_eq!(chip.next(468_637), ANIMATION_SLOT);
    assert_eq!(chip.port_read(6, 0) & 7, 0);
    assert_eq!(chip.service(10_855_068, &graphics), Events::default());
    assert_eq!(chip.port_read(6, 10_855_068) & 7, 1);
    // The next field repeats the `VBlank` request one field of ticks later.
    assert_eq!(chip.next(10_855_069), 119_218_176 + 468_636);

    // Mode 0x30 allows the IRQ and loads on the low half. A load of 100 at tick
    // 0 expires on the 100th dot.
    let mut chip = Lspc::new();
    chip.port_write(6, 0x30, 0);
    chip.port_write(8, 0, 0);
    chip.port_write(10, 100, 0);
    assert_eq!(chip.timer_deadline(), 100 * DOT);
    assert_eq!(chip.timer_deadline(), 117_600);
    assert_eq!(chip.next(1), 117_600);
    assert!(!chip.service(117_599, &graphics).timer);
    assert!(chip.service(117_600, &graphics).timer);
}

/// Spec section 5.2 sets the video render slot at label 1,146 of each line
/// and the readable V advance at label 1,424, 336,924 and 418,656 ticks. The
/// first render is the priming line 6, 22 lines after the field cut.
#[test]
fn cd_render_and_v_advance_labels_in_ticks() {
    assert_eq!(LINE_SAMPLE, 336_924);
    assert_eq!(V_ADVANCE, 418_656);
    let store = Store::new();
    let graphics = store.graphics();
    let mut chip = Lspc::new();
    chip.enable_video(true);
    let mut at = 0;
    let mut renders = alloc::vec::Vec::new();
    while renders.len() < 2 {
        at = chip.next(at);
        chip.service(at, &graphics);
        if at % LINE == 336_924 {
            renders.push(at);
        }
        at += 1;
    }
    assert_eq!(renders, [10_271_772, 10_271_772 + LINE]);
}

/// Spec section 5.1 puts V as `0xF8 + n`, advancing at label 1,424 of line n.
#[test]
fn cd_readable_v_advances_at_label_1424() {
    let chip = Lspc::new();
    // Line 0 of the model starts at physical line 248, V = 0x1F0.
    assert_eq!(chip.port_read(6, 0) >> 7, 0x1f0);
    assert_eq!(chip.port_read(6, 418_655) >> 7, 0x1f0);
    assert_eq!(chip.port_read(6, 418_656) >> 7, 0x1f1);
    assert_eq!(chip.port_read(6, LINE - 1) >> 7, 0x1f1);
    assert_eq!(chip.port_read(6, LINE) >> 7, 0x1f1);
}

/// Wait contract (spec section 1, spacing rules): an address strobe at tick
/// t makes a read of the data port within 16 68000 cycles need the immediate
/// VRAM hypothesis. A 68000 cycle is 2 master clocks, 588 ticks, so 16 cycles
/// are 9,408 ticks and 12 cycles are 7,056 ticks.
#[test]
fn cd_wait_window_in_ticks() {
    let mut chip = Lspc::new();
    let edge = 50 * DOT;
    assert_eq!(edge, 58_800);
    chip.port_write(0, 0x7fff, edge);
    assert!(chip.needs_immediate_vram(8, false, 0, edge + 9_407));
    assert!(!chip.needs_immediate_vram(8, false, 0, edge + 9_408));
    // A data write after a data write in the same zone waits 12 cycles.
    chip.port_write(4, 1, edge);
    chip.port_write(2, 0x4567, edge);
    assert!(chip.needs_immediate_vram(2, true, 0, edge + 7_055));
    assert!(!chip.needs_immediate_vram(2, true, 0, edge + 7_056));
    // An address write that crosses the zone bit waits 16 cycles.
    assert!(chip.needs_immediate_vram(0, true, 0x8000, edge + 9_407));
    assert!(!chip.needs_immediate_vram(0, true, 0x8000, edge + 9_408));
}

/// Runs the slot, wait, acknowledge and beam fixtures on one grid. The same body
/// checks every board, so a figure that only holds for 294 ticks per master
/// clock fails on the other grid.
fn check_board(expect: &Expect) {
    let grid = grid_of(expect);
    assert_eq!(
        (grid.master(), grid.dot(), grid.line(), grid.field()),
        (expect.master, expect.dot, expect.line, expect.field)
    );
    assert_eq!(
        (
            grid.vblank_slot(),
            grid.animation_slot(),
            grid.line_sample(),
            grid.v_advance(),
            grid.first_render()
        ),
        (
            expect.vblank,
            expect.animation,
            expect.line_sample,
            expect.v_advance,
            expect.first_render
        )
    );
    let store = Store::new();
    let graphics = store.graphics();

    // Event slots: `VBlank`, then the animation tick, then the next field.
    let mut chip = Lspc::with_grid(grid);
    assert_eq!(chip.grid(), grid);
    assert_eq!(chip.next(0), expect.vblank);
    assert_eq!(
        chip.service(expect.vblank, &graphics),
        Events {
            timer: false,
            vblank: true
        }
    );
    assert_eq!(chip.next(expect.vblank + 1), expect.animation);
    assert_eq!(chip.port_read(6, expect.vblank) & 7, 0);
    assert_eq!(chip.service(expect.animation, &graphics), Events::default());
    assert_eq!(chip.port_read(6, expect.animation) & 7, 1);
    assert_eq!(
        chip.next(expect.animation + 1),
        expect.field + expect.vblank
    );

    // Timer: a load of 100 expires on the 100th dot of the board's grid.
    let mut chip = Lspc::with_grid(grid);
    chip.port_write(6, 0x30, 0);
    chip.port_write(8, 0, 0);
    chip.port_write(10, 100, 0);
    assert_eq!(chip.timer_deadline(), 100 * expect.dot);
    assert!(!chip.service(100 * expect.dot - 1, &graphics).timer);
    assert!(chip.service(100 * expect.dot, &graphics).timer);

    // Render slots: priming line 6 first, then line 7, one line later.
    let mut chip = Lspc::with_grid(grid);
    chip.enable_video(true);
    let mut at = 0;
    let mut renders = alloc::vec::Vec::new();
    while renders.len() < 2 {
        at = chip.next(at);
        chip.service(at, &graphics);
        if at % expect.line == expect.line_sample {
            renders.push(at);
        }
        at += 1;
    }
    assert_eq!(
        renders,
        [expect.first_render, expect.first_render + expect.line]
    );

    // Readable V advances at its label of each line.
    let chip = Lspc::with_grid(grid);
    assert_eq!(chip.port_read(6, expect.v_advance - 1) >> 7, 0x1f0);
    assert_eq!(chip.port_read(6, expect.v_advance) >> 7, 0x1f1);

    // Wait window: 16 cycles after an address strobe, 12 after a data write.
    let mut chip = Lspc::with_grid(grid);
    let edge = 50 * expect.dot;
    chip.port_write(0, 0x7fff, edge);
    assert!(chip.needs_immediate_vram(8, false, 0, edge + expect.wait16 - 1));
    assert!(!chip.needs_immediate_vram(8, false, 0, edge + expect.wait16));
    chip.port_write(4, 1, edge);
    chip.port_write(2, 0x4567, edge);
    assert!(chip.needs_immediate_vram(2, true, 0, edge + expect.wait12 - 1));
    assert!(!chip.needs_immediate_vram(2, true, 0, edge + expect.wait12));
    assert!(chip.needs_immediate_vram(0, true, 0x8000, edge + expect.wait16 - 1));
    assert!(!chip.needs_immediate_vram(0, true, 0x8000, edge + expect.wait16));

    // Acknowledge: the mask passes through on every board, and only on port 12.
    let mut chip = Lspc::with_grid(grid);
    assert_eq!(chip.port_write(12, 0x0006, 0), 0x0006);
    assert_eq!(chip.port_write(10, 0x0006, 0), 0);

    // Beam: line 24 is the first active line, and the DAC blank ends 14 dots in.
    let line_24 = 40 * expect.line;
    for (h, vblank) in [(13_u64, true), (14, false)] {
        assert_eq!(
            Beam::on(grid, line_24 + h * expect.dot),
            Beam {
                h: usize::try_from(h).unwrap(),
                line: 24,
                hsync: false,
                vsync: false,
                vblank
            }
        );
    }
}

#[test]
fn the_cd_grid_slots_wait_ack_and_beam_in_ticks() {
    check_board(&CD);
}

#[test]
fn another_grid_scales_every_slot_wait_and_beam() {
    check_board(&SYNTHETIC);
}

/// The palette store is independent of the grid, so the same writes give the
/// same bytes on both boards.
#[test]
fn palette_storage_does_not_depend_on_the_grid() {
    let mut cd = Lspc::new();
    let mut other = Lspc::with_grid(grid_of(&SYNTHETIC));
    for chip in [&mut cd, &mut other] {
        chip.palette_word_write(0x10, 0x4f00);
        cd_byte_write(chip, 0x13, 0xaa);
        strobed_byte_write(chip, 0x15, 0x5a);
        chip.select_bank(true);
        chip.palette_dma_write(0x2020, 0x8000);
    }
    assert_eq!(cd.palette_bytes(), other.palette_bytes());
    assert_eq!(cd.palette_bytes()[0x10..0x12], [0x4f, 0x00]);
    assert_eq!(cd.palette_bytes()[0x12..0x14], [0xaa, 0xaa]);
    assert_eq!(cd.palette_bytes()[0x14..0x16], [0x00, 0x5a]);
    assert_eq!(cd.palette_bytes()[0x2020..0x2022], [0x80, 0x00]);
}

/// A chip rejects a time of a foreign grid before it acts, whichever side it is on.
#[test]
fn a_foreign_time_is_rejected_in_either_position() {
    let grid = BoardGrid::NGCD;
    let rejected = ForeignDomain {
        expected: DomainId::Ngcd,
        found: DomainId::Md,
    };
    assert_eq!(grid.edge(Time::ngcd(5)), Ok(5));
    assert_eq!(grid.edge(Time::md(5)), Err(rejected));
    assert_eq!(
        grid.order(Time::ngcd(5), Time::ngcd(9)),
        Ok(core::cmp::Ordering::Less)
    );
    assert_eq!(grid.order(Time::md(5), Time::ngcd(9)), Err(rejected));
    assert_eq!(grid.order(Time::ngcd(5), Time::md(9)), Err(rejected));
    assert_eq!(grid.order(Time::md(5), Time::md(9)), Err(rejected));
}

/// The restored timer deadline must sit on a dot of the chip's own grid.
#[test]
fn restored_deadlines_are_checked_on_the_chips_own_grid() {
    let grid = grid_of(&SYNTHETIC);
    let mut state = Lspc::with_grid(grid).scalars();
    state.raster.expiry = 3 * 28;
    assert_eq!(Lspc::validate(&state, &grid), Ok(()));
    assert!(state.valid_on(grid, 84));
    // 84 ticks is three dots here and no whole dot of 1,176 ticks.
    assert_eq!(
        Lspc::validate(&state, &BoardGrid::NGCD),
        Err(StateError::InvalidScalar)
    );
    assert!(!state.valid_on(BoardGrid::NGCD, 84));
    assert_eq!(Lspc::with_grid(grid).config(), &grid);
}

#[test]
fn pal_grid_geometry_mode_bit_and_slots_in_ticks() {
    let master = 16_000_u64;
    let dot = 4 * master;
    let line = 384 * dot;
    let field = 312 * line;
    let grid = BoardGrid::new_pal(DomainId::NgAes, master);

    assert!(grid.is_pal());
    assert_eq!(
        (
            grid.lines(),
            grid.active_height(),
            grid.first_visible_line(),
            grid.field_cut_line(),
            grid.v_start(),
            grid.field()
        ),
        (312, 256, 56, 0, 0x0c8, field)
    );
    assert_eq!(grid.vblank_slot(), 58 * master);
    assert_eq!(grid.animation_slot(), 56 * line + 58 * master);
    assert_eq!(grid.first_render(), 54 * line + 1_146 * master);
    assert_eq!(grid.last_render(), 311 * line + 1_146 * master);

    let store = Store::new();
    let graphics = store.graphics();
    let mut chip = Lspc::with_grid(grid);

    // Readable V starts at $0C8, carries PAL bit 3 = 1, advances at label 1,424,
    // crosses $0FF -> $100 at line 55, and wraps $1FF -> $0C8 at line 311.
    let mode0 = chip.port_read(6, 0);
    assert_eq!(mode0 >> 7, 0x0c8);
    assert_eq!(mode0 & 0x0008, 0x0008);
    assert_eq!(chip.port_read(6, 1_424 * master - 1) >> 7, 0x0c8);
    assert_eq!(chip.port_read(6, 1_424 * master) >> 7, 0x0c9);
    assert_eq!(chip.port_read(6, 55 * line) >> 7, 0x0ff);
    assert_eq!(chip.port_read(6, 55 * line + 1_424 * master) >> 7, 0x100);
    assert_eq!(chip.port_read(6, 311 * line) >> 7, 0x1ff);
    assert_eq!(chip.port_read(6, 311 * line + 1_424 * master) >> 7, 0x0c8);

    // VBlank fires at line 0 ($0C8) label 58; auto-animation at line 56 ($100) label 58.
    assert_eq!(chip.next(0), 58 * master);
    assert_eq!(
        chip.service(58 * master, &graphics),
        Events {
            timer: false,
            vblank: true
        }
    );
    assert_eq!(chip.next(58 * master + 1), 56 * line + 58 * master);
    assert_eq!(chip.port_read(6, 58 * master) & 7, 0);
    assert_eq!(
        chip.service(56 * line + 58 * master, &graphics),
        Events::default()
    );
    assert_eq!(chip.port_read(6, 56 * line + 58 * master) & 7, 1);

    // Raising MODE bit 6 while inside PAL VBlank (V < $100) reloads immediately.
    let mut chip = Lspc::with_grid(grid);
    chip.port_write(8, 0, 0);
    chip.port_write(10, 50, 0);
    chip.port_write(6, 0x50, 10 * line);
    assert_eq!(chip.timer_deadline(), 10 * line + 50 * dot);

    // Beam flags follow PAL VBlank (lines 0..56) and VSYNC (~16..24).
    assert!(Beam::on(grid, 0).vblank);
    assert!(!Beam::on(grid, 0).vsync);
    assert!(Beam::on(grid, 16 * line).vsync);
    assert!(!Beam::on(grid, 24 * line).vsync);
    assert!(Beam::on(grid, 55 * line).vblank);
    assert!(!Beam::on(grid, 56 * line).vblank);
    assert!(!Beam::on(grid, 311 * line).vblank);
}

#[test]
fn pal_active_window_renders_256_lines_and_all_32_fix_rows() {
    let grid = BoardGrid::new_pal(DomainId::NgAes, 16_000);
    let mut store = Store::new();
    // Solid fix tile 1 with pen 1 (low nibble of each byte).
    store.fix[32..64].fill(0x11);
    let graphics = store.graphics();

    let mut chip = Lspc::with_grid(grid);
    assert_eq!(chip.surface().width(), WIDTH);
    assert_eq!(chip.surface().height(), PAL_HEIGHT);
    assert_eq!(Lspc::new().surface().height(), HEIGHT);
    assert_eq!(
        chip.picture.len(),
        WIDTH * PAL_HEIGHT * PIXEL_BYTES,
        "PAL picture block is 320x256"
    );
    assert_eq!(
        Lspc::new().picture.len(),
        WIDTH * HEIGHT * PIXEL_BYTES,
        "NTSC picture block stays 320x224"
    );

    chip.palette_word_write(0x02, 0x4f00); // palette 0 pen 1 = red
    chip.palette_word_write(0x1ffe, 0x100f); // backdrop = blue
    // Put fix tile 1 in column 0 for row 0 (top border), row 2 (NTSC top), row 31 (bottom border).
    for row in [0_u16, 2, 31] {
        chip.port_write(0, 0x7000 + row, 0);
        chip.port_write(2, 1, 0);
    }
    chip.enable_video(true);

    let mut at = 0;
    let end = grid.field();
    while at < end {
        let next = chip.next(at);
        if next >= end {
            break;
        }
        chip.service(next, &graphics);
        at = next + 1;
    }

    let surface = chip.surface();
    assert_eq!(surface.pixel(0, 0).unwrap().word, 0x4f00);
    assert_eq!(surface.pixel(0, 16).unwrap().word, 0x4f00);
    assert_eq!(surface.pixel(0, 255).unwrap().word, 0x4f00);
    assert_eq!(surface.pixel(8, 0).unwrap().word, 0x100f);
    assert_eq!(surface.pixel(8, 255).unwrap().word, 0x100f);
    assert!(surface.pixel(0, 256).is_none());
    assert_eq!(
        chip.signal(56 * grid.line() + FIRST_VISIBLE_DOT as u64 * grid.dot())
            .1,
        Signal::Active(surface.pixel(0, 0))
    );
    assert_eq!(
        chip.signal(55 * grid.line() + FIRST_VISIBLE_DOT as u64 * grid.dot())
            .1,
        Signal::Blank
    );
}

#[test]
fn pal_sprite_inspection_includes_both_borders_without_shifting_ntsc() {
    for (grid, expected) in [
        (BoardGrid::new_pal(DomainId::NgAes, 16_000), 1),
        (BoardGrid::new(DomainId::NgAes, 16_000), 0),
    ] {
        let mut chip = Lspc::with_grid(grid);
        // Two 16-line sprites at logical Y = 0 and 240.
        chip.port_write(0, 0x8201, 0);
        chip.port_write(2, 1, 0);
        chip.port_write(0, 0x8202, 0);
        chip.port_write(2, ((512 - 240) << 7) | 1, 0);
        let mut counts = [u16::MAX; 256];
        chip.count_eligible_sprites(&mut counts);
        assert_eq!(counts[..16], [expected; 16]);
        assert_eq!(counts[16..240], [0; 224]);
        assert_eq!(counts[240..], [expected; 16]);
    }
}

#[test]
fn pal_timer_stop_pauses_48_lines_and_toggles_cleanly_mid_field() {
    let grid = BoardGrid::new_pal(DomainId::NgAes, 16_000);
    let dot = grid.dot();
    let line = grid.line();
    let mut raster = Raster::new(grid, 0);
    raster.mode = 0x30;

    // Starting at $0C8 (line 0) with 264 * 384 active dots (101,376) pauses across
    // $0D0..=$0FF (lines 8..56, 48 lines = 18,432 dots) and expires exactly one PAL field later.
    let active_field_dots = 264 * 384_u32;
    raster.timer_high(u16::try_from(active_field_dots >> 16).unwrap());
    raster.timer_low_with_stop(
        grid,
        0,
        u16::try_from(active_field_dots & 0xffff).unwrap(),
        true,
    );
    assert_eq!(raster.expiry, grid.field());

    // Loading 1 dot inside the pause window ($0D0) waits until $100 (line 56) + 1 dot.
    raster.timer_high(0);
    raster.timer_low_with_stop(grid, 8 * line, 1, true);
    assert_eq!(raster.expiry, 56 * line + dot);

    // Mid-frame toggle 0 -> 1 before the pause pushes expiry forward by 48 lines.
    raster.timer_low_with_stop(grid, 7 * line, 400, false);
    assert_eq!(raster.expiry, 7 * line + 400 * dot);
    raster.timer_stop_changed(grid, 7 * line, false, true);
    assert_eq!(raster.expiry, 7 * line + 400 * dot + 48 * line);

    // Toggling 1 -> 0 restores unpaused countdown from the same remaining active dots.
    raster.timer_stop_changed(grid, 7 * line, true, false);
    assert_eq!(raster.expiry, 7 * line + 400 * dot);

    // Service event fires at the paused expiry.
    let events = raster.service_with_stop(grid, 7 * line + 400 * dot, false, || ());
    assert!(events.timer);
}

#[test]
fn pal_state_validates_on_pal_grid_and_rejects_foreign_dot() {
    let pal = BoardGrid::new_pal(DomainId::NgAes, 16_000);
    let mut state = Lspc::with_grid(pal).scalars();
    state.raster.expiry = 3 * pal.dot();
    assert_eq!(Lspc::validate(&state, &pal), Ok(()));
    assert!(state.valid_on(pal, 3 * pal.dot()));
    assert_eq!(
        Lspc::validate(&state, &BoardGrid::NGCD),
        Err(StateError::InvalidScalar)
    );
    assert_eq!(Lspc::with_grid(pal).config(), &pal);
}

#[test]
fn lspc_chunk_layouts_are_locked() {
    top_state::file::assert_locked_layout(*b"LSPC", 1, top_state::file::layout::<ScalarsV1>());
    top_state::file::assert_locked_layout(*b"LSPC", 2, top_state::file::layout::<Scalars>());
}

#[test]
fn port_14_timer_stop_pauses_pal_and_is_inert_on_ntsc() {
    // PAL stores bit 0 and shifts an active countdown across the 48-line pause.
    let pal = BoardGrid::new_pal(DomainId::NgAes, 16_000);
    let mut pal_chip = Lspc::with_grid(pal);
    assert!(!pal_chip.timer_stop());
    pal_chip.port_write(6, 0x30, 0);
    pal_chip.port_write(8, 0, 0);
    pal_chip.port_write(10, 400, 7 * pal.line());
    let unpaused = pal_chip.timer_deadline();
    assert_eq!(unpaused, 7 * pal.line() + 400 * pal.dot());
    assert_eq!(pal_chip.port_write(14, 1, 7 * pal.line()), 0);
    assert!(pal_chip.timer_stop());
    assert_eq!(pal_chip.timer_deadline(), unpaused + 48 * pal.line());
    pal_chip.reset(0);
    assert!(!pal_chip.timer_stop());

    // NTSC stores bit 0 as well, with zero effect on timer deadlines.
    let ntsc = BoardGrid::new(DomainId::NgAes, 16_000);
    let mut ntsc_chip = Lspc::with_grid(ntsc);
    ntsc_chip.port_write(6, 0x30, 0);
    ntsc_chip.port_write(8, 0, 0);
    ntsc_chip.port_write(10, 400, 0);
    let deadline = ntsc_chip.timer_deadline();
    assert_eq!(ntsc_chip.port_write(14, 1, 0), 0);
    assert!(ntsc_chip.timer_stop());
    assert_eq!(ntsc_chip.timer_deadline(), deadline);
}
