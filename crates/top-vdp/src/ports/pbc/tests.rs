// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::VideoHackDefaults;
use crate::{Config, Level4Ack, PalInterlace, VideoDot};
use alloc::vec::Vec;
use top_bus::av::PixelCode;

#[derive(Default)]
struct Trace {
    slots: Vec<(u16, u16, u16, Option<PbcTransfer>)>,
    dots: Vec<PixelCode>,
}

impl DotSink for Trace {
    fn pbc_slot(&mut self, _: u64, line: u16, dot: u16, slot: u16, transfer: Option<PbcTransfer>) {
        self.slots.push((line, dot, slot, transfer));
    }

    fn ticked(&mut self, _: &Raster, _: u64) {}
    fn source(&mut self, _: u32, _: u64) -> Option<u16> {
        None
    }
    fn dot(&mut self, _: u64, dot: &VideoDot) {
        self.dots.push(dot.code);
    }
}

fn ports(line: u16, display: bool) -> Ports {
    let mut ports = Ports::new(
        Config {
            region: Region::Ntsc,
            pal_interlace: PalInterlace::Fixed313,
            level4_ack: Level4Ack::Horizontal,
        },
        0,
    );
    ports.enable_pbc();
    assert!(ports.vram.write(0, &[0; 0x4000]));
    ports.palette.fill(0);
    let raster = &mut ports.raster.state;
    raster.h = 10; // d=0
    raster.v = line;
    raster.reg[0] = 4;
    raster.reg[1] = u8::from(display) << 6;
    raster.reg[2] = 0xff; // Name table away from tile zero.
    ports
}

fn command(ports: &mut Ports, address: u16, code: u8) {
    let [low, high] = address.to_le_bytes();
    ports.pbc_write_control(low).unwrap();
    ports.pbc_write_control(high | code << 6).unwrap();
}

fn clock(ports: &mut Ports, trace: &mut Trace, dots: core::ops::Range<u64>) {
    for dot in dots {
        ports
            .pbc_clock_dot(dot * u64::from(DOT_TICKS), VideoHacks::PBC_DEFAULT, trace)
            .unwrap();
    }
}

#[test]
fn active_and_preactive_trace_all_nineteen_opportunities_in_raster_order() {
    // Slot 14 starts at d=293 (PBC slot schedule, item 1). Order starts at
    // d=0. The v counter increments before the final eleven. Row 191 keeps
    // the active schedule only to slot 28 and is covered separately.
    let expected = [
        (3, 40),
        (35, 56),
        (67, 72),
        (99, 88),
        (131, 104),
        (163, 120),
        (195, 136),
        (227, 152),
        (257, 167),
        (259, 168),
        (261, 169),
        (263, 170),
        (289, 12),
        (291, 13),
        (293, 14),
        (295, 15),
        (297, 16),
        (323, 29),
        (325, 30),
    ];
    for line in [0, 190, 511] {
        let mut vdp = ports(line, true);
        command(&mut vdp, 0x3ff8, 1);
        for value in 0..20 {
            vdp.pbc_write_data(value).unwrap();
        }
        let mut trace = Trace::default();
        clock(&mut vdp, &mut trace, 0..342);
        assert_eq!(trace.slots.len(), expected.len());
        for (i, (&(row, dot, slot, transfer), &(d, s))) in
            trace.slots.iter().zip(&expected).enumerate()
        {
            assert_eq!((row, dot, slot), (line, d, s));
            assert_eq!(
                transfer,
                Some(PbcTransfer::Vram {
                    address: (0x3ff8 + u16::try_from(i).unwrap()) & 0x3fff,
                    value: u8::try_from(i).unwrap(),
                })
            );
        }
        assert_eq!(word(vdp.pbc().0.bytes(), QUEUE_COUNT), 1);
    }
}

const BLANK_REFRESH: [u16; 5] = [32, 64, 96, 128, 160];

#[test]
fn blank_line_and_display_disabled_service_all_but_five_refresh_slots() {
    for (line, display) in [(192, true), (0, false), (511, false)] {
        let mut vdp = ports(line, display);
        command(&mut vdp, 0x200, 1);
        vdp.pbc_write_data(0x5a).unwrap();
        let mut trace = Trace::default();
        clock(&mut vdp, &mut trace, 0..342);
        assert_eq!(
            trace.slots[0],
            (
                line,
                1,
                39,
                Some(PbcTransfer::Vram {
                    address: 0x200,
                    value: 0x5a
                })
            )
        );
        let expected: Vec<_> = (0..171)
            .map(|i| (line, 2 * i + 1, (i + 39) % 171))
            .filter(|(_, _, slot)| !BLANK_REFRESH.contains(slot))
            .collect();
        assert_eq!(expected.len(), 166);
        assert!(
            trace
                .slots
                .iter()
                .map(|&(row, dot, slot, _)| (row, dot, slot))
                .eq(expected)
        );
    }
}

#[test]
fn schedule_changes_at_slot_29_after_v_increments() {
    // Row 191 turns blank and the row before line 511 turns active at d=323.
    for (line, before, after) in [(191, 17, 9), (510, 157, 2)] {
        let mut vdp = ports(line, true);
        let mut trace = Trace::default();
        clock(&mut vdp, &mut trace, 0..342);
        let split = trace.slots.partition_point(|&(_, dot, ..)| dot < 323);
        assert_eq!((split, trace.slots.len() - split), (before, after));
        assert_eq!((trace.slots[split].1, trace.slots[split].2), (323, 29));
        assert!(trace.slots.iter().all(|&(row, ..)| row == line));
    }
}

#[test]
fn display_enable_selects_the_schedule_of_the_next_slot() {
    let mut vdp = ports(0, true);
    let mut trace = Trace::default();
    clock(&mut vdp, &mut trace, 0..100);
    vdp.raster.state.reg[1] &= !0x40;
    clock(&mut vdp, &mut trace, 100..106);
    vdp.raster.state.reg[1] |= 0x40;
    clock(&mut vdp, &mut trace, 106..132);
    let slots: Vec<_> = trace
        .slots
        .iter()
        .map(|&(_, dot, slot, _)| (dot, slot))
        .collect();
    assert_eq!(
        slots,
        [
            (3, 40),
            (35, 56),
            (67, 72),
            (99, 88),
            (101, 89),
            (103, 90),
            (105, 91),
            (131, 104)
        ]
    );
}

#[test]
fn strobe_on_a_slot_defers_and_cram_is_visible_on_its_commit_pixel() {
    let mut vdp = ports(0, true);
    let mut trace = Trace::default();
    command(&mut vdp, 0, 3);
    // Strobe at d=3, after the scheduler has sampled the due dot and slot.
    clock(&mut vdp, &mut trace, 0..4);
    vdp.pbc_write_data(3).unwrap();
    command(&mut vdp, 0, 1); // The queued transfer keeps its CRAM route.
    clock(&mut vdp, &mut trace, 4..36);
    assert_eq!(
        trace.slots,
        [
            (0, 3, 40, None),
            (
                0,
                35,
                56,
                Some(PbcTransfer::Cram {
                    address: 0,
                    value: 3
                })
            )
        ]
    );
    assert_eq!(trace.dots[34], PixelCode(PixelCode::MD_MODE4));
    assert_eq!(trace.dots[35], PixelCode(PixelCode::MD_MODE4 | 6));
}

#[test]
fn vram_write_reaches_the_later_tile_fetch_and_ordered_refill() {
    let mut vdp = ports(0, true);
    command(&mut vdp, 1, 3);
    vdp.pbc_write_data(3).unwrap();
    let mut trace = Trace::default();
    clock(&mut vdp, &mut trace, 0..6);
    command(&mut vdp, 0, 1);
    vdp.pbc_write_data(0xff).unwrap();
    command(&mut vdp, 0, 0);
    assert_eq!(vdp.pbc_peek_data(), 0);
    clock(&mut vdp, &mut trace, 6..70);
    assert_eq!(trace.dots[47], PixelCode(PixelCode::MD_MODE4));
    assert_eq!(trace.dots[48], PixelCode(PixelCode::MD_MODE4 | 6));
    assert_eq!(
        trace.slots[2].3,
        Some(PbcTransfer::Read {
            address: 0,
            value: 0xff
        })
    );
    assert_eq!(vdp.pbc_peek_data(), 0xff);
}
