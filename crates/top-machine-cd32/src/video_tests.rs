// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_aga::beam::{VARBEAMEN, VARVBEN};
use top_aga::counter::PAL;
use top_aga::lisa::{BRDRBLNK, BRDSPRT, ECSENA, EXTBLKEN, HIRES, SHRES};
use top_aga::regs::Reg;
use top_bus::av::{SourceLine, SourceSpan};
use top_core::{Play, RunOutcome, System};
use top_state::{StateError, StateHash};
use top_time::Cd32Timebase;

use super::*;
use crate::run::owner;
use crate::testing::{launch, program};
use crate::{Cd32, Cd32Ext};

fn system(standard: Standard) -> System<Cd32> {
    let mut image = launch(standard);
    program(
        &mut image,
        0x100,
        &[
            0x50F9, 0x00DF, 0xF180, // ST COLOR00
            0x4E72, 0x2700, // STOP #$2700
        ],
    );
    Cd32::power_on(image, NonZeroU64::MIN).unwrap()
}

fn hash(system: &mut System<Cd32>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

struct Storage {
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
}

impl Storage {
    fn new(rows: usize) -> Self {
        Self {
            lines: vec![SourceLine::default(); rows],
            spans: vec![SourceSpan::default(); rows * 8],
            codes: vec![BLANK; rows * 228 * 8],
        }
    }

    fn writer(&mut self) -> FieldWriter<'_> {
        FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes)
    }
}

#[test]
fn full_rasters_follow_the_crystal_and_replay_without_changing_machine_state() {
    for (standard, video, rows, first, pair) in [
        (
            Standard::Pal,
            VideoStandard::Pal,
            312,
            311 * 227 + 1,
            [227, 227],
        ),
        (
            Standard::Ntsc,
            VideoStandard::Ntsc,
            262,
            130 * 455 + 228,
            [228, 227],
        ),
    ] {
        let mut captured = system(standard);
        let mut plain = system(standard);
        let mut recovery = captured.slot();
        let mut storage = Storage::new(rows);
        let clock = captured.machine().time().colour_clock();
        let opening = Time::cd32(first * clock);
        assert_eq!(captured.cd32_next_field_cut(), Some(opening));
        let boot = captured
            .run_cd32_field(0, storage.writer(), &mut recovery)
            .unwrap();
        assert_eq!(boot.info.end, opening.edge);
        assert!(!boot.info.aligned);
        assert_eq!(boot.spans[0].count, 2);
        assert_eq!(captured.machine().alice().counter.clock, 1);
        assert!(!captured.machine().alice().interrupts.in_blank);

        let mut saved = captured.slot();
        captured.save(&mut saved).unwrap();
        let field = captured
            .run_cd32_field(1, storage.writer(), &mut recovery)
            .unwrap();
        assert_eq!(field.source, SourceId::AgaLisa);
        assert_eq!(field.info.index, 1);
        assert_eq!(field.info.standard, video);
        assert_eq!(field.info.parity, Parity::Progressive);
        assert_eq!(field.info.start_cut, None);
        assert!(field.info.complete && field.info.aligned);
        assert!(field.select.is_empty());
        assert_eq!(field.lines.len(), rows);
        assert_eq!(field.spans.len(), rows);
        let mut origin = opening.edge;
        for (i, line) in field.lines.iter().enumerate() {
            assert_eq!(usize::from(line.raster), i);
            assert_eq!((line.origin, line.span_count), (origin, 1));
            let span = field.spans[line.first_span as usize];
            let length = pair[i % 2];
            assert_eq!((span.start, span.period), (0, clock / 2));
            assert_eq!(u64::from(span.count), 2 * length);
            origin += length * clock;
        }
        assert_eq!(field.info.end, origin);
        assert_eq!(captured.cut(), Time::cd32(origin));
        assert_eq!(field.codes[0], PixelCode(0xA500_0000));
        let visible = field.spans[32].first as usize;
        assert_eq!(field.codes[visible + 40], BLANK);
        assert_eq!(field.codes[visible + 128], PixelCode(0x25FF_FFFF));
        let digest = field.digest().unwrap();
        captured.load(&mut saved).unwrap();
        let again = captured
            .run_cd32_field(1, storage.writer(), &mut recovery)
            .unwrap();
        assert_eq!(again.digest(), Some(digest));
        let mut other = plain.slot();
        for cut in [opening, Time::cd32(opening.edge + 7), captured.cut()] {
            assert_eq!(
                plain.run_until(&mut Play, cut, &mut other),
                RunOutcome::Reached(cut)
            );
        }
        assert_eq!(hash(&mut captured), hash(&mut plain));
    }
}

#[test]
fn programmed_totals_and_lace_select_the_incoming_field() {
    let mut console = system(Standard::Ntsc);
    let mut recovery = console.slot();
    let mut storage = Storage::new(4);
    let clock = console.machine().time().colour_clock();
    console
        .access(&owner::KEY)
        .admit(|machine| {
            machine.write_register(Reg::HTOTAL, 7);
            machine.write_register(Reg::VTOTAL, 2);
            machine.write_register(Reg::BEAMCON0, PAL | VARBEAMEN);
            machine.write_register(Reg::BPLCON0, LACE);
            machine.alice.counter.clock = 1;
            machine.alice.counter.line = 2;
            Ok::<_, StateError>(())
        })
        .unwrap();
    for (index, parity, rows) in [(0, Parity::Even, 4), (1, Parity::Odd, 3)] {
        let field = console
            .run_cd32_field(index, storage.writer(), &mut recovery)
            .unwrap();
        assert_eq!(field.info.standard, VideoStandard::Ntsc);
        assert_eq!(field.info.parity, parity);
        assert_eq!(field.lines.len(), rows);
        assert_eq!(field.info.end - field.info.start, rows as u64 * 8 * clock);
        assert!(field.info.aligned && field.info.complete);
    }
    console
        .access(&owner::KEY)
        .admit(|machine| {
            machine.write_register(Reg::BPLCON0, 0);
            machine.alice.counter.long_field = true;
            machine.alice.counter.line = 3;
            Ok::<_, StateError>(())
        })
        .unwrap();
    let field = console
        .run_cd32_field(2, storage.writer(), &mut recovery)
        .unwrap();
    assert_eq!(field.lines.len(), 4);
    assert_eq!(field.info.parity, Parity::Progressive);
}

#[test]
fn mixed_periods_preserve_a_palette_edge_inside_a_low_resolution_dot() {
    let mut machine = Machine::new(launch(Standard::Pal)).unwrap();
    let crystal = machine.time().crystal();
    machine.alice.counter.line = 34;
    machine.alice.counter.clock = 1;
    machine.lisa.counter = 512;
    let mut storage = Storage::new(1);
    let end = Time::cd32(32 * crystal);
    let mut capture = Capture::new(&machine, Time::cd32(0), end, 0, storage.writer());
    machine.write_register(Reg::color(0), 0x0123);
    machine.write_register(Reg::BPLCON0, HIRES);
    machine.run(8 * crystal, Some(&mut capture), |_| {});
    machine.write_register(Reg::BPLCON0, SHRES);
    machine.run(end.edge, Some(&mut capture), |_| {});
    let field = capture.finish(&machine);
    assert_eq!(field.lines.len(), 1);
    assert_eq!(field.lines[0].raster, 35);
    let spans: Vec<_> = field
        .spans
        .iter()
        .map(|s| (s.start / crystal, s.period / crystal, s.count))
        .collect();
    assert_eq!(
        spans,
        [(0, 4, 2), (8, 2, 2), (12, 4, 1), (16, 2, 4), (24, 1, 8)]
    );
    assert_eq!(&field.codes[..3], &[PixelCode(0x2500_0000); 3]);
    assert!(
        field.codes[3..]
            .iter()
            .all(|&code| code == PixelCode(0x2511_2233))
    );
}

#[test]
fn programmed_horizontal_blank_wraps_and_keeps_fractional_edges() {
    let mut machine = Machine::new(launch(Standard::Pal)).unwrap();
    machine.alice.counter.clock = 1;
    machine.write_register(Reg::BEAMCON0, PAL | VARVBEN);
    machine.write_register(Reg::VBSTRT, 5);
    machine.write_register(Reg::VBSTOP, 7);
    machine.write_register(Reg::HBSTRT, 0x0301);
    machine.write_register(Reg::HBSTOP, 0x0500);
    machine.lisa.control[0] = ECSENA | SHRES;
    machine.lisa.control[3] |= EXTBLKEN;
    let mut storage = Storage::new(1);
    let end = Time::cd32(machine.time().colour_clock());
    let mut capture = Capture::new(&machine, Time::cd32(0), end, 0, storage.writer());
    machine.run(end.edge, Some(&mut capture), |_| {});
    let field = capture.finish(&machine);
    let black = PixelCode(0x2500_0000);
    assert_eq!(
        field.codes,
        &[BLANK, black, black, black, black, black, black, BLANK]
    );
}

#[test]
fn only_a_visible_sprite_refines_the_border_clock() {
    let sprite = PixelCode(0x2512_3456);
    let black = PixelCode(0x2500_0000);
    let mut storage = Storage::new(1);
    for (line, position, border, code, period) in [
        (35, 512, BRDSPRT, sprite, 1),
        (35, 512, BRDRBLNK, black, 4),
        (35, 128, BRDSPRT, BLANK, 4),
        (35, 128, BRDRBLNK, BLANK, 4),
        (5, 512, BRDSPRT, BLANK, 4),
    ] {
        let mut machine = Machine::new(launch(Standard::Pal)).unwrap();
        machine.alice.counter.line = line - 1;
        machine.alice.counter.clock = 1;
        machine.lisa.counter = position;
        machine.lisa.control[0] = ECSENA;
        machine.lisa.control[3] |= border | (3 << 6); // SPRES = super-high
        machine.lisa.palette.entry[0] = 0x00FF_FFFF;
        machine.lisa.palette.entry[0x11] = 0x0012_3456;
        machine.lisa.sprites.shifter_a[0] = u64::MAX;
        machine.lisa.sprites.delay = 0x0001_0001_0001_0001;
        let end = Time::cd32(machine.time().colour_clock());
        let mut capture = Capture::new(&machine, Time::cd32(0), end, 0, storage.writer());
        machine.run(end.edge, Some(&mut capture), |_| {});
        let field = capture.finish(&machine);
        assert_eq!(field.spans.len(), 1);
        assert_eq!(field.spans[0].period, period * machine.time().crystal());
        assert_eq!(field.codes.len() as u64, 8 / period);
        assert!(field.codes.iter().all(|&sample| sample == code));
    }
}

#[test]
fn reset_starts_a_fresh_partial_raster_at_the_current_tick() {
    let mut console = system(Standard::Pal);
    let mut recovery = console.slot();
    let mut storage = Storage::new(312);
    let clock = console.machine().time().colour_clock();
    let cut = Time::cd32(90 * clock);
    assert_eq!(
        console.run_until(&mut Play, cut, &mut recovery),
        RunOutcome::Reached(cut)
    );
    console.cd32_reset().unwrap();
    let field = console
        .run_cd32_field(1, storage.writer(), &mut recovery)
        .unwrap();
    assert_eq!(field.info.start, cut.edge);
    assert_eq!(field.info.start_cut, None);
    assert!(!field.info.aligned);
    assert!(field.info.complete);
    assert_eq!(field.lines[0].origin, cut.edge);
    assert_eq!(field.lines[1].origin, cut.edge + clock);
}

#[test]
fn a_midline_cut_keeps_the_physical_origin_and_reports_a_missing_subslot() {
    let mut console = system(Standard::Pal);
    let clock = console.machine().time().colour_clock();
    let mut recovery = console.slot();
    let mut storage = Storage::new(312);
    for extra in [0, 7] {
        let opening = console.cd32_next_field_cut().unwrap();
        let start = Time::cd32(opening.edge + 10 * clock + extra);
        assert_eq!(
            console.run_until(&mut Play, start, &mut recovery),
            RunOutcome::Reached(start)
        );
        let field = console
            .run_cd32_field(3, storage.writer(), &mut recovery)
            .unwrap();
        assert!(!field.info.aligned);
        assert_eq!(field.info.complete, extra == 0);
        assert_eq!(
            field.info.start_cut,
            Some(FieldCut {
                raster: 0,
                offset: 10 * clock + extra,
                line_ticks: 227 * clock,
            })
        );
        assert_eq!(field.lines[0].origin, opening.edge);
        assert_eq!(field.spans[0].start, (10 + u64::from(extra != 0)) * clock);
        assert_eq!(field.digest().is_some(), extra == 0);
    }
}

#[test]
fn prediction_includes_pending_beam_writes_and_respects_the_horizon() {
    let mut machine = Machine::new(launch(Standard::Pal)).unwrap();
    let clock = machine.time().colour_clock();
    machine.alice.counter.line = 311;
    machine.alice.counter.clock = 95;
    machine.write_register(Reg::VHPOSW, 0x3701);
    assert_eq!(
        next_cut(&machine, Time::cd32(0)),
        Some(Time::cd32(2 * clock))
    );
    assert_eq!(machine.alice.beam_write.left, 2);
    machine.board.next = (Cd32Timebase::HORIZON - 1) / clock * clock;
    assert_eq!(next_cut(&machine, Time::cd32(machine.board.next)), None);
}

#[test]
fn exhausted_storage_only_invalidates_the_picture() {
    let mut console = system(Standard::Ntsc);
    let mut recovery = console.slot();
    let mut storage = Storage::new(1);
    let end = console.cd32_next_field_cut().unwrap();
    let field = console
        .run_cd32_field(0, storage.writer(), &mut recovery)
        .unwrap();
    assert_eq!(console.cut(), end);
    assert!(!field.info.complete);
    assert_eq!(field.digest(), None);
}

#[test]
fn a_changed_total_keeps_the_predicted_cut_and_marks_the_interval_unaligned() {
    changed_total(1, [0, 1, 0, 1]);
    changed_total(0, [0, 0, 0, 0]);
}

fn changed_total(total: u16, expected: [u16; 4]) {
    let mut machine = Machine::new(launch(Standard::Pal)).unwrap();
    machine.write_register(Reg::BEAMCON0, PAL | VARBEAMEN);
    machine.write_register(Reg::HTOTAL, 7);
    machine.write_register(Reg::VTOTAL, 3);
    machine.alice.counter.clock = 1;
    machine.alice.counter.line = 3;
    let clock = machine.time().colour_clock();
    let start = Time::cd32(0);
    let target = next_cut(&machine, start).unwrap();
    assert_eq!(target.edge, 32 * clock);
    let mut storage = Storage::new(4);
    let mut capture = Capture::new(&machine, start, target, 0, storage.writer());
    machine.run(8 * clock, Some(&mut capture), |_| {});
    machine.write_register(Reg::VTOTAL, total);
    machine.run(target.edge, Some(&mut capture), |_| {});
    let field = capture.finish(&machine);
    assert!(field.info.complete);
    assert!(!field.info.aligned);
    assert_eq!(field.info.end, target.edge);
    assert!(field.digest().is_some());
    assert_eq!(field.lines.len(), expected.len());
    for (i, (line, raster)) in field.lines.iter().zip(expected).enumerate() {
        assert_eq!(line.raster, raster);
        assert_eq!(line.origin, i as u64 * 8 * clock);
        let span = field.spans[line.first_span as usize];
        assert_eq!((span.start, span.count), (0, 16));
    }
}

#[test]
fn shortest_and_longest_programmed_fields_have_strictly_future_cuts() {
    let mut machine = Machine::new(launch(Standard::Pal)).unwrap();
    let clock = machine.time().colour_clock();
    machine.write_register(Reg::BEAMCON0, PAL | VARBEAMEN);
    for (h, v, slots) in [(0, 0, 1), (255, 2047, 256 * 2048)] {
        machine.write_register(Reg::HTOTAL, h);
        machine.write_register(Reg::VTOTAL, v);
        machine.alice.counter.clock = u8::from(h != 0);
        machine.alice.counter.line = v;
        assert_eq!(
            next_cut(&machine, Time::cd32(0)),
            Some(Time::cd32(slots * clock))
        );
    }
}
