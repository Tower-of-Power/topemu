// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::VideoHackDefaults;
use crate::{Config, Level4Ack, PalInterlace, VideoDot};
use alloc::vec::Vec;
use top_bus::av::PixelCode;
use top_state::Stateful;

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
    // d=0. The V counter increments before the final two. Row 191 keeps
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

/// Dots before the first one with internal H at `h`, from d=0 of the row.
const fn dots_to(h: u16) -> u64 {
    mode4::pbc_dot(h) as u64
}

#[test]
fn v_line_event_and_frame_flag_step_together_at_dot_318() {
    // Line event at the end of row 9, frame flag at the end of row 191.
    for (line, counter, pending) in [
        (9, 0, LINE),
        (9, 1, 0),
        (191, 1, FRAME),
        (191, 0, LINE | FRAME),
    ] {
        let mut vdp = ports(line, true);
        vdp.raster.state.reg[10] = 7;
        vdp.raster.state.reload_counter = counter;
        let mut trace = Trace::default();
        clock(&mut vdp, &mut trace, 0..318);
        let s = &vdp.raster.state;
        assert_eq!((s.v, s.pending, s.reload_counter), (line, 0, counter));
        assert_eq!(u16::from(vdp.pbc_v_counter()), line);
        clock(&mut vdp, &mut trace, 318..319);
        let s = &vdp.raster.state;
        assert_eq!((s.h, s.v, s.pending), (V_STEP, line + 1, pending));
        assert_eq!(s.reload_counter, if counter == 0 { 7 } else { 0 });
        assert_eq!(vdp.pbc_peek_status() >> 7, u8::from(line == 191));
    }
    // A blank line only reloads the counter.
    let mut vdp = ports(192, true);
    vdp.raster.state.reg[10] = 7;
    clock(&mut vdp, &mut Trace::default(), 0..319);
    let s = &vdp.raster.state;
    assert_eq!((s.v, s.pending, s.reload_counter), (193, 0, 7));
}

#[test]
fn the_output_line_changes_nine_dots_before_v() {
    for (line, next) in [(9, 10), (191, 192), (0xda, 0x1d5), (511, 0)] {
        let mut vdp = ports(line, true);
        for dot in 0..342 {
            clock(&mut vdp, &mut Trace::default(), dot..dot + 1);
            let row = if dot < dots_to(LINE_ORIGIN) {
                line
            } else {
                next
            };
            let v = if dot < dots_to(V_STEP) { line } else { next };
            assert_eq!((vdp.mode4_output_line(), vdp.raster.state.v), (row, v));
        }
    }
}

/// Sprite 0 starts at slot 0, before V names the line that shows it.
#[test]
fn sprites_fetched_before_the_v_step_belong_to_the_next_line() {
    // Y=255 puts the first sprite row on line 0, Y=190 on line 191.
    for (first, y) in [(510, 255), (189, 190)] {
        let mut vdp = ports(first, true);
        vdp.raster.state.reg[5] = 0xff; // Attributes at 0x3f00.
        for i in 0..32 {
            assert!(vdp.vram.set(i, 0xff));
        }
        vdp.store_byte(0x3f00 ^ 1, y);
        vdp.store_byte(0x3f01 ^ 1, 0xd0);
        vdp.store_byte(0x3f80 ^ 1, 100);
        vdp.palette[31] = 0x222;
        let mut trace = Trace::default();
        clock(&mut vdp, &mut trace, 0..3 * 342);
        let lit =
            |row: usize| trace.dots[row * 342 + 16 + 100] == PixelCode(PixelCode::MD_MODE4 | 0x222);
        assert_eq!(
            (lit(0), lit(1), lit(2)),
            (false, false, true),
            "row {first}"
        );
    }
}

/// An image from the model that stepped V at d=256 and ran the line event at
/// d=313, made from the state of the current model at the same dot.
fn age(vdp: &mut Ports) {
    vdp.pbc_mut().set(0, EARLY_V_VERSION);
    let region = vdp.raster.config.region;
    let s = &mut vdp.raster.state;
    if !(FIELD_CUT..V_STEP).contains(&s.h) {
        return;
    }
    s.v = next_v(region, s.v);
    s.vblank = (HEIGHT..511).contains(&s.v);
    if s.h >= SCROLL_LATCH {
        if s.v > HEIGHT {
            s.reload_counter = s.reg[10];
        } else if s.reload_counter == 0 {
            s.pending |= LINE;
            s.reload_counter = s.reg[10];
        } else {
            s.reload_counter -= 1;
        }
    }
    if s.h >= 0x1ec && s.v == HEIGHT {
        s.pending |= FRAME;
    }
}

#[test]
fn version_3_images_continue_like_a_fresh_run() {
    let boot = |line| {
        let mut vdp = ports(line, true);
        vdp.raster.state.reg[0] |= 0x10;
        vdp.raster.state.reg[1] |= 0x20;
        vdp.raster.state.reg[5] = 0xff;
        vdp.raster.state.reg[10] = 3;
        for i in 0..32 {
            assert!(vdp.vram.set(i, 0x5a));
        }
        vdp.store_byte(0x3f00 ^ 1, 20);
        vdp.palette[31] = 0x222;
        vdp
    };
    // Outside the window, at both of its ends, and after the old line event.
    for line in [9, 191, 192, 0xda, 511] {
        for counter in [0, 2] {
            for cut in [1, 100, 255, 256, 257, 300, 312, 313, 317, 318, 330, 341] {
                let mut fresh = boot(line);
                fresh.raster.state.reload_counter = counter;
                clock(&mut fresh, &mut Trace::default(), 0..cut + 1);
                let mut old = boot(line);
                old.raster.state.reload_counter = counter;
                clock(&mut old, &mut Trace::default(), 0..cut + 1);
                age(&mut old);
                Ports::validate_pbc_block(STATE, old.pbc().0.bytes()).unwrap();
                let wire = old.scalars();
                old.load_scalars(&wire);
                assert_eq!(old.pbc().0.bytes()[0], VERSION);
                assert_eq!(old.raster.state.v, fresh.raster.state.v);
                // Every request that the old event raised early is due by d=318.
                let settled = 342;
                let (mut a, mut b) = (Trace::default(), Trace::default());
                clock(&mut old, &mut a, cut + 1..settled);
                clock(&mut fresh, &mut b, cut + 1..settled);
                // The whole state is compared below, so a few lines are enough
                // except for one cut inside the window and one outside it.
                let whole_fields = line == 191 && counter == 0 && matches!(cut, 100 | 300);
                let lines = if whole_fields { 2 * 262 } else { 3 };
                for start in (settled..settled + lines * 342).step_by(342) {
                    clock(&mut old, &mut a, start..start + 342);
                    clock(&mut fresh, &mut b, start..start + 342);
                    let (x, y) = (&old.raster.state, &fresh.raster.state);
                    assert_eq!(
                        (x.h, x.v, x.vblank, x.pending, x.reload_counter),
                        (y.h, y.v, y.vblank, y.pending, y.reload_counter),
                        "line {line}, counter {counter}, cut {cut}"
                    );
                }
                assert_eq!(a.slots, b.slots);
                assert_eq!(a.dots, b.dots);
                assert_eq!(old.pbc().0.bytes(), fresh.pbc().0.bytes());
                assert_eq!(old.scalars(), fresh.scalars());
            }
        }
    }
}

#[test]
fn unknown_block_versions_are_refused() {
    let vdp = ports(0, true);
    let mut wire = vdp.pbc().0.bytes().to_vec();
    for (version, valid) in [(2, false), (3, true), (4, true), (5, false)] {
        wire[0] = version;
        assert_eq!(Ports::validate_pbc_block(STATE, &wire).is_ok(), valid);
    }
}

#[test]
fn field_cut_stays_at_dot_256_of_row_191() {
    let vdp = ports(191, true); // d=0 is H=10.
    let field = vdp.predict_pbc_field(0, 0).unwrap();
    assert_eq!(field.end, 256 * u64::from(DOT_TICKS));
    let mut vdp = ports(191, true);
    clock(&mut vdp, &mut Trace::default(), 0..256);
    let at = 256 * u64::from(DOT_TICKS);
    let field = vdp.predict_pbc_field(at, at).unwrap();
    assert!(field.starts_at_field_edge());
    assert_eq!(field.end - field.start, 262 * u64::from(LINE_TICKS));
}
