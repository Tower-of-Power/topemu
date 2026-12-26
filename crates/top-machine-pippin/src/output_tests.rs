// SPDX-License-Identifier: MPL-2.0
//! Frames as a session captures them.

use alloc::vec;
use core::num::NonZeroU64;

use top_bus::av::{SourceLine, SourceSpan};
use top_core::{Play, RunOutcome};
use top_pippin::{map::IO_BASE, video::Unmodelled};
use top_ppc::{Bus, Size};

use super::*;
use crate::{
    PippinExt, Refusal, Stop,
    desktop::program_clock,
    tests::{LOOP, Program, hash, run_to},
};

const VIDEO: u32 = 0xF080_0000;
const COLOURS: u32 = 0xF100_0000;
const FRAME_BUFFER: u32 = 0xF000_0000;
const OUTPUT_ON: u32 = 1 << 24;

/// A small frame, so that a test is short: 40 pixels by 6 lines, of which 8
/// by 3 are shown from pixel 10 and line 2.
const FRAME: [(u32, u32); 6] = [
    (0x34, 10),
    (0x3C, 18),
    (0x40, 40),
    (0x54, 2),
    (0x58, 5),
    (0x64, 6),
];

/// Shows three rows of 8 pixels: colour 1 with one pixel of colour 2, then
/// colour 2, then colour 0.
fn picture() -> Program {
    let mut program = Program::new();
    for (offset, value) in FRAME {
        program.store(VIDEO + offset, value << 20);
    }
    program
        .store(VIDEO + 4, 16 << 20)
        .store(COLOURS + 4, 0xFF00_0000)
        .store(COLOURS + 8, 0x0080_4000)
        .store(FRAME_BUFFER, 0x0101_0101)
        .store(FRAME_BUFFER + 4, 0x0101_0102)
        .store(FRAME_BUFFER + 16, 0x0202_0202)
        .store(FRAME_BUFFER + 20, 0x0202_0202)
        .store(FRAME_BUFFER + 32, 0)
        .store(FRAME_BUFFER + 36, 0)
        .store(VIDEO + 0x20, OUTPUT_ON);
    program
}

fn power_on(program: &Program) -> System<Pippin> {
    Pippin::power_on(program.launch(), NonZeroU64::MIN).unwrap()
}

/// Runs until the program turns the output on.
fn start(system: &mut System<Pippin>) {
    let mut recovery = system.slot();
    let mut edge = 0;
    while !system.machine().board().beam().is_running() {
        edge += PippinTimebase::CORE_CLOCK;
        let target = Time::pippin(edge);
        let outcome = system.run_until(&mut Play, target, &mut recovery);
        assert_eq!(outcome, RunOutcome::Reached(target));
    }
}

/// Runs to the next end of a frame and shows the frame to `check`.
fn next_frame(system: &mut System<Pippin>, check: impl FnOnce(&Field<'_>)) {
    let line = SourceLine {
        raster: 0,
        origin: 0,
        first_span: 0,
        span_count: 0,
    };
    let span = SourceSpan {
        start: 0,
        period: 0,
        count: 0,
        first: 0,
    };
    let (mut lines, mut spans) = (vec![line; 16], vec![span; 64]);
    let mut codes = vec![PixelCode(0); 256];
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    let mut recovery = system.slot();
    let before = system.pippin_fields_completed();
    let target = system.pippin_field_candidate().unwrap();
    assert_eq!(
        system.run_pippin_with_output(&mut Play, target, &mut recovery, &mut writer),
        RunOutcome::Reached(target)
    );
    assert_eq!(system.pippin_fields_completed(), before + 1);
    check(&system.pippin_finish_field(writer).unwrap());
}

/// The spans of a line: start, period and codes.
fn spans<'a>(field: &'a Field<'_>, line: u16) -> Vec<(u64, u64, &'a [PixelCode])> {
    let line = &field.lines[usize::from(line)];
    let first = line.first_span as usize;
    field.spans[first..first + line.span_count as usize]
        .iter()
        .map(|span| {
            let from = span.first as usize;
            let codes = &field.codes[from..from + usize::from(span.count)];
            (span.start, span.period, codes)
        })
        .collect()
}

const fn colour(rgb: [u8; 3]) -> PixelCode {
    PixelCode::rgb888(SOURCE, Some(rgb))
}

const RED: PixelCode = colour([0xFF, 0, 0]);
const GREEN: PixelCode = colour([0, 0x80, 0x40]);
const BLACK: PixelCode = colour([0; 3]);

#[test]
fn a_frame_has_every_line_with_its_borders() {
    let mut system = power_on(picture().word(LOOP));
    assert_eq!(system.pippin_field_candidate(), None);
    start(&mut system);
    // 309.6 ticks for a pixel.
    let line = |n: u64| n * 40 * PippinTimebase::TICKS_PER_SECOND / 31_334_400;
    let mut end = 0;
    next_frame(&mut system, |field| {
        let info = field.info;
        assert!(info.complete && info.aligned && info.start_cut.is_none());
        assert_eq!((field.source, info.index), (SOURCE, 0));
        assert_eq!(info.parity, Parity::Progressive);
        assert_eq!(info.end - info.start, line(6));
        assert_eq!(field.lines.len(), 6);
        for (n, entry) in (0..).zip(field.lines) {
            assert_eq!(entry.origin, info.start + line(n));
        }
        assert!(field.digest().is_some());

        assert_eq!(spans(field, 0), [(0, line(1), &[BLANK][..])]);
        assert_eq!(spans(field, 5).len(), 1);
        let mut first = [RED; 8];
        first[7] = GREEN;
        for (row, shown) in [(2, first), (3, [GREEN; 8]), (4, [BLACK; 8])] {
            let ticks = line(u64::from(row) + 1) - line(u64::from(row));
            let left = ticks / 4;
            assert_eq!(
                spans(field, row),
                [
                    (0, left, &[BLANK][..]),
                    (left, 309, &shown[..]),
                    (left + 8 * 309, ticks - left - 8 * 309, &[BLANK][..]),
                ]
            );
        }
        end = info.end;
    });
    next_frame(&mut system, |field| {
        assert!(field.info.complete);
        assert_eq!((field.info.index, field.info.start), (1, end));
    });
}

/// Lines given to a sink, and where the picture started again.
#[derive(Default, PartialEq, Debug)]
struct Log {
    spans: Vec<(u16, u64, usize)>,
    restarts: Vec<u64>,
}

impl FrameSink for Log {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.spans.push((span.raster, span.start, codes.len()));
    }

    fn field_restart(&mut self, origin: u64) {
        self.restarts.push(origin);
    }
}

#[test]
fn pippin_field_resumes_inside_a_divide_that_crosses_the_last_line() {
    let mut program = picture();
    // divwu r3, r30, r31. At 37 clocks each the fourteenth divide
    // spans the last line end, about 506 clocks after enabling video.
    program.words(&[0x7c7e_fb96; 32]).word(LOOP);
    let mut system = power_on(&program);
    start(&mut system);
    let end = system.pippin_field_candidate().unwrap();
    let before = Time::pippin(end.edge - PippinTimebase::CORE_CLOCK);
    let mut recovery = system.slot();
    let mut log = Log::default();
    assert_eq!(
        system.run_pippin_field(before, &mut recovery, &mut log),
        RunOutcome::Reached(before)
    );
    assert!(system.machine().now().edge > end.edge);
    assert_eq!(system.pippin_fields_completed(), 0);
    let limit = Time::pippin(end.edge + PippinTimebase::TICKS_PER_SECOND / 60);
    assert_eq!(
        system.run_pippin_field(limit, &mut recovery, &mut log),
        RunOutcome::Reached(end)
    );
    assert_eq!(system.pippin_fields_completed(), 1);
    let mut straight = power_on(&program);
    let mut expected = Log::default();
    assert_eq!(
        straight.run_pippin_with_output(&mut Play, end, &mut recovery, &mut expected),
        RunOutcome::Reached(end)
    );
    assert_eq!(log.spans, expected.spans);
    assert_eq!(hash(&mut system), hash(&mut straight));
}

/// ADR-0058 §4: a cut leaves no mark on the picture.
#[test]
fn cuts_do_not_change_the_picture() {
    let program = {
        let mut program = picture();
        program.word(LOOP);
        program
    };
    let end = 900;
    let run = |step: u64| {
        let mut system = power_on(&program);
        let mut recovery = system.slot();
        let mut log = Log::default();
        for clock in (step..=end).step_by(step as usize) {
            let target = Time::pippin(clock * PippinTimebase::CORE_CLOCK);
            let outcome = system.run_pippin_with_output(&mut Play, target, &mut recovery, &mut log);
            assert_eq!(outcome, RunOutcome::Reached(target));
        }
        let (mut scratch, mut cache) = system.hash_tools();
        let hash = system.state_hash(&mut scratch, &mut cache).unwrap();
        (log, hash)
    };
    let whole = run(end);
    assert_eq!(whole.0.restarts.len(), 1);
    assert!(whole.0.spans.len() > 12);
    for step in [1, 4, 75] {
        assert_eq!(run(step), whole, "{step}");
    }
}

/// ADR-0058, acceptance tests: the time base read at each vertical blank
/// follows from the timing registers. The program waits for the pin and does
/// not use an interrupt.
#[test]
fn a_program_can_time_the_vertical_blank() {
    let mut program = picture();
    // r4 at the pins, r2 at the results.
    program.set(4, VIDEO + 0x68).set(2, 0x3000).words(&[
        0x80A4_0000, // shown: lwz r5, 0(r4)
        0x74A5_0200, // andis. r5, r5, 0x0200
        0x4182_FFF8, // beq shown
        0x80A4_0000, // blank: lwz r5, 0(r4)
        0x74A5_0200, // andis. r5, r5, 0x0200
        0x4082_FFF8, // bne blank
        0x7C6C_42E6, // mftb r3
        0x9062_0000, // stw r3, 0(r2)
        0x3842_0004, // addi r2, r2, 4
        0x4BFF_FFDC, // b shown
    ]);
    let mut machine = program.machine();
    machine.run(20_000).unwrap();
    let results = &machine.board().memory().ram().bytes()[0x3000..0x3000 + 4 * 8];
    let read: Vec<_> = results
        .chunks_exact(4)
        .map(|word| u32::from_be_bytes(word.try_into().unwrap()))
        .collect();
    // 74,310 ticks in a frame, 588 in a step. The loop takes a few steps to
    // see the pin.
    let first = u64::from(read[0]);
    for (n, &value) in (0_u64..).zip(&read) {
        let expected = n * 240 * PippinTimebase::TICKS_PER_SECOND / 31_334_400 / 588;
        assert!(
            (u64::from(value) - first).abs_diff(expected) <= 5,
            "{read:?}"
        );
    }
}

#[test]
fn the_pixel_clock_changes_inside_a_line() {
    let mut machine = picture().word(LOOP).machine();
    while !machine.board().beam().is_running() {
        machine.advance().unwrap();
    }
    let frame = |machine: &mut crate::Machine| {
        let before = machine.board().beam().fields();
        while machine.board().beam().fields() == before {
            machine.advance().unwrap();
        }
        let (start, end) = machine.board().beam().last_frame().unwrap();
        end - start
    };
    let fast = frame(&mut machine);
    // Half the clock: the crystal passes straight through a divider of 2.
    let now = machine.now().edge;
    machine.board.settle(now);
    let (generator, beam) = (&mut machine.board.generator, &mut machine.board.beam);
    assert!(program_clock(generator, beam, now, 3, 0x22));
    assert!(!program_clock(generator, beam, now, 9, 0));
    let mixed = frame(&mut machine);
    let slow = frame(&mut machine);
    assert!(fast < mixed && mixed < slow);
    assert!(slow.abs_diff(2 * fast) <= 2);
}

#[test]
fn a_television_mode_stops_the_run_with_its_name() {
    let mut program = picture();
    program.store(VIDEO + 0x0C, 1 << 30).word(LOOP);
    let mut system = power_on(&program);
    let mut recovery = system.slot();
    let mut log = Log::default();
    let far = Time::pippin(5_000 * PippinTimebase::CORE_CLOCK);
    let outcome = system.run_pippin_with_output(&mut Play, far, &mut recovery, &mut log);
    let RunOutcome::UnknownHardware { cut, evidence } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(evidence, "Pippin television output is not modelled");
    assert_eq!(system.cut(), cut);
    let refused = system.pippin_refused().unwrap();
    let expected = Refusal::Picture {
        address: VIDEO + 0x0C,
        reason: Unmodelled::Interlaced,
    };
    assert_eq!(refused.refusal, expected);
    // The sink heard of the start, and of nothing after the refusal.
    assert_eq!(log.restarts.len(), 1);
    assert!(log.spans.iter().all(|&(_, start, _)| start < cut.edge));
    let mut machine = program.machine();
    assert_eq!(machine.run(5_000), Err(Stop::Refused(refused)));
}

#[test]
fn a_reset_turns_the_output_off() {
    let mut system = power_on(picture().word(LOOP));
    start(&mut system);
    next_frame(&mut system, |_| {});
    let mut log = Log::default();
    system.pippin_reset(&mut log).unwrap();
    assert_eq!(log.restarts, [system.machine().now().edge]);
    assert_eq!(system.pippin_field_candidate(), None);
    assert_eq!(system.pippin_fields_completed(), 1);
    let writer = FieldWriter::new(&mut [], &mut [], &mut []);
    assert!(system.pippin_finish_field(writer).is_none());
    // The program sets it up again and the count goes on.
    let mut recovery = system.slot();
    while !system.machine().board().beam().is_running() {
        let target = Time::pippin(system.cut().edge + PippinTimebase::CORE_CLOCK);
        let outcome = system.run_until(&mut Play, target, &mut recovery);
        assert_eq!(outcome, RunOutcome::Reached(target));
    }
    next_frame(&mut system, |field| {
        assert!(field.info.complete);
        assert_eq!(field.info.index, 1);
    });
}

/// Bit of the vertical blank in the video controller, and input of the video
/// controller in the I/O controller.
const VERTICAL_BLANK: u32 = 1 << 21;
const INPUT: u32 = 1 << 0x1C;

/// Whether the video controller asks for an interrupt.
fn asks(machine: &crate::Machine) -> bool {
    machine.board().interrupts().read(0x2C).unwrap() & INPUT != 0
}

/// Runs through the parts of `frames` frames and counts the requests.
/// `change` hears of the machine after each part.
fn requests(
    machine: &mut crate::Machine,
    frames: u64,
    change: impl Fn(&mut crate::Machine),
) -> u32 {
    let mut count = 0;
    let end = machine.board().beam().fields() + frames;
    while machine.board().beam().fields() < end {
        let before = (asks(machine), machine.board().beam().line());
        machine.advance().unwrap();
        if asks(machine) && !before.0 {
            // Line 5 is the first of the blank.
            assert_eq!((before.1, machine.board().beam().line()), (4, 5));
            count += 1;
        }
        change(machine);
    }
    count
}

#[test]
fn the_blank_asks_once_in_a_frame_if_it_is_enabled() {
    let write = |machine: &mut crate::Machine, offset, value| {
        let video = VIDEO + offset;
        machine.board.write(video, Size::Word, value).unwrap();
    };
    let mut machine = picture().word(LOOP).machine();
    while !machine.board().beam().is_running() {
        machine.advance().unwrap();
    }
    assert_eq!(requests(&mut machine, 3, |_| {}), 0);
    // The level is there, and enabling it shows it at once.
    write(&mut machine, 0x7C, VERTICAL_BLANK.into());
    assert!(asks(&machine));
    // It stays for whole frames until it is cleared.
    assert_eq!(requests(&mut machine, 2, |_| {}), 0);
    assert!(asks(&machine));
    write(&mut machine, 0x80, VERTICAL_BLANK.into());
    assert!(!asks(&machine));
    let clear = |machine: &mut crate::Machine| {
        if asks(machine) {
            write(machine, 0x80, VERTICAL_BLANK.into());
        }
    };
    assert_eq!(requests(&mut machine, 4, clear), 4);
}

/// Counts the requests in `r20` in a handler that clears them.
fn counting() -> Program {
    let mut handler = Program::new();
    handler
        .go(0xFFF0_0500)
        .word(0x3A94_0001) // addi r20, r20, 1
        .store(VIDEO + 0x80, VERTICAL_BLANK)
        .store_le(IO_BASE + 0x28, INPUT)
        .word(0x4C00_0064); // rfi
    let mut program = picture();
    program
        .open_io()
        .store_le(IO_BASE + 0x24, INPUT)
        .store(VIDEO + 0x7C, VERTICAL_BLANK)
        .set(1, 0x8040)
        .words(&[0x7C20_0124, LOOP]); // mtmsr r1
    program.with(&handler, 0xFFF0_0500, 0x100)
}

#[test]
fn cuts_around_the_request_change_nothing() {
    let program = counting();
    let end = 3_000;
    let mut whole = power_on(&program);
    run_to(&mut whole, end);
    let expected = hash(&mut whole);
    let count = whole.machine().cpu().reg.gpr[20];
    assert!((4..=6).contains(&count), "{count}");

    let mut parts = power_on(&program);
    let mut first = parts.slot();
    let mut kept = parts.slot();
    parts.save(&mut first).unwrap();
    let (mut clock, mut open) = (0, 0);
    while clock < end {
        // Every clock while a request is open, and longer steps between.
        let pending = asks(parts.machine());
        open += u32::from(pending);
        clock = (clock + if pending { 1 } else { 1 + clock * 5 % 7 }).min(end);
        run_to(&mut parts, clock);
        parts.save(&mut kept).unwrap();
        parts.load(&mut first).unwrap();
        parts.load(&mut kept).unwrap();
    }
    assert!(open > count, "{open}");
    assert_eq!(hash(&mut parts), expected);
}
