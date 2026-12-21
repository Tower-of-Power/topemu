use alloc::vec;

use crate::vce::{Edge, MASTER_CLOCKS_PER_LINE, NativeDot, Vce};
use crate::{Access, Layer, Pixel, Port, StateError, Vdc, VramGeometry, Wait};

const LINE: u64 = MASTER_CLOCKS_PER_LINE as u64;
const FIELD: u64 = LINE * 262;
const RCR_EDGE: u64 = 1159;
const HDS_ACTIVE: u64 = 88;
const HDS_BLANK: u64 = 92;
const PICTURE: u64 = 192;

struct Rig {
    vdc: Vdc,
    vce: Vce,
    next: u64,
}

impl Rig {
    fn new() -> Self {
        let mut vdc = Vdc::new(VramGeometry::Pce);
        reg(&mut vdc, 0x0a, 0x0200);
        reg(&mut vdc, 0x0b, 0x7f1f);
        Self {
            vdc,
            vce: Vce::new(),
            next: 0,
        }
    }

    fn step(&mut self) -> (Edge, Option<Pixel>) {
        let edge = self.vce.advance();
        let pixel = self.vdc.clock(edge.raster);
        if let Some(pixel) = pixel {
            self.vce.latch_dot(pixel).unwrap();
        }
        self.next += 1;
        (edge, pixel)
    }

    fn through(&mut self, master: u64) -> Option<Pixel> {
        assert!(self.next <= master);
        while self.next < master {
            self.step();
        }
        self.step().1
    }

    fn restored(&self) -> Self {
        let mut vdc_state = vec![0; Vdc::SCALAR_BYTES];
        let mut vce_state = vec![0; Vce::SCALAR_BYTES];
        self.vdc.encode_scalar(&mut vdc_state).unwrap();
        self.vce.encode_scalar(&mut vce_state).unwrap();
        let mut restored = Self::new();
        restored.vdc.restore_scalar(&vdc_state).unwrap();
        restored.vce.restore_scalar(&vce_state).unwrap();
        for key in [Vdc::VRAM_BLOCK, Vdc::SATB_BLOCK] {
            restored
                .vdc
                .restore_block(key, self.vdc.block(key).unwrap())
                .unwrap();
        }
        restored
            .vce
            .restore_block(
                Vce::PALETTE_BLOCK,
                self.vce.block(Vce::PALETTE_BLOCK).unwrap(),
            )
            .unwrap();
        restored.next = restored.vce.next_master();
        restored
    }

    fn status(&self) -> u16 {
        self.vdc.peek_port(Port::ControlLow)
    }
}

fn select(vdc: &mut Vdc, index: u16) {
    vdc.write(Port::ControlLow, index).unwrap();
}

fn reg(vdc: &mut Vdc, index: u16, value: u16) {
    select(vdc, index);
    vdc.write(Port::DataWord, value).unwrap();
}

fn vram(vdc: &mut Vdc, values: &[(usize, u16)]) {
    let mut image = vdc.block(Vdc::VRAM_BLOCK).unwrap().to_vec();
    for &(address, value) in values {
        image[address] = value;
    }
    vdc.restore_block(Vdc::VRAM_BLOCK, &image).unwrap();
}

fn word(vdc: &Vdc, address: usize) -> u16 {
    vdc.block(Vdc::VRAM_BLOCK).unwrap()[address]
}

#[test] // Single-source (Mesen2): exact comparator edge and VDW reset order.
fn raster_compare_at_display_entry_uses_new_relative_line() {
    let mut rig = Rig::new();
    reg(&mut rig.vdc, 5, 0x84);
    reg(&mut rig.vdc, 6, 0x40);
    rig.through(261 * LINE + RCR_EDGE - 1);
    assert_eq!(rig.status() & 4, 0);
    rig.step();
    assert_eq!(rig.status() & 4, 4);
    assert_eq!(rig.vdc.beam().relative_line, 0);
    assert!(rig.vdc.irq());
    reg(&mut rig.vdc, 5, 0x80);
    assert!(rig.vdc.irq());
    assert_eq!(rig.vdc.read(Port::ControlWord).unwrap() & 4, 4);
    assert!(!rig.vdc.irq());
}

#[test] // Single-source (Mesen2): VBlank delivery follows the VDW-to-VDE advance.
fn vblank_asserts_only_at_next_hds_and_acknowledges_at_strobe() {
    let mut rig = Rig::new();
    reg(&mut rig.vdc, 5, 0x88);
    reg(&mut rig.vdc, 0x0d, 0); // One display line.
    rig.through(260 * LINE + HDS_BLANK - 1);
    assert_eq!(rig.status() & 0x20, 0);
    rig.step(); // Fallback VBlank during startup.
    assert_eq!(rig.vdc.read(Port::ControlLow).unwrap(), 0x20);
    rig.through(FIELD + RCR_EDGE);
    assert_eq!(rig.status(), 0);
    rig.through(FIELD + LINE + HDS_BLANK - 1);
    assert_eq!(rig.status(), 0);
    rig.step();
    assert_eq!(rig.status(), 0x20);
    assert_eq!(rig.status(), 0x20);
    assert_eq!(rig.vdc.read(Port::ControlHigh).unwrap(), 0);
    assert_eq!(rig.vdc.read(Port::ControlLow).unwrap(), 0x20);
    assert_eq!(rig.status(), 0);
    assert!(!rig.vdc.irq());
}

#[test] // Single-source (Mesen2): collision can reassert on each overlap dot.
fn sprite_zero_collision_survives_bg_priority_and_reasserts() {
    let mut rig = Rig::new();
    reg(&mut rig.vdc, 5, 0xc1);
    let mut sat = [0; 256];
    sat[..8].copy_from_slice(&[64, 32, 0x20, 0, 64, 32, 0x22, 0x80]);
    rig.vdc.restore_block(Vdc::SATB_BLOCK, &sat).unwrap();
    vram(
        &mut rig.vdc,
        &[(0, 0x2010), (0x100, 0xff), (0x400, 0xffff), (0x440, 0xffff)],
    );
    rig.through(FIELD + PICTURE - 1);
    assert_eq!(rig.status(), 0);
    let pixel = rig.step().1.unwrap();
    assert_eq!(pixel.index(), 0x21);
    assert_eq!(pixel.layer(), Layer::Background);
    assert_eq!(rig.vdc.read(Port::ControlLow).unwrap(), 1);
    rig.through(FIELD + PICTURE + 4);
    assert_eq!(rig.status(), 1);
}

#[test] // Single-source (Mesen2): overflow is queued by search, raised at HDS.
fn overflow_irq_is_queued_even_for_offscreen_cells() {
    let mut rig = Rig::new();
    reg(&mut rig.vdc, 5, 0x42);
    let mut sat = [0; 256];
    for entry in sat.chunks_exact_mut(4).take(17) {
        entry.copy_from_slice(&[64, 900, 0, 0]);
    }
    rig.vdc.restore_block(Vdc::SATB_BLOCK, &sat).unwrap();
    rig.through(FIELD + HDS_ACTIVE - 1);
    assert_eq!(rig.status() & 2, 0);
    rig.step();
    assert!(rig.vdc.irq());
    assert_eq!(rig.vdc.read(Port::ControlLow).unwrap(), 2);
    assert!(!rig.vdc.irq());
}

#[test] // Single-source (Mesen2): flipped wide sprite keeps its left screen cell.
fn wide_sprite_uses_two_cells_and_can_keep_only_the_left_half() {
    let mut rig = Rig::new();
    reg(&mut rig.vdc, 5, 0x40);
    let mut sat = [0; 256];
    for entry in sat.chunks_exact_mut(4).take(15) {
        entry.copy_from_slice(&[64, 880, 0, 0]);
    }
    sat[60..64].copy_from_slice(&[64, 32, 0x20, 0x0981]);
    rig.vdc.restore_block(Vdc::SATB_BLOCK, &sat).unwrap();
    vram(&mut rig.vdc, &[(0x400, 0xffff), (0x450, 0xffff)]);
    let left = rig.through(FIELD + PICTURE).unwrap();
    assert_eq!(left.index(), 0x112);
    assert_eq!(left.layer(), Layer::Sprite { foreground: true });
    let right = rig.through(FIELD + PICTURE + 64).unwrap();
    assert_eq!(right, Pixel::BACKDROP);
}

#[test] // Single-source (Mesen2): eligibility resumes after the HSW guard.
fn vram_dma_finishes_after_the_write_and_status_clears_on_read() {
    let mut rig = Rig::new();
    vram(&mut rig.vdc, &[(7, 0xbeef)]);
    rig.step(); // Sample forced burst at frame start.
    reg(&mut rig.vdc, 0x0f, 0x0e); // Enable IRQ and decrement both addresses.
    reg(&mut rig.vdc, 0x10, 7);
    reg(&mut rig.vdc, 0x11, 0);
    reg(&mut rig.vdc, 0x12, 0);
    rig.through(47);
    assert_eq!(rig.status(), 0);
    assert_eq!(word(&rig.vdc, 0), 0);
    rig.step();
    assert_eq!(word(&rig.vdc, 0), 0xbeef);
    assert_eq!(rig.vdc.peek_register(0x10), Some(6));
    assert_eq!(rig.vdc.peek_register(0x11), Some(0xffff));
    assert_eq!(rig.vdc.peek_register(0x12), Some(0xffff));
    assert_eq!(rig.vdc.read(Port::ControlLow).unwrap(), 0x10);
    assert_eq!(rig.status(), 0);
    assert!(!rig.vdc.irq());
}

#[test] // Single-source (Mesen2): SATB one-shot uses the next delivered VBlank.
fn satb_dma_waits_for_vblank_and_finishes_after_word_256() {
    let mut rig = Rig::new();
    vram(&mut rig.vdc, &[(0x1100, 0x8765), (0x11ff, 0x4321)]);
    reg(&mut rig.vdc, 0x0f, 1);
    reg(&mut rig.vdc, 0x13, 0x1100);
    let blank = 260 * LINE + HDS_BLANK;
    rig.through(blank);
    assert_eq!(rig.vdc.block(Vdc::SATB_BLOCK).unwrap()[0], 0);
    assert_eq!(rig.status(), 0);
    rig.through(blank + 18);
    assert_eq!(rig.vdc.block(Vdc::SATB_BLOCK).unwrap()[0], 0x8765);
    assert_eq!(rig.vdc.block(Vdc::SATB_BLOCK).unwrap()[255], 0);
    assert_eq!(rig.status(), 0);
    rig.through(blank + 3900);
    assert_eq!(rig.status(), 0);
    rig.through(blank + 4500);
    assert_eq!(rig.vdc.block(Vdc::SATB_BLOCK).unwrap()[255], 0x4321);
    assert_eq!(rig.vdc.read(Port::ControlLow).unwrap(), 8);
    assert!(!rig.vdc.irq());
}

#[test] // Official latches and increment. Single-source (Mesen2) wait and open bus.
fn vram_ports_wait_and_preserve_distinct_latches_and_word_reads() {
    let mut rig = Rig::new();
    reg(&mut rig.vdc, 5, 0x0800); // Increment by 32 on CPU transfer service.
    vram(&mut rig.vdc, &[(0x7fff, 0xbaad)]);
    rig.step();
    reg(&mut rig.vdc, 0, 4);
    select(&mut rig.vdc, 2);
    rig.vdc.write(Port::DataLow, 0x33).unwrap();
    assert_eq!(rig.status(), 0);
    rig.vdc.write(Port::DataHigh, 0x22).unwrap();
    assert_eq!(rig.vdc.read(Port::ControlLow).unwrap(), 0x40);
    assert!(!rig.vdc.ready(Port::DataLow, Access::Write));
    assert_eq!(rig.vdc.write(Port::DataLow, 0x99), Err(Wait));
    assert_eq!(rig.vdc.peek_register(0), Some(4));
    rig.through(64);
    assert_eq!(word(&rig.vdc, 4), 0x2233);
    assert_eq!(rig.vdc.peek_register(0), Some(36));
    rig.vdc.write(Port::DataHigh, 0x44).unwrap();
    rig.through(128);
    assert_eq!(word(&rig.vdc, 36), 0x4433);
    reg(&mut rig.vdc, 1, 0x7fff);
    assert_eq!(rig.vdc.read(Port::DataLow), Err(Wait));
    rig.through(192);
    assert_eq!(rig.vdc.peek_register(1), Some(0x801f));
    assert_eq!(rig.vdc.read(Port::DataHigh).unwrap(), 0xba);
    assert_eq!(rig.status(), 0);
    select(&mut rig.vdc, 2);
    assert_eq!(rig.vdc.read(Port::DataLow).unwrap(), 0xad);
    assert_eq!(rig.status(), 0);
    assert_eq!(rig.vdc.read(Port::DataWord).unwrap(), 0xbaad);
    assert_eq!(rig.vdc.read(Port::DataWord), Err(Wait));
    rig.through(256);
    assert_eq!(rig.vdc.peek_port(Port::DataWord), 0xbaad);
    assert_eq!(rig.vdc.peek_register(1), Some(0x803f));
}

#[test] // Single-source (Mesen2): preserve read/write phase and intermediate word.
fn restore_mid_dma_preserves_half_word_credit_and_irq_edge() {
    let mut live = Rig::new();
    live.step();
    vram(&mut live.vdc, &[(1, 0x1234), (2, 0xabcd)]);
    reg(&mut live.vdc, 0x0f, 2);
    reg(&mut live.vdc, 0x10, 1);
    reg(&mut live.vdc, 0x11, 0x100);
    reg(&mut live.vdc, 0x12, 1);
    live.through(40); // Source half completed at 39; destination has not been written.
    let mut restored = live.restored();
    for rig in [&mut live, &mut restored] {
        vram(&mut rig.vdc, &[(1, 0x9999)]);
        rig.through(47);
        assert_eq!(word(&rig.vdc, 0x100), 0);
        rig.step();
        assert_eq!(word(&rig.vdc, 0x100), 0x1234);
        assert!(!rig.vdc.irq());
        rig.through(65);
        assert_eq!(word(&rig.vdc, 0x101), 0xabcd);
        assert_eq!(rig.status(), 0x10);
    }
    let mut vdc_state = vec![0; Vdc::SCALAR_BYTES];
    let mut actual = vec![0; Vdc::SCALAR_BYTES];
    live.vdc.encode_scalar(&mut vdc_state).unwrap();
    restored.vdc.encode_scalar(&mut actual).unwrap();
    assert_eq!(vdc_state, actual);
}

#[test] // Single-source (Mesen2): CG pairs complete at separate fetch slots.
fn restore_after_cg0_keeps_the_fetched_pair_when_vram_changes() {
    let mut live = Rig::new();
    reg(&mut live.vdc, 5, 0x80);
    vram(&mut live.vdc, &[(0, 0x2010), (0x100, 0xff), (0x108, 0xff)]);
    live.through(FIELD + 152);
    let mut restored = live.restored();
    for rig in [&mut live, &mut restored] {
        vram(&mut rig.vdc, &[(0x100, 0)]);
        let pixel = rig.through(FIELD + PICTURE).unwrap();
        assert_eq!((pixel.index(), pixel.layer()), (0x25, Layer::Background));
    }
}

#[test]
fn two_vdcs_share_sync_with_independent_geometry_and_bus() {
    let mut vce = Vce::new();
    let mut pce = Vdc::new(VramGeometry::Pce);
    let mut pcfx = Vdc::new(VramGeometry::PcFx);
    for chip in [&mut pce, &mut pcfx] {
        reg(chip, 0, 0xffff);
        reg(chip, 2, 0x2468);
    }
    for _ in 0..96 {
        let tick = vce.advance().raster;
        let a = pce.clock(tick);
        assert_eq!(a, pcfx.clock(tick));
        if let Some(pixel) = a {
            vce.latch_dot(pixel).unwrap();
        }
    }
    assert_eq!(pce.block(Vdc::VRAM_BLOCK).unwrap().get(0xffff), None);
    assert_eq!(word(&pcfx, 0xffff), 0x2468);
    let mut scalar = vec![0; Vdc::SCALAR_BYTES];
    pce.encode_scalar(&mut scalar).unwrap();
    assert_eq!(pcfx.restore_scalar(&scalar), Err(StateError::Geometry));
    assert_eq!(pcfx.peek_register(0), Some(0));
}

#[test]
fn malformed_scalar_is_rejected_without_affecting_a_vdc() {
    let mut rig = Rig::new();
    rig.through(555);
    let mut scalar = vec![0; Vdc::SCALAR_BYTES];
    rig.vdc.encode_scalar(&mut scalar).unwrap();
    // Geometry byte, 32 LE register words, then the five-bit port selector.
    scalar[65] = 32;
    let before = rig.vdc.beam();
    assert_eq!(rig.vdc.restore_scalar(&scalar), Err(StateError::Value));
    assert_eq!(rig.vdc.beam(), before);
}

#[test]
fn palette_peek_and_lane_updates_do_not_share_an_increment_latch() {
    let mut vce = Vce::new();
    vce.write(2, 0xff);
    vce.write(3, 0xff);
    vce.write(4, 0x63);
    assert_eq!(vce.peek(5), 0xfe);
    assert_eq!(vce.palette_address(), 511);
    vce.write(5, 0xff);
    assert_eq!(vce.palette_address(), 0);
    assert_eq!(vce.block(Vce::PALETTE_BLOCK).unwrap()[511], 0x163);
    vce.write(2, 0xff);
    vce.write(3, 1);
    assert_eq!(vce.read(4), 0x63);
    assert_eq!(vce.read(5), 0xff);
    assert_eq!(vce.palette_address(), 0);
}

#[test] // Single-source (Mesen2): a scheduled dot keeps its old endpoint.
fn split_dcc_and_palette_updates_keep_native_dot_timestamps() {
    let mut vce = Vce::new();
    assert!(vce.advance().raster.dot);
    let first = vce.latch_dot(Pixel::BACKDROP).unwrap();
    vce.write(4, 0x42);
    assert!(!vce.advance().raster.dot);
    vce.write(0, 0x81);
    assert!(!vce.advance().raster.dot);
    assert!(!vce.advance().raster.dot);
    assert!(vce.advance().raster.dot);
    let second = vce.latch_dot(Pixel::BACKDROP).unwrap();
    vce.write(5, 1);
    assert!(!vce.advance().raster.dot);
    assert!(!vce.advance().raster.dot);
    assert!(vce.advance().raster.dot);
    let third = vce.latch_dot(Pixel::BACKDROP).unwrap();
    assert_eq!((first.h, first.period, first.code), (0, 4, 0x400));
    assert_eq!((second.h, second.period, second.code), (4, 3, 0x642));
    assert_eq!((third.h, third.period, third.code), (7, 3, 0x742));
    assert_eq!(vce.resolve(0, Layer::Blank), 1 << 18);
    assert_eq!(vce.resolve(0, Layer::Border), 0x142);
    assert_eq!(vce.resolve(0, Layer::Disabled), 0x542);
}

#[test]
fn all_dividers_keep_the_master_line_and_constant_complete_dot_counts() {
    for (dcc, count) in [(0, 341), (1, 455), (2, 682), (3, 682)] {
        let mut vce = Vce::new();
        vce.write(0, dcc);
        let mut dots = 0;
        for _ in 0..LINE {
            let edge = vce.advance();
            assert_eq!(edge.raster.line, 0);
            assert_eq!(edge.hsync_low, edge.raster.h >= 1128);
            if edge.raster.dot {
                vce.latch_dot(Pixel::BORDER).unwrap();
                dots += 1;
            }
        }
        assert_eq!(dots, count);
        let edge = vce.advance();
        assert_eq!(
            (edge.raster.master, edge.raster.line, edge.raster.h),
            (LINE, 1, 0)
        );
    }
}

#[test] // Single-source (Mesen2): line 262 in progress completes after D2 clears.
fn shortening_frame_finishes_the_current_line() {
    let mut vce = Vce::new();
    vce.write(0, 4);
    let mut tick = vce.advance();
    vce.latch_dot(Pixel::BORDER).unwrap();
    for _ in 0..FIELD {
        tick = vce.advance();
        if tick.raster.dot {
            vce.latch_dot(Pixel::BORDER).unwrap();
        }
    }
    assert_eq!((tick.field, tick.raster.line, tick.raster.h), (0, 262, 0));
    vce.write(0, 0);
    for _ in 0..LINE {
        tick = vce.advance();
        if tick.raster.dot {
            vce.latch_dot(Pixel::BORDER).unwrap();
        }
    }
    assert_eq!((tick.field, tick.raster.line, tick.raster.h), (1, 0, 0));
}

#[test]
fn vce_restore_preserves_pending_dot_and_old_color_after_palette_write() {
    let mut vce = Vce::new();
    let mut restored = Vce::new();
    vce.write(4, 0x77);
    vce.advance();
    let mut image = vec![0; Vce::SCALAR_BYTES];
    vce.encode_scalar(&mut image).unwrap();
    restored.restore_scalar(&image).unwrap();
    restored
        .restore_block(Vce::PALETTE_BLOCK, vce.block(Vce::PALETTE_BLOCK).unwrap())
        .unwrap();
    let expected = NativeDot {
        master: 0,
        h: 0,
        line: 0,
        field: 0,
        period: 4,
        code: 0x477,
    };
    for chip in [&mut vce, &mut restored] {
        assert_eq!(chip.latch_dot(Pixel::BACKDROP), Some(expected));
        chip.write(4, 0x99);
        assert_eq!(chip.held_dot(), Some(expected));
    }
}

#[test] // ADR-0033: the last DMA write still owns its service quantum.
fn pending_cpu_write_waits_past_the_dma_completion_quantum() {
    let mut rig = Rig::new();
    rig.step();
    vram(&mut rig.vdc, &[(9, 0x9876)]);
    reg(&mut rig.vdc, 0, 0x100);
    reg(&mut rig.vdc, 2, 0x4321);
    reg(&mut rig.vdc, 0x0f, 2);
    reg(&mut rig.vdc, 0x10, 9);
    reg(&mut rig.vdc, 0x11, 0x101);
    reg(&mut rig.vdc, 0x12, 0);
    select(&mut rig.vdc, 2);
    rig.through(48);
    assert_eq!(rig.vdc.read(Port::ControlLow).unwrap(), 0x50);
    assert_eq!(rig.status(), 0x40);
    assert_eq!(word(&rig.vdc, 0x100), 0);
    assert_eq!(word(&rig.vdc, 0x101), 0x9876);
    assert_eq!(rig.vdc.write(Port::DataHigh, 0x55), Err(Wait));
    rig.through(51);
    assert_eq!(word(&rig.vdc, 0x100), 0x4321);
    assert!(rig.vdc.ready(Port::DataHigh, Access::Write));
}
