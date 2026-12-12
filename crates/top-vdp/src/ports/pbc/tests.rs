// SPDX-License-Identifier: MPL-2.0
use super::*;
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
    // Source-dot and trace indices from the accepted rotation, in order
    // starting at d=0. The v counter increments before the final eleven.
    let expected = [
        (5, 40),
        (37, 56),
        (69, 72),
        (101, 88),
        (133, 104),
        (165, 120),
        (197, 136),
        (229, 152),
        (259, 167),
        (261, 168),
        (263, 169),
        (265, 170),
        (291, 12),
        (293, 13),
        (295, 14),
        (297, 15),
        (299, 16),
        (325, 29),
        (327, 30),
    ];
    for line in [0, 191, 511] {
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

#[test]
fn blank_line_and_display_disabled_service_each_two_dot_slot() {
    for (line, display) in [(192, true), (0, false), (511, false)] {
        let mut vdp = ports(line, display);
        command(&mut vdp, 0x200, 1);
        vdp.pbc_write_data(0x5a).unwrap();
        let mut trace = Trace::default();
        clock(&mut vdp, &mut trace, 0..342);
        assert_eq!(trace.slots.len(), 171);
        assert_eq!(
            trace.slots[0],
            (
                line,
                1,
                38,
                Some(PbcTransfer::Vram {
                    address: 0x200,
                    value: 0x5a
                })
            )
        );
        assert!(
            trace
                .slots
                .iter()
                .zip((1..342).step_by(2))
                .all(|(entry, dot)| { entry.0 == line && entry.1 == dot })
        );
    }
}

#[test]
fn strobe_on_a_slot_defers_and_cram_is_visible_on_its_commit_pixel() {
    let mut vdp = ports(0, true);
    let mut trace = Trace::default();
    command(&mut vdp, 0, 3);
    // Strobe at d=5, after the scheduler has sampled the due dot and slot.
    clock(&mut vdp, &mut trace, 0..6);
    vdp.pbc_write_data(3).unwrap();
    command(&mut vdp, 0, 1); // The queued transfer keeps its CRAM route.
    clock(&mut vdp, &mut trace, 6..38);
    assert_eq!(
        trace.slots,
        [
            (0, 5, 40, None),
            (
                0,
                37,
                56,
                Some(PbcTransfer::Cram {
                    address: 0,
                    value: 3
                })
            )
        ]
    );
    assert_eq!(trace.dots[36], PixelCode(PixelCode::MD_MODE4));
    assert_eq!(trace.dots[37], PixelCode(PixelCode::MD_MODE4 | 6));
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
