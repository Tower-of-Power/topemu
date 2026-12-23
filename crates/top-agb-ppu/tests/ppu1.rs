// SPDX-License-Identifier: MPL-2.0
//! Synthetic vectors for notes 1–4, 6, 8 and 11. All times are master cycles.

use VideoSpace::{Oam, Palette, Vram};
use top_agb_ppu::{
    AgbPpu, AgbPpuState,
    ports::{AgbPixelSink, Mmio, PortGrant, PortOp, PpuSignals, VideoBeat, VideoSpace},
};
use top_bus::Size;
use top_state::{MemBlock, Pod, Put, Stateful};
use top_time::gba::MasterCycle;

const LINE_0: u64 = 2690;
const FRAME: u64 = 280_896;
const RED: u16 = 0x001f;
const GREEN: u16 = 0x03e0;
const BLUE: u16 = 0x7c00;

#[derive(Default)]
struct Pixels(Vec<(u64, u16, u16, u16)>);

impl AgbPixelSink for Pixels {
    fn pixel(&mut self, at: MasterCycle, x: u16, y: u16, color: u16) {
        self.0.push((at.0, x, y, color));
    }
}

struct Discard;

impl AgbPixelSink for Discard {
    fn pixel(&mut self, _: MasterCycle, _: u16, _: u16, _: u16) {}
}

const fn edge(line: u16, cycle: u16) -> MasterCycle {
    MasterCycle(LINE_0 + line as u64 * 1232 + cycle as u64)
}

fn step(ppu: &mut AgbPpu, at: MasterCycle) -> PpuSignals {
    ppu.advance_edge(at, &mut Discard)
}

fn reg(ppu: &mut AgbPpu, at: MasterCycle, offset: u16, size: Size, value: u32) {
    ppu.mmio(
        at,
        Mmio::Write {
            offset,
            size,
            value,
        },
    );
}

fn beat(space: VideoSpace, addr: u32, size: Size) -> VideoBeat {
    VideoBeat {
        space,
        addr,
        size,
        lanes: (1 << size as u8) - 1,
    }
}

fn write(ppu: &mut AgbPpu, at: MasterCycle, beat: VideoBeat, value: u32) {
    assert_eq!(ppu.try_port(at, beat), PortGrant::Ready);
    ppu.apply_port(at, beat, PortOp::Write(value));
}

fn seed(ppu: &mut AgbPpu, space: VideoSpace, addr: u32, value: u16) {
    write(
        ppu,
        MasterCycle(0),
        beat(space, addr, Size::Word),
        u32::from(value),
    );
}

fn start_text(bg: u8, hofs: u16, control: u16) -> AgbPpu {
    let mut ppu = AgbPpu::new();
    let reset = MasterCycle(0);
    reg(&mut ppu, reset, 0, Size::Word, 0x100 << bg);
    reg(
        &mut ppu,
        reset,
        8 + 2 * u16::from(bg),
        Size::Word,
        u32::from(control),
    );
    reg(
        &mut ppu,
        reset,
        0x10 + 4 * u16::from(bg),
        Size::Word,
        u32::from(hofs),
    );
    ppu
}

fn flat_bg() -> AgbPpu {
    let mut ppu = start_text(0, 0, 0x0800);
    for row in 0..8 {
        for half in [0, 2] {
            seed(&mut ppu, Vram, row * 4 + half, 0x1111);
        }
    }
    for (index, color) in [(1, RED), (2, GREEN), (3, BLUE)] {
        seed(&mut ppu, Palette, 2 * index, color);
    }
    ppu
}

// Vector 1, through the last HBlank in the field. IF publication is one
// board cycle after the returned request. The board owns that extra cycle.
#[test]
fn raster_flags_and_irq_dma_strobes() {
    let mut ppu = AgbPpu::new();
    assert_eq!(ppu.raster(), (225, 1006));
    assert_eq!(ppu.next_field_edge(), MasterCycle(199_810));
    reg(&mut ppu, MasterCycle(0), 4, Size::Word, 0xe338);
    step(&mut ppu, edge(159, 1005));

    let status = |ppu: &AgbPpu| ppu.peek_mmio(4, Size::Byte).value & 7;
    assert_eq!(step(&mut ppu, edge(159, 1006)), PpuSignals::default());
    assert_eq!(status(&ppu), 0);
    let s = step(&mut ppu, edge(159, 1007));
    assert!(s.hblank);
    assert_eq!(s.irq_bits, 0);
    assert_eq!(status(&ppu), 2);
    assert_eq!(step(&mut ppu, edge(159, 1008)).irq_bits, 2);
    assert_eq!(step(&mut ppu, edge(159, 1009)).irq_bits, 0);
    step(&mut ppu, edge(159, 1231));
    let s = step(&mut ppu, edge(160, 0));
    assert!(s.vblank);
    assert_eq!(s.irq_bits, 0);
    assert_eq!(status(&ppu), 1);
    assert_eq!(step(&mut ppu, edge(160, 1)).irq_bits, 1);
    assert_eq!(step(&mut ppu, edge(160, 2)).irq_bits, 0);
    assert_eq!(ppu.next_field_edge(), MasterCycle(199_810 + FRAME));

    step(&mut ppu, edge(226, 1231));
    assert_eq!(step(&mut ppu, edge(227, 0)), PpuSignals::default());
    assert_eq!(status(&ppu), 0);
    assert_eq!(step(&mut ppu, edge(227, 1)).irq_bits, 0);
    assert_eq!(status(&ppu), 4);
    assert_eq!(step(&mut ppu, edge(227, 2)).irq_bits, 4);
    assert_eq!(step(&mut ppu, edge(227, 3)).irq_bits, 0);
    assert!(!step(&mut ppu, edge(227, 1007)).hblank);
    assert_eq!(status(&ppu), 6);
    step(&mut ppu, edge(228, 0));
    assert_eq!(ppu.raster(), (0, 0));
    assert_eq!(ppu.peek_mmio(6, Size::Word).value, 0);
}

/// An unsettled read is what the settled device answers on every cycle up to
/// its next strobe, across line, blank and match edges.
#[test]
fn unsettled_reads_hold_until_the_next_strobe() {
    const READS: [(u16, Size); 6] = [
        (0, Size::Long),
        (4, Size::Byte),
        (5, Size::Byte),
        (4, Size::Word),
        (4, Size::Long),
        (6, Size::Word),
    ];
    let lines = [0, 1, 2, 159, 160, 226, 227];
    for (line, status) in lines
        .into_iter()
        .flat_map(|line| [line, line + 1, 200].map(|target| (line, u32::from(target) << 8 | 0x18)))
    {
        let mut ppu = AgbPpu::new();
        reg(&mut ppu, MasterCycle(0), 4, Size::Word, status);
        let first = edge(line, 1000);
        step(&mut ppu, first);
        let mut at = first.0;
        while at < first.0 + 1300 {
            let strobe = ppu.next_strobe().0;
            let held = READS.map(|(offset, size)| ppu.peek_unsettled(offset, size));
            for later in at + 1..strobe {
                step(&mut ppu, MasterCycle(later));
                let settled = READS.map(|(offset, size)| ppu.peek_mmio(offset, size));
                assert_eq!(held, settled, "line {line} status {status:#x} {at} {later}");
            }
            step(&mut ppu, MasterCycle(strobe));
            at = strobe;
        }
    }
}

#[test]
fn compare_write_only_requests_on_rising_match() {
    let mut ppu = AgbPpu::new();
    reg(&mut ppu, MasterCycle(0), 4, Size::Word, 0x0720);
    let at = edge(42, 400);
    step(&mut ppu, at);
    reg(&mut ppu, at, 5, Size::Byte, 42);
    assert_eq!(ppu.peek_mmio(4, Size::Byte).value, 0x24);
    assert_eq!(step(&mut ppu, at.checked_add(1).unwrap()).irq_bits, 4);
    let next = at.checked_add(2).unwrap();
    assert_eq!(step(&mut ppu, next).irq_bits, 0);
    reg(&mut ppu, next, 4, Size::Word, 0x2a20);
    assert_eq!(step(&mut ppu, at.checked_add(3).unwrap()).irq_bits, 0);
}

#[test]
fn text_map_blocks_flips_and_debug_views() {
    let mut ppu = start_text(0, 256, 0xc800);
    reg(&mut ppu, MasterCycle(0), 0x12, Size::Word, 256);
    seed(&mut ppu, Vram, 11 * 0x800, 0x3c02);
    seed(&mut ppu, Vram, 94, 0x9000);
    seed(&mut ppu, Palette, 0x39 * 2, RED);
    assert_eq!(ppu.tilemap_entry(0, 32, 32), Some(0x3c02));
    assert_eq!(ppu.tile_texel(64, false, 7, 7), Some(9));
    assert_eq!(ppu.palette_color(false, 0x39), RED);
    step(&mut ppu, MasterCycle(LINE_0 + FRAME - 1));
    let mut out = Pixels::default();
    // The pair is labelled c=52. The merge interval closes at c=53.
    ppu.advance_edge(MasterCycle(LINE_0 + FRAME + 52), &mut out);
    assert!(out.0.is_empty());
    ppu.advance_edge(MasterCycle(LINE_0 + FRAME + 53), &mut out);
    assert_eq!(
        out.0,
        [
            (LINE_0 + FRAME + 53, 0, 0, RED),
            (LINE_0 + FRAME + 53, 1, 0, 0)
        ]
    );
}

fn bg_grants(ppu: &mut AgbPpu, from: u16, until: u16) -> Vec<u16> {
    step(ppu, edge(2, from - 1));
    let probe = beat(Vram, 0x9000, Size::Word);
    (from..=until)
        .filter(|&cycle| {
            let at = edge(2, cycle);
            step(ppu, at);
            ppu.try_port(at, probe) == PortGrant::Retry
        })
        .collect()
}

#[test]
fn text_bus_trace_and_last_packet() {
    let maps = (32..=992).step_by(32);
    let expected: Vec<_> = maps.flat_map(|map| [map, map + 4, map + 20]).collect();
    assert_eq!(bg_grants(&mut start_text(0, 0, 0), 1, 1012), expected);
    assert_eq!(
        bg_grants(&mut start_text(0, 0, 0x80), 1, 63),
        [32, 36, 44, 52, 60]
    );
    assert_eq!(bg_grants(&mut start_text(0, 7, 0), 1, 10), [4, 8]);
    assert_eq!(
        bg_grants(&mut start_text(3, 6, 0), 1003, 1031),
        [1003, 1007, 1023]
    );
    assert_eq!(bg_grants(&mut start_text(2, 5, 0), 1006, 1031), [1006]);
}

#[test]
fn native_port_widths_aliases_lane_masks_and_open_mmio() {
    let mut ppu = AgbPpu::new();
    let at = MasterCycle(0);
    for (space, addr) in [(Palette, 0x401), (Vram, 1), (Oam, 1), (Vram, 0x10001)] {
        write(&mut ppu, at, beat(space, addr, Size::Byte), 0xa5);
    }
    assert_eq!(ppu.palette_color(false, 0), 0xa5a5);
    for (space, addr, expect) in [(Vram, 0, 0xa5a5), (Oam, 0, 0), (Vram, 0x10000, 0)] {
        assert_eq!(ppu.peek_port(beat(space, addr, Size::Word)), expect);
    }
    seed(&mut ppu, Vram, 0x10000, 0xabcd);
    let mode0 = ppu.begin_read();
    reg(&mut ppu, at, 0, Size::Byte, 3);
    seed(&mut ppu, Vram, 0x1c000, 0x1234);
    seed(&mut ppu, Vram, 0x18000, 0x5678);
    assert_eq!(ppu.peek_port(beat(Vram, 0x14000, Size::Word)), 0x1234);
    let hole = beat(Vram, 0x18000, Size::Word);
    assert_eq!(ppu.peek_port(hole), 0);
    assert_eq!(ppu.finish_read(at, hole, mode0), 0xabcd);
    assert_eq!(ppu.peek_port(beat(Vram, 0x10000, Size::Word)), 0xabcd);
    write(
        &mut ppu,
        at,
        VideoBeat {
            lanes: 2,
            ..beat(Oam, 0x401, Size::Long)
        },
        0x1234_5678,
    );
    assert_eq!(ppu.sprite(0).unwrap().attr0, 0x5600);
    assert_eq!(ppu.peek_mmio(0x10, Size::Long).decoded_lanes, 0);
    assert_eq!(ppu.peek_mmio(0x50, Size::Long).decoded_lanes, 15);
}

#[test]
fn split_read_keeps_the_start_mapping_through_both_grants() {
    let mut ppu = AgbPpu::new();
    seed(&mut ppu, Vram, 0x10000, 0xabcd);
    seed(&mut ppu, Vram, 0x10002, 0x5678);
    let at = MasterCycle(0);
    let mapping = ppu.begin_read();
    let low = beat(Vram, 0x18000, Size::Word);
    let high = beat(Vram, 0x18002, Size::Word);
    let full = beat(Vram, 0x18000, Size::Long);

    let t1 = at.checked_add(1).unwrap();
    step(&mut ppu, t1);
    assert_eq!(ppu.try_read_port(t1, low, mapping), PortGrant::Ready);
    reg(&mut ppu, t1, 0, Size::Byte, 3);
    let t2 = at.checked_add(2).unwrap();
    step(&mut ppu, t2);
    assert_eq!(ppu.try_read_port(t2, high, mapping), PortGrant::Ready);
    assert_eq!(ppu.finish_read(t2, full, mapping), 0x5678_abcd);
    assert_eq!(ppu.peek_port(full), 0);
}

#[derive(Default)]
struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn checkpoint(ppu: &AgbPpu) -> AgbPpu {
    let mut state = AgbPpuState::default();
    ppu.save_scalars(&mut state);
    let mut wire = Bytes::default();
    state.put(&mut wire);
    let mut decoded = AgbPpuState::default();
    let mut input = wire.0.as_slice();
    decoded.get(&mut input).unwrap();
    assert!(input.is_empty());
    AgbPpu::validate(&decoded, &()).unwrap();
    let mut restored = AgbPpu::new();
    restored.load_scalars(&decoded);
    let mut blocks: Vec<(top_state::MemId, Vec<u8>)> = Vec::new();
    ppu.blocks(|mem: &MemBlock| blocks.push((mem.id(), mem.bytes().to_vec())));
    let mut blocks = blocks.into_iter();
    restored.blocks_mut(|mem| {
        let (id, bytes) = blocks.next().unwrap();
        assert_eq!(mem.id(), id);
        assert!(mem.write(0, &bytes));
    });
    restored
}

#[test]
fn bg_old_data_for_cpu_and_dma_and_cuts_through_retry() {
    let port = beat(Vram, 4, Size::Word);
    // CPU and DMA both drive this seam. Exercise read and write grant
    // attempts for each, and keep the held beat in the caller at a cut.
    for op in [
        PortOp::Read,
        PortOp::Write(0x2222),
        PortOp::Read,
        PortOp::Write(0x2222),
    ] {
        let mut ppu = flat_bg();
        step(&mut ppu, edge(1, 35));
        let mut before_fetch = checkpoint(&ppu);
        step(&mut ppu, edge(1, 36));
        assert_eq!(ppu.try_port(edge(1, 36), port), PortGrant::Retry);
        assert_eq!(ppu.peek_port(port), 0x1111);
        let mut at_fetch = checkpoint(&ppu);
        assert_eq!(at_fetch.try_port(edge(1, 36), port), PortGrant::Retry);
        for ppu in [&mut ppu, &mut before_fetch, &mut at_fetch] {
            step(ppu, edge(1, 37));
            assert_eq!(ppu.try_port(edge(1, 37), port), PortGrant::Ready);
            if op == PortOp::Read {
                assert_eq!(ppu.apply_port(edge(1, 37), port, op), 0x1111);
            } else {
                ppu.apply_port(edge(1, 37), port, op);
                assert_eq!(ppu.peek_port(port), 0x2222);
            }
            let mut out = Pixels::default();
            ppu.advance_edge(edge(1, 61), &mut out);
            assert_eq!(
                out.0.iter().map(|pixel| pixel.3).collect::<Vec<_>>(),
                [RED; 4]
            );
        }
    }

    let mut early = flat_bg();
    step(&mut early, edge(1, 35));
    write(&mut early, edge(1, 35), port, 0x2222);
    let mut out = Pixels::default();
    early.advance_edge(edge(1, 61), &mut out);
    assert_eq!(
        out.0.iter().map(|pixel| pixel.3).collect::<Vec<_>>(),
        [GREEN; 4]
    );
}

#[test]
fn palette_phase_and_restore_between_pixel_halves() {
    for (attempt, expected) in [(46, [GREEN, GREEN]), (47, [RED, GREEN])] {
        let mut ppu = flat_bg();
        let port = beat(Palette, 2, Size::Word);
        step(&mut ppu, edge(1, attempt));
        let grant = ppu.try_port(edge(1, attempt), port);
        let granted = if attempt == 47 {
            assert_eq!(grant, PortGrant::Retry);
            step(&mut ppu, edge(1, 48));
            48
        } else {
            assert_eq!(grant, PortGrant::Ready);
            46
        };
        write(&mut ppu, edge(1, granted), port, u32::from(GREEN));
        step(&mut ppu, edge(1, 49));
        let restored = checkpoint(&ppu);
        for mut ppu in [ppu, restored] {
            let mut out = Pixels::default();
            ppu.advance_edge(edge(1, 53), &mut out);
            assert_eq!(
                out.0.iter().map(|pixel| pixel.3).collect::<Vec<_>>(),
                expected
            );
        }
    }
}

#[test]
fn word_write_splits_at_contended_high_half() {
    let mut ppu = flat_bg();
    let low = beat(Vram, 4, Size::Word);
    let high = beat(Vram, 6, Size::Word);
    step(&mut ppu, edge(1, 34));
    step(&mut ppu, edge(1, 35));
    write(&mut ppu, edge(1, 35), low, 0x3333);
    step(&mut ppu, edge(1, 36));
    assert_eq!(ppu.try_port(edge(1, 36), high), PortGrant::Retry);
    let whole = beat(Vram, 4, Size::Long);
    assert_eq!(ppu.peek_port(whole), 0x1111_3333);
    step(&mut ppu, edge(1, 37));
    write(&mut ppu, edge(1, 37), high, 0x2222);
    let mut out = Pixels::default();
    ppu.advance_edge(edge(1, 77), &mut out);
    assert_eq!(
        out.0.iter().map(|pixel| pixel.3).collect::<Vec<_>>(),
        [BLUE, BLUE, BLUE, BLUE, GREEN, GREEN, GREEN, GREEN]
    );
}

fn objects(dispcnt: u16) -> AgbPpu {
    let mut ppu = AgbPpu::new();
    reg(
        &mut ppu,
        MasterCycle(0),
        0,
        Size::Word,
        u32::from(dispcnt | 0x1000),
    );
    for n in 0..128 {
        seed(&mut ppu, Oam, 8 * n, 0x0200);
    }
    seed(&mut ppu, Oam, 0, 1);
    for row in 0..8 {
        for half in [0, 2] {
            seed(&mut ppu, Vram, 0x10000 + row * 4 + half, 0x1111);
        }
    }
    seed(&mut ppu, Palette, 0x202, RED);
    seed(&mut ppu, Palette, 0x204, BLUE);
    ppu
}

#[test]
fn oam_and_obj_sample_after_their_label() {
    let attr = beat(Oam, 0, Size::Long);
    let tile = beat(Vram, 0x10000, Size::Word);
    let mut ppu = objects(0);
    for c in 40..=51 {
        let at = edge(0, c);
        step(&mut ppu, at);
        assert_eq!(
            ppu.try_port(at, attr) == PortGrant::Retry,
            [41, 43, 45, 51].contains(&c)
        );
        assert_eq!(
            ppu.try_port(at, tile) == PortGrant::Retry,
            [45, 47, 49, 51].contains(&c)
        );
        if c == 46 {
            write(&mut ppu, at, tile, 0x2222);
        }
    }
    step(&mut ppu, edge(0, 1231));
    let mut out = Pixels::default();
    ppu.advance_edge(edge(1, 61), &mut out);
    assert_eq!(
        out.0.iter().map(|pixel| pixel.3).collect::<Vec<_>>(),
        [RED, RED, BLUE, BLUE]
    );

    for (attempt, expected) in [(40, 0), (41, RED)] {
        let mut ppu = objects(0);
        step(&mut ppu, edge(0, attempt));
        let grant = if attempt == 41 {
            assert_eq!(ppu.try_port(edge(0, 41), attr), PortGrant::Retry);
            step(&mut ppu, edge(0, 42));
            42
        } else {
            40
        };
        write(&mut ppu, edge(0, grant), attr, 0x0200);
        step(&mut ppu, edge(0, 1231));
        let mut out = Pixels::default();
        ppu.advance_edge(edge(1, 53), &mut out);
        assert_eq!(
            out.0.iter().map(|pixel| pixel.3).collect::<Vec<_>>(),
            [expected; 2]
        );
    }
}

#[test]
fn bitmap_obj_boundary_is_checked_after_tile_addressing() {
    for (mode, tile_number, expected) in [
        (0, 511, true),
        (0, 512, true),
        (3, 511, false),
        (3, 512, true),
    ] {
        let mut ppu = objects(mode);
        seed(&mut ppu, Oam, 4, tile_number);
        let addr = 0x10000 + 32 * u32::from(tile_number);
        seed(&mut ppu, Vram, addr, 0x1111);
        let probe = beat(Vram, addr, Size::Word);
        step(&mut ppu, edge(0, 45));
        assert_eq!(
            ppu.try_port(edge(0, 45), probe) == PortGrant::Retry,
            expected
        );
        step(&mut ppu, edge(0, 1231));
        let mut out = Pixels::default();
        ppu.advance_edge(edge(1, 53), &mut out);
        assert_eq!(out.0[0].3, if expected { RED } else { 0 });
    }
}

#[test]
fn latched_mapping_controls_the_busy_bank() {
    let mut ppu = objects(3);
    let before = edge(0, 44);
    step(&mut ppu, before);
    let mapping = ppu.begin_read();
    reg(&mut ppu, before, 0, Size::Byte, 0);
    let at = edge(0, 45);
    step(&mut ppu, at);
    let alias = beat(Vram, 0x18000, Size::Word);
    assert_eq!(ppu.try_port(at, alias), PortGrant::Retry);
    assert_eq!(ppu.try_read_port(at, alias, mapping), PortGrant::Ready);
    assert_eq!(ppu.finish_read(at, alias, mapping), 0);
}

#[test]
fn affine_obj_setup_and_doubled_bounds() {
    let mut ppu = objects(0);
    seed(&mut ppu, Oam, 0, 0x0101);
    seed(&mut ppu, Oam, 6, 0x0100);
    seed(&mut ppu, Oam, 30, 0x0100);
    assert_eq!(ppu.sprite(0).unwrap().matrix, [256, 0, 0, 256]);
    let attr = beat(Oam, 0, Size::Long);
    let tile = beat(Vram, 0x10000, Size::Word);
    for c in 40..=69 {
        let at = edge(0, c);
        step(&mut ppu, at);
        assert_eq!(
            ppu.try_port(at, attr) == PortGrant::Retry,
            [41, 43, 45, 47, 49, 51, 53, 69].contains(&c)
        );
        assert_eq!(
            ppu.try_port(at, tile) == PortGrant::Retry,
            c >= 55 && c % 2 == 1
        );
    }

    let mut ppu = objects(0);
    seed(&mut ppu, Oam, 0, 0x0301);
    seed(&mut ppu, Oam, 6, 0x0100);
    seed(&mut ppu, Oam, 30, 0x0100);
    step(&mut ppu, edge(5, 0));
    let mut out = Pixels::default();
    ppu.advance_edge(edge(5, 109), &mut out);
    let expected = [
        0, 0, 0, 0, RED, RED, RED, RED, RED, RED, RED, RED, 0, 0, 0, 0,
    ];
    assert_eq!(
        out.0.iter().map(|pixel| pixel.3).collect::<Vec<_>>(),
        expected
    );
}

#[test]
fn sprite_budget_stops_even_when_oam_and_pixels_remain() {
    let probe = beat(Vram, 0x10000, Size::Word);
    for (mode, line, last) in [(0x20, 0, 1003), (0, 1, 39)] {
        let mut ppu = objects(mode);
        for n in 0..10 {
            seed(&mut ppu, Oam, 8 * n, 0x0300);
            seed(&mut ppu, Oam, 8 * n + 2, 0xc000);
        }
        seed(&mut ppu, Vram, 0x10000 + 36 * 32, 0x1111);
        step(&mut ppu, edge(line, last));
        assert_eq!(ppu.try_port(edge(line, last), probe), PortGrant::Retry);
        let mut restored = checkpoint(&ppu);
        for offset in [2, 4] {
            let at = edge(line, last + offset);
            step(&mut restored, at);
            assert_eq!(restored.try_port(at, probe), PortGrant::Ready);
        }
    }
}

#[test]
fn priority_resolves_oam_then_obj_bg_and_bg_number_ties() {
    let mut ppu = objects(0);
    let reset = MasterCycle(0);
    reg(&mut ppu, reset, 0, Size::Word, 0x1300);
    reg(&mut ppu, reset, 8, Size::Word, 0x0801);
    reg(&mut ppu, reset, 10, Size::Word, 0x0901);
    seed(&mut ppu, Oam, 0, 2);
    seed(&mut ppu, Oam, 4, 0x0400);
    seed(&mut ppu, Oam, 8, 2);
    seed(&mut ppu, Oam, 12, 0x1400);
    seed(&mut ppu, Palette, 0x222, BLUE);
    for row in 0..8 {
        for half in [0, 2] {
            seed(&mut ppu, Vram, row * 4 + half, 0x1111);
            seed(&mut ppu, Vram, 32 + row * 4 + half, 0x2222);
        }
    }
    seed(&mut ppu, Vram, 9 * 0x800, 1);
    seed(&mut ppu, Vram, 9 * 0x800 + 2, 1);
    seed(&mut ppu, Palette, 2, GREEN);
    seed(&mut ppu, Palette, 4, BLUE);
    step(&mut ppu, edge(2, 0));
    let mut out = Pixels::default();
    ppu.advance_edge(edge(2, 85), &mut out);
    assert_eq!(
        out.0.iter().map(|pixel| pixel.3).collect::<Vec<_>>(),
        [RED, RED, RED, RED, RED, RED, RED, RED, GREEN, GREEN]
    );
}

mod ppu2;

#[test]
fn debugger_decodes_affine_map_and_independent_bitmap_pages() {
    let mut ppu = AgbPpu::new();
    let at = MasterCycle(0);
    reg(&mut ppu, at, 0, Size::Word, 2);
    reg(&mut ppu, at, 0x0c, Size::Word, 0x0204);
    seed(&mut ppu, Vram, 0x4040, 2);
    seed(&mut ppu, Palette, 4, BLUE);
    // BG2 uses one map byte per tile, so x=8 reads the high byte.
    seed(&mut ppu, Vram, 0x1000, 0x0107);
    assert_eq!(ppu.map_shape(2), Some((16, 16, true)));
    assert_eq!(ppu.map_color(2, 8, 0), Some(BLUE));
    assert_eq!(ppu.map_shape(0), None);

    reg(&mut ppu, at, 0, Size::Word, 4);
    seed(&mut ppu, Vram, 0, 2);
    seed(&mut ppu, Vram, 0xa000, 3);
    seed(&mut ppu, Palette, 6, GREEN);
    assert_eq!(ppu.bitmap_color(0, 0, 0), Some(BLUE));
    assert_eq!(ppu.bitmap_color(1, 0, 0), Some(GREEN));
    assert_eq!(ppu.bitmap_color(0, 240, 0), None);

    reg(&mut ppu, at, 0, Size::Word, 3);
    assert_eq!(ppu.bitmap_shape(1), None);
    reg(&mut ppu, at, 0, Size::Word, 5);
    seed(&mut ppu, Vram, 0xa000, RED);
    assert_eq!(ppu.bitmap_shape(1), Some((160, 128)));
    assert_eq!(ppu.bitmap_color(1, 0, 0), Some(RED));
}

#[test]
fn debugger_window_bounds_wrap_and_oam_budget_follows_dispcnt() {
    let mut ppu = objects(0);
    let at = MasterCycle(0);
    reg(&mut ppu, at, 0, Size::Word, 0x3020);
    reg(&mut ppu, at, 0x40, Size::Word, 0xc80a);
    reg(&mut ppu, at, 0x44, Size::Word, 0x1234);
    assert_eq!(ppu.preview_window(220, 32), 0);
    assert_eq!(ppu.preview_window(9, 32), 0);
    assert_eq!(ppu.preview_window(10, 32), 2);
    assert_eq!(ppu.preview_window(220, 52), 2);
    assert_eq!(ppu.object_line_cost(0), (256, 964));
    assert!(ppu.object_line_cost(1).0 > 256);
    let sprite = ppu.sprite(0).unwrap();
    assert_eq!(ppu.sprite_color(sprite, 0, 0), Some(RED));
}
