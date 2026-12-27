// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::dma::REPLAY;
use std::vec::Vec;
use top_state::{Pod, Put};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Trace {
    start: SlotStart,
    pm: Option<PmDelivery>,
    playfield: Option<u16>,
    an: [u8; 2],
}

fn chip() -> Antic {
    // Synthetic sync profile for testing the AN encoding independently of
    // the nominal console sync interval.
    Antic::new(Timing::ntsc(250..253))
}

fn at_line(line: u16, control: u8) -> Antic {
    let mut device = chip();
    device.s.line = line;
    device.s.waiting = false;
    device.write(0, control);
    device
}

fn step(device: &mut Antic, bus: u8, read: impl Fn(u16) -> u8, write: Option<(u16, u8)>) -> Trace {
    let start = device.begin_slot(bus.wrapping_sub(1));
    let special = start.special_address.map_or(bus, &read);
    let pre = device.complete_pre_cpu(special);
    if let Some((address, byte)) = write {
        // Tests injecting strobes directly use this even on a HALT slot.
        device.write(address, byte);
    }
    let odd = device.odd_an();
    let playfield = device.playfield_address();
    let resolved = if start.refresh {
        0xa5
    } else {
        write.map_or(bus, |(_, byte)| byte)
    };
    device.finish_slot(playfield.map_or(resolved, read));
    Trace {
        start,
        pm: pre.pm,
        playfield,
        an: [pre.even_an, odd],
    }
}

fn line(device: &mut Antic, read: impl Fn(u16) -> u8) -> Vec<Trace> {
    (0..SLOTS_PER_LINE)
        .map(|c| step(device, c, &read, None))
        .collect()
}

fn claimed(trace: &[Trace]) -> usize {
    trace.iter().filter(|slot| slot.start.halt).count()
}

fn refresh(trace: &[Trace]) -> Vec<usize> {
    trace
        .iter()
        .enumerate()
        .filter_map(|(c, slot)| slot.start.refresh.then_some(c))
        .collect()
}

fn playfield_cycles(trace: &[Trace]) -> Vec<usize> {
    trace
        .iter()
        .enumerate()
        .filter_map(|(c, slot)| slot.playfield.map(|_| c))
        .collect()
}

fn advance(device: &mut Antic, cycle: u8) {
    while device.beam().cycle < cycle {
        step(device, 0, |_| 0, None);
    }
}

// Single-source worked examples from ANTIC §7.
#[test]
fn normal_mode2_lms_wraps_both_counters() {
    let mut d = at_line(20, 0x3a);
    d.write(2, 0xff);
    d.write(3, 0x07);
    d.write(7, 0x34);
    let first = line(&mut d, |address| match address {
        0x07ff => 0x42,
        0x0400 => 0xff,
        0x0401 => 0x2f,
        _ => 0,
    });
    let special: Vec<_> = first[..8]
        .iter()
        .map(|slot| slot.start.special_address)
        .collect();
    assert_eq!(
        special,
        [
            Some(0x3314),
            Some(0x07ff),
            Some(0x3414),
            Some(0x3514),
            Some(0x3614),
            Some(0x3714),
            Some(0x0400),
            Some(0x0401),
        ]
    );
    assert_eq!(first[18].playfield, Some(0x2fff));
    assert_eq!(first[20].playfield, Some(0x2000));
    assert_eq!(d.s.dlist, 0x0402);
    assert_eq!(d.s.scan, 0x2027);
    assert_eq!(refresh(&first), [98]);
    assert_eq!(claimed(&first), 89);
    let second = line(&mut d, |_| 0);
    assert_eq!(
        playfield_cycles(&second),
        (21..=99).step_by(2).collect::<Vec<_>>()
    );
    assert_eq!(refresh(&second), [26, 30, 34, 38, 42, 46, 50, 54, 58]);
    assert_eq!(d.s.scan, 0x2027);
}

#[test]
fn wide_fetch_mode4_virtual_refresh_and_odd_scroll() {
    fn raster(hscroll: u8) -> [u8; 4] {
        let mut d = at_line(8, 0x33);
        d.write(4, hscroll);
        d.s.scan = 0x2000;
        let trace = line(&mut d, |address| match address {
            0 => 0x14,
            8 => 0x1b,
            0x2000..=0x203f => 1,
            _ => 0,
        });
        [
            trace[22].an[0],
            trace[22].an[1],
            trace[23].an[0],
            trace[23].an[1],
        ]
    }
    for hscroll in [2, 3] {
        let mut d = at_line(8, 0x26);
        d.write(4, hscroll);
        d.s.scan = 0x2000;
        let trace = line(&mut d, |address| match address {
            0 => 0x14,
            0x80 => 0x55,
            _ => 0,
        });
        assert_eq!(claimed(&trace), 97);
        assert_eq!(refresh(&trace), [106]);
        assert_eq!(trace[105].playfield, Some(0x202f));
        assert_eq!(trace[106].playfield, None);
        assert_eq!(d.s.glyph_cursor, 48);
        assert_eq!(trace[3].pm.unwrap().target, PmTarget::Player(0));
        assert_eq!(trace[6].pm.unwrap().byte, 5);
    }

    assert_eq!(raster(2), [5, 6, 0, 4]);
    assert_eq!(raster(3), [4, 5, 6, 0]);
}

#[test]
fn wide_hires_c114_samples_next_missile() {
    let mut d = at_line(8, 0x37);
    d.s.dlist = 0x4000;
    d.write(4, 14);
    let first = line(&mut d, |address| if address == 0x4000 { 0x12 } else { 0 });
    assert_eq!(refresh(&first), [106]);
    assert_eq!(d.s.glyph_cursor, 47);
    assert_eq!(d.s.clock.previous_mode, 2);
    let next = step(&mut d, 0, |_| 0xb4, None);
    assert_eq!(next.pm.unwrap().byte, 0xb4);
    assert_eq!(next.playfield, None);
    assert_eq!(d.s.glyph_cursor, 1);
    assert_eq!(d.s.pixels.queued_glyph(3), Some(0xb4));
}

#[test]
fn mode7_doubled_row_and_shifted_phantom() {
    let mut d = at_line(8, 0x21);
    d.s.dlist = 0x4000;
    d.s.scan = 0x5000;
    d.write(4, 8);
    let read = |address| match address {
        0x4000 => 0x17,
        0x5000..=0x50ff => 0x81,
        _ => 0,
    };
    let first = line(&mut d, read);
    assert_eq!(first[1].pm.unwrap().target, PmTarget::Missiles);
    assert_eq!(first[4].pm.unwrap().byte, 3);
    assert_eq!(first[7].pm.unwrap().byte, 6);
    assert_eq!(first[22].playfield, Some(0x5000));
    assert_eq!(first[25].playfield, Some(8));
    assert_eq!(refresh(&first), [27, 31, 35, 39, 43, 47, 51, 55, 59]);
    let second = line(&mut d, read);
    assert_eq!(second[25].playfield, first[25].playfield);
    assert_eq!(second[22].playfield, None);
    assert_eq!(refresh(&second), [26, 30, 34, 38, 42, 46, 50, 54, 58]);
}

#[test]
fn mode9_replays_three_lines_without_stealing_bus() {
    let mut d = at_line(8, 0x23);
    d.s.dlist = 0x4000;
    d.write(4, 15);
    let read = |address| match address {
        0x4000 => 0x59,
        0x4002 => 0x50,
        _ => 0xff,
    };
    let first = line(&mut d, read);
    assert_eq!(
        playfield_cycles(&first),
        [19, 27, 35, 43, 51, 59, 67, 75, 83, 91, 99]
    );
    assert_eq!(d.s.scan, 0x50ff + 12);
    assert_eq!(first[107].playfield, None);
    for _ in 0..3 {
        let continuation = line(&mut d, read);
        assert_eq!(claimed(&continuation), 9);
        assert_eq!(refresh(&continuation), [25, 29, 33, 37, 41, 45, 49, 53, 57]);
        assert_eq!(continuation[24].an, first[24].an);
    }
}

#[test]
fn two_line_missile_on_eight_line_blank() {
    let mut d = at_line(40, 0x24);
    d.s.dlist = 0x4000;
    d.write(7, 0x34);
    let first = line(&mut d, |_| 0x70);
    let second = line(&mut d, |_| 0);
    assert_eq!(first[0].start.special_address, Some(0x3594));
    assert_eq!(second[0].start.special_address, Some(0x3594));
    assert_eq!(second[1].start.special_address, None);
    assert_eq!(refresh(&first), refresh(&second));
    assert_eq!(refresh(&second).len(), 9);
    assert!(playfield_cycles(&first).is_empty());
}

#[test]
fn unaligned_stop_leaves_mode8_clock_running_across_lines() {
    for (scroll, restart) in [(4, 22), (2, 21)] {
        let mut d = at_line(8, 0x21);
        d.s.dlist = 0x4000;
        let read = |address| if address == 0x4000 { 0x18 } else { 0 };
        for c in 0..114 {
            step(&mut d, 0, read, (c == 51).then_some((4, scroll)));
        }
        assert_eq!(d.s.clock.previous_mode, 8);
        advance(&mut d, 3);
        assert!(d.slots[2] & REPLAY != 0);
        assert!(d.slots[restart] & REPLAY != 0);
        for c in 3..114 {
            assert_eq!(d.beam().cycle, c);
            step(&mut d, 0, read, None);
        }
        advance(&mut d, 9);
        assert!(d.slots[8] & REPLAY != 0);
    }
}

#[test]
fn nmi_status_enable_disable_and_reset_ties() {
    for (c, pulse) in [(6, Some(8)), (7, Some(9)), (8, None)] {
        let mut d = at_line(248, 0);
        d.s.nmist = 0x1f;
        let mut seen = None;
        for t in 0..=9 {
            let slot = step(&mut d, 0, |_| 0, (t == c).then_some((14, VBI)));
            if slot.start.nmi {
                assert_eq!(seen.replace(t), None);
            }
        }
        assert_eq!(seen, pulse);
    }
    for (c, pulse) in [(6, false), (7, true), (8, true)] {
        let mut d = at_line(8, 0x20);
        d.write(14, DLI);
        let mut seen = false;
        for t in 0..=9 {
            let slot = step(&mut d, 0, |_| 0x80, (c == t).then_some((14, 0)));
            if t == 8 {
                seen = slot.start.nmi;
            }
        }
        assert_eq!(seen, pulse);
        assert_eq!(d.read(15) & DLI, DLI);
    }
    for c in [6, 7, 8] {
        let mut d = at_line(248, 0);
        for t in 0..=8 {
            step(&mut d, 0, |_| 0, (t == c).then_some((15, 0)));
        }
        assert_eq!(d.read(15) & VBI != 0, c != 8);
    }
}

#[test]
fn wsync_strobe_and_release_at_occupied_c105() {
    for (strobe, releases_now) in [(103_u8, true), (104, false), (105, false)] {
        let mut d = at_line(8, 0);
        let trace: Vec<_> = (0..=107)
            .map(|c| step(&mut d, 0, |_| 0, (c == strobe).then_some((10, 0))))
            .collect();
        assert!(trace[usize::from(strobe) + 1].start.rdy);
        assert_eq!(trace[107].start.rdy, releases_now);
    }
    let mut d = at_line(8, 0x23);
    let read = |_| 0x1e;
    for c in 0..104 {
        step(
            &mut d,
            0,
            read,
            match c {
                0 => Some((4, 6)),
                100 => Some((10, 0)),
                _ => None,
            },
        );
    }
    let before = step(&mut d, 0, read, None);
    let release = step(&mut d, 0, read, None);
    let retry = step(&mut d, 0, read, None);
    assert!(!before.start.rdy);
    assert!(release.start.rdy && release.start.halt);
    assert!(retry.start.rdy && !retry.start.halt);
}

#[test]
fn opcode_pointer_and_enable_sample_before_c0_write() {
    for c in [113, 0, 1] {
        let mut d = at_line(8, 0x20);
        d.s.dlist = 0x4000;
        if c == 113 {
            d.s.line = 7;
            d.s.cycle = 113;
            step(&mut d, 0, |_| 0, Some((2, 0x10)));
        }
        step(&mut d, 0, |_| 0, (c == 0).then_some((2, 0x10)));
        let ir = step(&mut d, 0, |_| 0x4e, (c == 1).then_some((2, 0x10)));
        assert_eq!(
            ir.start.special_address,
            Some(if c == 113 { 0x4010 } else { 0x4000 })
        );
        for _ in 2..6 {
            step(&mut d, 0, |_| 0, None);
        }
        let operand = step(&mut d, 0, |_| 0, None);
        assert_eq!(
            operand.start.special_address,
            Some(if c == 1 { 0x4010 } else { 0x4011 })
        );
    }
    for (c, expected) in [(113, true), (0, false), (1, false)] {
        let mut d = at_line(8, 0);
        if c == 113 {
            d.s.line = 7;
            d.s.cycle = 113;
            step(&mut d, 0, |_| 0, Some((0, 0x20)));
        }
        step(&mut d, 0, |_| 0, (c == 0).then_some((0, 0x20)));
        assert_eq!(
            step(&mut d, 0, |_| 0, (c == 1).then_some((0, 0x20)))
                .start
                .halt,
            expected
        );
    }
}

#[test]
fn operands_independently_sample_dma_enable_and_low_latch() {
    for (strobe, low, high, scan) in [
        (5, false, true, 0x1299),
        (6, true, true, 0x1234),
        (7, true, false, 0),
    ] {
        let mut d = at_line(8, 0x20);
        d.s.operand_low = 0x99;
        let read = |address| match address {
            0 => 0x4e,
            1 if strobe == 5 => 0x12,
            1 => 0x34,
            _ => 0x12,
        };
        let mut seen = [false; 2];
        for c in 0..=7 {
            let write = match c {
                5 if strobe == 5 => Some((0, 0)),
                6 if strobe == 5 => Some((0, 0x20)),
                6 if strobe == 6 => Some((0, 0x20)),
                6 if strobe == 7 => Some((0, 0)),
                7 if strobe == 7 => Some((0, 0x20)),
                _ => None,
            };
            let slot = step(&mut d, 0, read, write);
            if c >= 6 {
                seen[c - 6] = slot.start.special_address.is_some();
            }
        }
        assert_eq!(seen, [low, high]);
        assert_eq!(d.s.scan, scan);
    }
}

#[test]
fn live_player_and_missile_deadlines() {
    for c in [1, 2, 3] {
        let mut d = at_line(8, 0x18);
        d.write(7, 0x10);
        let trace: Vec<_> = (0..=3)
            .map(|t| step(&mut d, 0, |_| 0, (c == t).then_some((7, 0x20))))
            .collect();
        assert_eq!(
            trace[2].start.special_address,
            Some(if c == 1 { 0x2408 } else { 0x1408 })
        );
    }
    for (strobe, reads) in [(112, false), (113, true), (0, true), (1, true)] {
        let mut d = at_line(8, 0x14);
        d.s.cycle = 112;
        d.write(7, 0x10);
        for c in [112, 113, 0, 1] {
            let slot = step(&mut d, 0, |_| 0, (strobe == c).then_some((0, 0)));
            if c == 0 {
                assert_eq!(slot.start.special_address, reads.then_some(0x1309));
            }
        }
    }
}

#[test]
fn vscroll_entry_and_independent_exit_comparators() {
    for c in [0, 1, 2] {
        let mut d = at_line(8, 0x22);
        for t in 0..=2 {
            step(&mut d, 0, |_| 0x22, (t == c).then_some((5, 3)));
        }
        assert_eq!(d.s.row, if c == 0 { 3 } else { 0 });
        assert!(d.s.first);
    }
    for (early, late) in [(5, 108), (6, 109), (7, 110)] {
        let mut d = at_line(8, 0x22);
        d.s.scrolling = true;
        d.s.vscroll = 1;
        for c in 0..114 {
            let write = match c {
                x if x == early => Some((5, 0)),
                8 => Some((5, 1)),
                x if x == late => Some((5, 0)),
                _ => None,
            };
            step(&mut d, 0, |_| 0x82, write);
        }
        assert_eq!(d.read(15) & DLI != 0, early == 5);
        assert_eq!(d.s.late_row_end, late == 108);
    }
}

#[test]
fn start_end_latches_and_suffix_extension() {
    for c in [24, 25, 26] {
        let mut d = at_line(8, 0x21);
        let trace: Vec<_> = (0..114)
            .map(|t| step(&mut d, 0, |_| 0x0e, (c == t).then_some((0, 0x22))))
            .collect();
        assert_eq!(trace[28].playfield.is_some(), c >= 25);
    }
    for c in [96, 97, 98] {
        let mut d = at_line(8, 0x22);
        let trace: Vec<_> = (0..114)
            .map(|t| step(&mut d, 0, |_| 0x0e, (c == t).then_some((0, 0x23))))
            .collect();
        assert_eq!(trace[100].playfield.is_some(), c == 96);
    }
    let mut d = at_line(8, 0x21);
    let trace: Vec<_> = (0..114)
        .map(|t| step(&mut d, 0, |_| 0x0e, (t == 51).then_some((0, 0x22))))
        .collect();
    assert_eq!(
        playfield_cycles(&trace),
        (28..=98).step_by(2).collect::<Vec<_>>()
    );
    assert_eq!(d.s.scan, 36);
}

#[test]
fn chbase_latency_and_reflection() {
    for (strobe, expected) in [(18, 0x2007), (19, 0x2007), (20, 7)] {
        let mut d = at_line(8, 0x22);
        d.write(1, 4);
        d.s.scan = 0x4000;
        for c in 0..=21 {
            let slot = step(
                &mut d,
                0,
                |address| if address == 0 { 2 } else { 0 },
                (strobe == c).then_some((9, 0x21)),
            );
            if c == 21 {
                assert_eq!(slot.playfield, Some(expected));
            }
        }
    }
}

#[test]
fn real_hold_and_virtual_write_sample_at_slot_boundary() {
    for proposal in [104, 105, 106] {
        let mut d = at_line(8, 0x23);
        let read = |_| 0x1e;
        let mut pending = false;
        let mut writes = Vec::new();
        for c in 0..=109 {
            if c == proposal {
                pending = true;
            }
            let start = d.begin_slot(0);
            let pre = d.complete_pre_cpu(start.special_address.map_or(0, read));
            let mut bus = 0x55;
            if c == 0 {
                d.write(4, 6);
            }
            if pending && !start.halt {
                pending = false;
                writes.push(c);
                d.write(1, 0xb6);
                bus = 0xb6;
            }
            let _ = (pre, d.odd_an());
            d.finish_slot(d.playfield_address().map_or(bus, read));
        }
        assert_eq!(writes, [if proposal == 104 { 104 } else { 106 }]);
        assert_eq!(d.s.buffer[45], 0x1e);
        assert_eq!(d.s.buffer[47], 0x55);
    }

    for write in [106, 107, 108] {
        let mut d = at_line(8, 0x23);
        let read = |_| 0x1e;
        for c in 0..=108 {
            step(
                &mut d,
                c,
                read,
                match c {
                    0 => Some((4, 6)),
                    t if t == write => Some((1, 0xbd)),
                    _ => None,
                },
            );
        }
        assert_eq!(d.s.buffer[46], if write == 107 { 0xbd } else { 107 });
    }
}

#[test]
fn vcount_cut_wrap_and_blank_codes() {
    for (timing, old, early) in [
        (Timing::ntsc(250..253), 0x82, 0x83),
        (Timing::pal(275..278), 0x9b, 0x9c),
    ] {
        let last = timing.lines - 1;
        let mut d = Antic::new(timing);
        d.s.line = last;
        d.s.cycle = 110;
        for value in [old, early, 0, 0] {
            assert_eq!(d.read(11), value);
            step(&mut d, 0, |_| 0, None);
        }
        assert_eq!(d.beam(), Beam { line: 0, cycle: 0 });
    }
    let mut d = chip();
    assert_eq!(d.slots_to_frame_cut(), 248 * 114);
    d.s.line = 247;
    d.s.cycle = 110;
    assert_eq!(d.read(11), 0x7b);
    step(&mut d, 0, |_| 0, None);
    assert_eq!(d.read(11), 0x7c);
    assert_eq!(d.slots_to_frame_cut(), 3);
    d.s.ir = 0x0f;
    d.write(0, 3);
    for _ in 0..3 {
        step(&mut d, 0, |_| 0, None);
    }
    assert!(d.beam().frame_cut());
    assert_eq!(d.slots_to_frame_cut(), 262 * 114);
    let blank = line(&mut d, |_| 0);
    assert_eq!(blank[0].an, [3, 3]);
    assert_eq!(blank[22].an, [4, 4]);
    assert!(playfield_cycles(&blank).is_empty());
    assert!(!blank[8].start.nmi);
    assert_eq!(d.read(15) & VBI, VBI);
    d.s.line = 250;
    step(&mut d, 0, |_| 0, Some((0, 0)));
    assert_eq!(step(&mut d, 0, |_| 0, None).an, [1, 1]);
}

#[test]
fn all_modes_first_row_output_and_row_height() {
    // Single-source mode heights and first-clock AN with a synthetic
    // glyph/name or bitmap byte. Start normal and unscrolled.
    for (mode, first_an) in [0, 0, 7, 7, 7, 7, 6, 6, 6, 4, 6, 4, 4, 6, 6, 7]
        .into_iter()
        .enumerate()
    {
        let mode = u8::try_from(mode).unwrap();
        let mut d = at_line(8, 0x22);
        d.s.dlist = 0x4000;
        d.s.scan = 0x5000;
        let trace = line(&mut d, |address| match address {
            0x4000 => mode,
            0x5000..=0x5060 if mode < 8 => 0x81,
            _ => 0xc0,
        });
        assert_eq!(trace[24].an[0], first_an, "mode {mode}");
        let height = HEIGHTS[usize::from(mode)];
        assert_eq!(d.s.late_row_end, height == 1);
        for row in 1..height {
            line(&mut d, |_| 0);
            assert_eq!(d.s.row, row);
            assert_eq!(d.s.late_row_end, row + 1 == height);
        }
    }
}

#[test]
fn jvb_replays_dli_and_restarts_at_live_pointer_next_field() {
    let mut d = at_line(245, 0x20);
    d.s.dlist = 0x4000;
    d.write(14, DLI);
    let read = |address| match address {
        0x4000 => 0xc1,
        0x4002 => 0x50,
        _ => 0,
    };
    let first = line(&mut d, read);
    assert!(first[8].start.nmi);
    assert_eq!(d.s.dlist, 0x5000);
    for _ in 246..248 {
        let replay = line(&mut d, |_| 0);
        assert!(replay[8].start.nmi);
        assert_eq!(claimed(&replay), 9);
    }
    while d.beam().line != 8 {
        line(&mut d, |_| 0);
    }
    let restart = line(&mut d, |_| 0);
    assert_eq!(restart[1].start.special_address, Some(0x5000));
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn restore(d: &Antic) -> Antic {
    let mut saved = AnticState::cold();
    d.save_scalars(&mut saved);
    let mut file = Bytes(Vec::new());
    saved.put_file(&mut file);
    let mut read = file.0.as_slice();
    let mut decoded = AnticState::cold();
    decoded.get_file(&mut read).unwrap();
    assert!(read.is_empty());
    Antic::validate(&decoded, d.config()).unwrap();
    let mut restored = Antic::new(d.config().clone());
    restored.load_scalars(&decoded);
    restored
}

#[test]
fn save_resume_before_and_after_each_slot_phase() {
    let mut d = at_line(8, 0x33);
    d.s.dlist = 0x4000;
    d.write(4, 15);
    let read = |address| match address {
        0x4000 => 0x5f,
        0x4002 => 0x50,
        _ => 0xc6,
    };
    for _ in 0..114 * 3 {
        let mut closed = restore(&d);
        let start = d.begin_slot(0x58);
        assert_eq!(start, closed.begin_slot(0x58));
        let byte = start.special_address.map_or(0, read);
        let mut opened = restore(&d);
        let pre = d.complete_pre_cpu(byte);
        assert_eq!(pre, opened.complete_pre_cpu(byte));
        let mut half = restore(&d);
        let odd = d.odd_an();
        assert_eq!(odd, half.odd_an());
        let mut post = restore(&d);
        let address = d.playfield_address();
        assert_eq!(address, post.playfield_address());
        let bus = address.map_or(0xfb, read);
        d.finish_slot(bus);
        post.finish_slot(bus);
        assert_eq!(d.s, post.s);
    }
}

#[test]
fn standalone_state_layout_is_registered() {
    let lock = include_str!("../../../schemas/shared.lock");
    let digest = top_state::file::layout::<AnticState>();
    let row = std::format!("414e5443 1 {digest:016x}");
    assert!(lock.lines().any(|entry| entry == row));
}

#[test]
fn fine_vertical_scroll_can_wrap_the_four_bit_row_counter() {
    for (mode, scroll, expected) in [
        (
            2,
            3,
            &[3, 4, 5, 6, 7, 0, 1, 2, 3, 4, 5, 6, 7, 0, 1, 2, 3][..],
        ),
        (15, 13, &[13, 14, 15, 0, 0, 0, 1, 2, 3][..]),
    ] {
        let mut d = at_line(8, 0x22);
        d.s.dlist = 0x4000;
        d.s.scan = 0x5000;
        d.write(5, scroll);
        let read = |address| match address {
            0x4000 | 0x4001 => mode | 0x20,
            _ => mode,
        };
        for (i, &row) in expected.iter().enumerate() {
            if mode == 15 && i == 5 {
                // In the VSCROL-off instruction, stop on row 3.
                d.write(5, 3);
            }
            let trace = line(&mut d, read);
            assert_eq!(d.s.row, row);
            let first = if mode == 15 {
                matches!(i, 0 | 4 | 5)
            } else {
                matches!(i, 0 | 5 | 13)
            };
            assert_eq!(trace[20].playfield.is_some(), first);
        }
    }
}

#[test]
fn residual_phase_masks_high_operand_and_reloads_scan_before_post_fetch() {
    let mut d = at_line(8, 0x21);
    d.s.dlist = 0x4000;
    let read = |address| if address == 0x4000 { 0x1e } else { 0 };
    for c in 0..114 {
        // Narrow with scroll fetches normal. Move the end one phase later
        // and leave a running phase when the width is disabled.
        step(
            &mut d,
            0,
            read,
            match c {
                0 => Some((4, 2)),
                52 => Some((0, 0x20)),
                _ => None,
            },
        );
    }
    assert!(d.s.late_row_end);
    d.write(0, 0x21);
    d.s.scan = 0xff70;
    let read = |address| match address {
        0x4000 => 0x5e,
        0x4002 => 0x40,
        0x4003 => 0x50,
        _ => 0,
    };
    let second = line(&mut d, read);
    // The carried odd bitmap phase masks the opcode address at c1 and
    // takes c3 and c5. At c7 the low two scan bits pass the operand address,
    // then the playfield callback reads from the newly installed LMS base.
    assert_eq!(second[1].start.special_address, Some(0x4000));
    assert_eq!(second[7].start.special_address, Some(0x4003));
    assert_eq!(second[7].playfield, Some(0x5040));
}

#[test]
fn rmw_wsync_rearms_grace_only_when_the_release_line_changes() {
    for (first, expected) in [(102, [false, true, true]), (103, [true, false, false])] {
        let mut d = at_line(8, 0);
        advance(&mut d, first);
        for c in first..=first + 1 {
            let slot = step(&mut d, 0, |_| 0, Some((10, c)));
            assert!(slot.start.rdy);
        }
        let actual: [bool; 3] = core::array::from_fn(|_| step(&mut d, 0, |_| 0, None).start.rdy);
        assert_eq!(actual, expected);
    }
}

#[test]
fn refresh_holds_cpu_writes_through_the_whole_slot() {
    for (proposed, expected) in [(24, 24), (25, 26), (26, 26)] {
        let mut d = at_line(8, 0);
        advance(&mut d, 24);
        let mut pending = false;
        let mut committed = None;
        for c in 24..=26 {
            pending |= c == proposed;
            let start = d.begin_slot(0);
            let _ = d.complete_pre_cpu(0);
            assert_eq!(start.refresh, c == 25);
            if pending && !start.halt {
                pending = false;
                assert_eq!(committed.replace(c), None);
                d.write(9, 0x20);
            }
            let _ = d.odd_an();
            d.finish_slot(0);
        }
        assert_eq!(committed, Some(expected));
        assert_eq!(d.s.refresh_row, 1);
    }
}

#[test]
fn memory_run_includes_late_strobes_but_stops_before_wrap() {
    // At C105 a write on C103 releases RDY, while one on C104 leaves
    // the following line selected and only the single grace slot free.
    for strobe in [103, 104] {
        let mut split = at_line(8, 0x23);
        split.write(4, 2);
        split.s.scan = 0x2000;
        let read = |address| if address == 0 { 0x12 } else { 0x55 };
        for cycle in 0..105 {
            step(
                &mut split,
                cycle,
                read,
                (cycle == strobe).then_some((10, 0)),
            );
        }
        let mut fast = restore(&split);
        assert_eq!(fast.memory_run_len(), 8);
        for cycle in 105..113 {
            let before = fast.s;
            let (start, address) = fast.memory_pins();
            assert_eq!(fast.s, before);
            let expected = step(&mut split, cycle, read, None);
            assert_eq!(start, expected.start);
            assert_eq!(address, expected.playfield);
            assert_eq!(start.rdy, strobe == 103 || cycle == 105);
            if cycle == 105 {
                assert!(address.is_some());
            } else if cycle == 106 {
                assert!(start.refresh);
            }
            let sample = if start.refresh {
                0xa5
            } else {
                address.map_or(cycle, read)
            };
            assert_eq!(fast.advance_memory_slot(sample), expected.an);
            assert_eq!(fast.s, split.s, "strobe {strobe}, cycle {cycle}");
        }
        assert_eq!(fast.memory_slot(), None);
        assert_eq!(
            step(&mut fast, 0, read, None),
            step(&mut split, 0, read, None)
        );
        assert_eq!(fast.s, split.s);
    }
}

#[test]
fn memory_slots_match_split_dma_in_every_mode() {
    let mut real_fetches = 0;
    let mut virtual_fetches = 0;
    let mut refreshes = 0;
    for mode in 0..16 {
        let read = |address: u16| {
            if (0x4000..=0x43ff).contains(&address) {
                mode | 0xd0
            } else {
                let [lo, hi] = address.to_le_bytes();
                lo.wrapping_mul(37) ^ hi
            }
        };
        let mut split = at_line(8, 0x3f);
        split.s.dlist = 0x4000;
        split.s.scan = 0x5ff0;
        let mut fast = chip();
        fast.load_scalars(&split.s);
        for line in 0..19 {
            for cycle in 0..SLOTS_PER_LINE {
                let bus = cycle.wrapping_mul(71) ^ line;
                let write = match (line, cycle) {
                    (1, 23) => Some((4, 7)),    // move the stop comparator
                    (2, 41) => Some((0, 0x3c)), // virtual fetches
                    (3, 60) => Some((0, 0x3e)),
                    (4, 20) => Some((9, 0x84)), // delayed CHBASE
                    (5, 37) => Some((10, 0)),   // grace, hold, release
                    (6, 90) => Some((4, 2)),
                    _ => None,
                };
                let expected = step(&mut split, bus, read, write);
                let before = fast.s;
                let preview = fast.memory_slot();
                assert_eq!(fast.s, before);
                if let Some((start, address)) = preview
                    && write.is_none()
                {
                    assert_eq!(start, expected.start);
                    assert_eq!(address, expected.playfield);
                    assert_eq!(expected.pm, None);
                    let plan = fast.slots[usize::from(cycle)];
                    real_fetches += usize::from(address.is_some());
                    virtual_fetches += usize::from(
                        address.is_none() && plan & (NAME | GLYPH | dma::BITMAP | REPLAY) != 0,
                    );
                    refreshes += usize::from(start.refresh);
                    let sample = if start.refresh {
                        0xa5
                    } else {
                        address.map_or(bus, read)
                    };
                    assert_eq!(fast.advance_memory_slot(sample), expected.an);
                } else {
                    assert_eq!(step(&mut fast, bus, read, write), expected);
                }
                assert_eq!(fast.s, split.s, "mode {mode}, line {line}, cycle {cycle}");
                assert_eq!(fast.slots, split.slots);
            }
        }
    }
    assert!(real_fetches > 0 && virtual_fetches > 0 && refreshes > 0);
}

#[test]
fn plain_slot_matches_split_phases_under_register_traffic_in_all_modes() {
    let mut random = 0x59e2_4d75_u32;
    let mut byte = || {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        random.to_be_bytes()[0]
    };
    for mode in 0..16_u8 {
        let read = |address: u16| {
            if address >> 12 == 4 {
                mode
            } else {
                let [lo, hi] = address.to_le_bytes();
                lo.wrapping_mul(45) ^ hi
            }
        };
        let mut split = at_line(8, 0x3e);
        split.s.dlist = 0x4000;
        split.s.scan = 0x5000;
        let mut fast = at_line(8, 0x3e);
        fast.s = split.s;
        let mut opened_plain = 0;
        for slot in 0..usize::from(SLOTS_PER_LINE) * 96 {
            let bus = byte();
            let start = split.begin_slot(bus);
            let pre = split.complete_pre_cpu(start.special_address.map_or(bus, read));
            let (fast_start, fast_pre) = if let Some(opened) = fast.open_plain_slot(bus) {
                opened_plain += 1;
                opened
            } else {
                let start = fast.begin_slot(bus);
                let pre = fast.complete_pre_cpu(start.special_address.map_or(bus, read));
                (start, pre)
            };
            assert_eq!(fast_start, start);
            assert_eq!(fast_pre.even_an, pre.even_an);
            assert_eq!(fast_pre.pm, pre.pm);
            assert_eq!(fast.s, split.s);

            if slot >= usize::from(SLOTS_PER_LINE) && byte() < 36 {
                let address = u16::from(byte() & 15);
                let value = byte();
                split.write(address, value);
                fast.write(address, value);
            }
            assert_eq!(fast.odd_an(), split.odd_an());
            let address = split.playfield_address();
            assert_eq!(fast.playfield_address(), address);
            let sample = address.map_or(bus, read);
            split.finish_slot(sample);
            if !fast.finish_plain_slot() {
                fast.finish_slot(sample);
            }
            assert_eq!(fast.s, split.s);
        }
        assert!(opened_plain > 0, "mode {mode}");
    }
}
