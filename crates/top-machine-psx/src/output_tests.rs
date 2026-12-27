// SPDX-License-Identifier: MPL-2.0
//! Fields as a session captures them.

use alloc::vec;
use core::num::NonZeroU64;

use top_bus::av::{SourceLine, SourceSpan};
use top_core::{Play, RunOutcome};
use top_disc::DiscSet;
use top_psx::{Board, ConsoleProfile, ConsoleRegion};

use super::*;
use crate::{PsxExt, tests::Program};

#[path = "raster_tests.rs"]
mod raster;

const GP0: u32 = 0x1f80_1810;
const GP1: u32 = 0x1f80_1814;
/// First line of the display range.
const TOP: u16 = 16;
/// First clock of the display range.
const LEFT: u64 = 0x260;

/// Memory line 0 red and line 1 green, shown 320 dots wide from line 16 to
/// 255 in the given display mode.
fn program(mode: u32) -> System<Psx> {
    let mut program = Program::start();
    program.store(GP0, 0x0200_00f8);
    program.store(GP0, 0x0000_0000);
    program.store(GP0, 0x0001_0140);
    program.store(GP0, 0x0200_f800);
    program.store(GP0, 0x0001_0000);
    program.store(GP0, 0x0001_0140);
    program.store(GP1, 0x06c6_0260);
    program.store(GP1, 0x0704_0010);
    program.store(GP1, 0x0800_0000 | mode);
    program.store(GP1, 0x0300_0000);
    let profile = ConsoleProfile::new(Board::Pu18, ConsoleRegion::NorthAmerica);
    Psx::power_on(
        profile,
        program.image(),
        DiscSet::default(),
        NonZeroU64::MIN,
    )
    .unwrap()
}

/// Runs to the next end of a field and shows the field to `check`.
fn next_field(system: &mut System<Psx>, check: impl FnOnce(&Field<'_>)) {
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
    let (mut lines, mut spans) = (vec![line; 320], vec![span; 1_000]);
    let mut codes = vec![PixelCode(0); 300_000];
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    let mut recovery = system.slot();
    let before = system.psx_fields_completed();
    while system.psx_fields_completed() == before {
        let target = system.psx_field_candidate().unwrap();
        assert_eq!(
            system.run_psx_with_output(&mut Play, target, &mut recovery, &mut writer),
            RunOutcome::Reached(target)
        );
    }
    assert_eq!(system.psx_fields_completed(), before + 1);
    check(&system.psx_finish_field(writer).unwrap());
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

fn colour(red: u8, green: u8) -> PixelCode {
    PixelCode::rgb888(SOURCE, Some([red, green, 0]))
}

#[test]
fn a_field_has_every_line_with_its_borders() {
    let mut system = program(1);
    let time = system.machine().board.timebase();
    let clock = time.video_clock();
    let mut end = 0;
    // The first field starts at power on, before the mode is set.
    next_field(&mut system, |field| {
        assert!(field.info.complete);
        assert_eq!((field.info.index, field.info.start), (0, 0));
        end = field.info.end;
    });
    next_field(&mut system, |field| {
        let info = field.info;
        assert!(info.complete && info.aligned && info.start_cut.is_none());
        assert_eq!(field.source, SOURCE);
        assert_eq!((info.index, info.start), (1, end));
        assert_eq!(info.standard, VideoStandard::Ntsc);
        assert_eq!(info.parity, Parity::Progressive);
        assert_eq!(field.lines.len(), 263);
        let line = standard_line(time, Standard::Ntsc);
        assert_eq!(info.end - info.start, 263 * line);
        assert!(
            field
                .lines
                .iter()
                .zip(0..)
                .all(|(entry, n)| entry.origin == info.start + n * line)
        );
        assert!(field.digest().is_some());

        assert_eq!(spans(field, 0), [(0, line, &[BLANK][..])]);
        let left = LEFT * clock;
        let right = left + 320 * 8 * clock;
        for (row, shown) in [(0, colour(248, 0)), (1, colour(0, 248)), (2, colour(0, 0))] {
            assert_eq!(
                spans(field, TOP + row),
                [
                    (0, left, &[BLANK][..]),
                    (left, 8 * clock, &[shown; 320][..]),
                    (right, line - right, &[BLANK][..]),
                ]
            );
        }
        assert_eq!(spans(field, 255).len(), 3);
        assert_eq!(spans(field, 256).len(), 1);
    });
}

/// 480 lines: each field shows every second line of video memory.
#[test]
fn interlaced_fields_share_the_picture() {
    let mut system = program(0x25);
    next_field(&mut system, |_| {});
    let mut seen = Vec::new();
    for _ in 0..4 {
        next_field(&mut system, |field| {
            assert!(field.info.complete);
            let shown = spans(field, TOP)[1].2[0];
            seen.push((field.info.parity, field.lines.len(), shown));
        });
    }
    let upper = (Parity::Even, 263, colour(248, 0));
    let lower = (Parity::Odd, 262, colour(0, 248));
    assert_eq!(seen, [lower, upper, lower, upper]);
}

/// A capture that begins inside a field says so.
#[test]
fn a_late_capture_is_not_complete() {
    let mut system = program(1);
    let target = Time::psx(50 * standard_line(system.machine().board.timebase(), Standard::Ntsc));
    let mut recovery = system.slot();
    assert_eq!(
        system.run_until(&mut Play, target, &mut recovery),
        RunOutcome::Reached(target)
    );
    next_field(&mut system, |field| {
        assert!(!field.info.complete && !field.info.aligned);
        let cut = field.info.start_cut.unwrap();
        assert_eq!(cut.raster, field.lines[0].raster);
        assert!(cut.raster >= 49);
        assert_eq!(field.digest(), None);
    });
    next_field(&mut system, |field| assert!(field.info.complete));
}

/// Records where the picture starts again.
struct Restart(Option<u64>);

impl FrameSink for Restart {
    fn span(&mut self, _: Span, _: &[PixelCode]) {}

    fn field_restart(&mut self, origin: u64) {
        self.0 = Some(origin);
    }
}

#[test]
fn a_reset_starts_a_new_field() {
    let mut system = program(1);
    next_field(&mut system, |_| {});
    let line = standard_line(system.machine().board.timebase(), Standard::Ntsc);
    let target = Time::psx(300 * line);
    let mut recovery = system.slot();
    assert_eq!(
        system.run_until(&mut Play, target, &mut recovery),
        RunOutcome::Reached(target)
    );
    let mut restart = Restart(None);
    system.psx_reset(&mut restart).unwrap();
    let origin = restart.0.unwrap();
    assert!(origin >= target.edge);
    assert_eq!(system.psx_fields_completed(), 1);
    let writer = FieldWriter::new(&mut [], &mut [], &mut []);
    assert!(system.psx_finish_field(writer).is_none());
    next_field(&mut system, |field| {
        assert!(field.info.complete && field.info.aligned);
        assert_eq!((field.info.index, field.info.start), (1, origin));
    });
}
