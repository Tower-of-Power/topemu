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

const DOT: u64 = 1_176;
const LINE: u64 = 451_584;
const MASTER: u64 = 294;
const VBLANK_SLOT: u64 = LINE + 58 * MASTER;
const ANIMATION_SLOT: u64 = 24 * LINE + 58 * MASTER;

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

/// Spec section 4: on a palette byte write the lane follows the parity of the
/// word index, so even indices replace the high half and odd indices the low
/// half, and the CPU address bit 0 does not choose the lane.
#[test]
fn cd_palette_byte_write_lane_follows_the_word_index_parity() {
    let mut chip = Lspc::new();
    for (offset, value) in [
        (0, 0x11),
        (1, 0x22),
        (2, 0x33),
        (3, 0x44),
        (4, 0x55),
        (6, 0x66),
        (7, 0x77),
    ] {
        chip.palette_byte_write(offset, value);
    }
    // Word 0 high (0x11, then 0x22 by the odd address), word 1 low (0x33, then
    // 0x44), word 2 high, word 3 low (0x66, then 0x77).
    assert_eq!(
        chip.palette_bytes()[..8],
        [0x22, 0, 0, 0x44, 0x55, 0, 0, 0x77]
    );
    // The 8 KiB aperture mirrors, and bank 1 is a separate store.
    chip.palette_byte_write(0x2004, 0xaa);
    assert_eq!(chip.palette_bytes()[4], 0xaa);
    chip.select_bank(true);
    chip.palette_byte_write(0, 0x99);
    assert_eq!(chip.palette_bytes()[0x2000], 0x99);
    assert_eq!(chip.palette_bytes()[0], 0x22);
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
