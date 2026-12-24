// SPDX-License-Identifier: MPL-2.0
//! Fields of the board with a scripted master in the processor's place.

extern crate alloc;

use alloc::{vec, vec::Vec};

use top_bus::{
    CycleReq,
    av::{Field, FieldWriter, Parity, PixelCode, SourceId, SourceLine, SourceSpan, VideoStandard},
};
use top_time::Time;

use super::*;
use crate::tests::{CF, CLOCK, DCR1, HZ50, HZ60, LINE, Script, run, settled, write};

/// DCR1 bits: 60 Hz, interlace, display on.
const FD: u32 = 0x2000;
const SM: u32 = 0x1000;
const DE: u32 = 0x8000;
const CRYSTAL: u64 = 14_112;

struct Capture {
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
}

impl Capture {
    fn new() -> Self {
        Self {
            lines: vec![SourceLine::default(); FIELD_ROWS],
            spans: vec![SourceSpan::default(); FIELD_ROWS],
            codes: vec![PixelCode(0); FIELD_CODES],
        }
    }

    /// Runs one field from `at`, with bus cycles that start there.
    fn field(&mut self, board: &mut Board, at: &mut u64, ops: &[CycleReq]) -> Field<'_> {
        let mut writer = FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes);
        let field = board.field_target(Time::cdi(*at)).unwrap();
        let mut master = Script::new(board.align(*at), ops);
        let mut sink = Output {
            frame: &mut writer,
            fault: |_, _| panic!("the MMU is off"),
        };
        run(board, &mut master, *at, field.target.edge, &mut sink);
        *at = field.target.edge;
        board.finish_field(field.target, field, writer).unwrap()
    }
}

#[test]
fn a_field_has_every_row_once() {
    for (config, format, rows, lines, standard) in [
        (HZ50, 0, 280, 312, VideoStandard::Pal),
        (HZ60, FD, 240, 262, VideoStandard::Ntsc),
    ] {
        let mut board = settled(config);
        let grid = board.timebase();
        let mut capture = Capture::new();
        let mut at = grid.line();
        // The format changes in the first field, which began before.
        let first = capture.field(&mut board, &mut at, &[write(DCR1, DE | CF | format)]);
        assert!(!first.info.aligned && !first.info.complete);
        if format != 0 {
            // It was shorter than expected, and the next one had begun.
            assert!(!capture.field(&mut board, &mut at, &[]).info.complete);
        }
        let mut index = board.wires.at.field;
        for _ in 0..3 {
            index += 1;
            let start = at;
            let field = capture.field(&mut board, &mut at, &[]);
            assert!(field.info.complete && field.info.aligned);
            assert_eq!(field.info.start_cut, None);
            assert_eq!((field.info.index, field.info.standard), (index, standard));
            assert_eq!((field.info.start, field.info.end), (start, at));
            assert_eq!(at - start, lines * grid.line());
            assert_eq!(field.info.parity, Parity::Progressive);
            assert_eq!(field.source, SourceId::CdiMcd212);
            assert_eq!(field.lines.len(), rows);
            // The rows end the field; each picture part ends its line.
            assert_eq!(field.lines[0].origin, at - rows as u64 * grid.line());
            let crystal = grid.video_crystal();
            for span in field.spans {
                assert_eq!((span.start, span.period), (384 * crystal, 2 * crystal));
                assert_eq!(span.count, 768);
            }
            // The backdrop of a cleared chip: black, level 16.
            assert_eq!(
                field.codes[0].rgb_components(SourceId::CdiMcd212),
                Some([16; 3])
            );
            assert!(field.digest().is_some());
        }
    }
}

#[test]
fn interlaced_fields_say_which_row_they_hold() {
    let mut board = settled(HZ50);
    let mut capture = Capture::new();
    let mut at = LINE;
    capture.field(&mut board, &mut at, &[write(DCR1, CF | SM)]);
    capture.field(&mut board, &mut at, &[]);
    for _ in 0..4 {
        let start = at;
        let field = capture.field(&mut board, &mut at, &[]);
        assert!(field.info.complete);
        assert_eq!(field.lines.len(), 280);
        // The even field of the chip has the longer retrace and the lower rows.
        let lines = match field.info.parity {
            Parity::Even => 312,
            Parity::Odd => 313,
            Parity::Progressive => panic!("the picture is interlaced"),
        };
        assert_eq!(at - start, lines * LINE);
        let odd = field.info.parity == Parity::Even;
        assert_eq!(board.odd_field(), odd);
    }
}

#[test]
fn a_field_entered_inside_is_not_whole() {
    let mut board = settled(HZ50);
    let mut capture = Capture::new();
    let mut at = LINE;
    capture.field(&mut board, &mut at, &[]);
    let start = at;
    // Stop 100 clocks into row 5, after 32 lines of retrace.
    let inside = start + 37 * LINE + 100 * CLOCK;
    run(
        &mut board,
        &mut Script::new(start, &[]),
        start,
        inside,
        &mut (),
    );
    at = inside;
    let field = capture.field(&mut board, &mut at, &[]);
    assert!(!field.info.complete && !field.info.aligned);
    let cut = field.info.start_cut.unwrap();
    assert_eq!((cut.raster, cut.offset), (5, 100 * CLOCK));
    assert_eq!(cut.line_ticks, LINE);
    assert_eq!(field.lines[0].raster, 6);
    assert_eq!(at, start + 312 * LINE);
    assert!(capture.field(&mut board, &mut at, &[]).info.complete);
}

#[test]
fn a_change_of_format_costs_one_field() {
    let mut board = settled(HZ50);
    let mut capture = Capture::new();
    let mut at = LINE;
    capture.field(&mut board, &mut at, &[]);
    // Lines of 1,792 crystals from here on: the field ends early.
    let start = at;
    let short = capture.field(&mut board, &mut at, &[write(DCR1, 0)]);
    assert!(short.info.aligned && !short.info.complete);
    let rest = capture.field(&mut board, &mut at, &[]);
    assert!(!rest.info.aligned && !rest.info.complete);
    assert_eq!(at, start + 2 * 312 * 1_792 * CRYSTAL);
    let whole = capture.field(&mut board, &mut at, &[]);
    assert!(whole.info.complete);
    assert_eq!(whole.spans[0].count, 720);
    assert_eq!(at, start + 3 * 312 * 1_792 * CRYSTAL);
}
