// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::av::{SourceLine, SourceSpan};
use top_core::{Play, RunOutcome, System};

use super::*;
use crate::machine::tests::show_launch;
use crate::testing::{Code, LAYERS, PICTURE, launch};
use crate::{Marty, MartyExt};

/// What a capture keeps of a field.
#[derive(Debug, PartialEq, Eq)]
struct Kept {
    info: FieldInfo,
    digest: Option<u64>,
    lines: Vec<Line>,
}

/// Line, tick at which it starts, and its spans: start, period and codes.
type Line = (u16, u64, Vec<(u64, u64, Vec<PixelCode>)>);

/// The sound and the picture of a run.
struct Host<'a, 'b> {
    writer: &'a mut FieldWriter<'b>,
    pairs: &'a mut Vec<[i16; 2]>,
}

impl FrameSink for Host<'_, '_> {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.writer.span(span, codes);
    }

    fn raster_span(&mut self, origin: u64, span: Span, codes: &[PixelCode]) {
        self.writer.raster_span(origin, span, codes);
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        assert_eq!(batch.first, self.pairs.len() as u64, "a gap in the sound");
        self.pairs.extend_from_slice(batch.frames);
    }
}

fn power_on(launch: crate::board::Launch) -> System<Marty> {
    Marty::power_on(launch, NonZeroU64::MIN).unwrap()
}

/// Run to the end of the field, with cuts after so many ticks.
fn next_field(system: &mut System<Marty>, pairs: &mut Vec<[i16; 2]>, stride: u64) -> Kept {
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
    let (mut lines, mut spans) = (vec![line; FIELD_ROWS], vec![span; 4 * FIELD_ROWS]);
    let mut codes = vec![PixelCode(0); FIELD_CODES];
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    let field = system.marty_field_target().unwrap();
    let mut recovery = system.slot();
    while system.cut() != field.target {
        let edge = field.target.edge.min(system.cut().edge + stride);
        let mut host = Host {
            writer: &mut writer,
            pairs: &mut *pairs,
        };
        assert_eq!(
            system.run_marty_with_output(&mut Play, Time::marty(edge), &mut recovery, &mut host),
            RunOutcome::Reached(Time::marty(edge))
        );
    }
    let field = system.marty_finish_field(field, writer).unwrap();
    assert_eq!(field.source, SOURCE);
    let codes =
        |span: &SourceSpan| field.codes[span.first as usize..][..usize::from(span.count)].to_vec();
    let lines = field.lines.iter().map(|line| {
        let spans = &field.spans[line.first_span as usize..][..line.span_count as usize];
        let spans = spans
            .iter()
            .map(|span| (span.start, span.period, codes(span)));
        (line.raster, line.origin, spans.collect())
    });
    Kept {
        info: field.info,
        digest: field.digest(),
        lines: lines.collect(),
    }
}

#[test]
fn a_field_has_the_whole_picture() {
    let mut system = power_on(show_launch());
    let mut pairs = Vec::new();
    // The program starts the picture inside the first field.
    let first = next_field(&mut system, &mut pairs, FIELD);
    assert!(first.info.complete && first.lines.len() > 100);
    for index in 1..3 {
        let field = next_field(&mut system, &mut pairs, FIELD);
        let info = field.info;
        assert!(info.complete && info.aligned && info.start_cut.is_none());
        assert_eq!((info.index, info.start), (index, index * FIELD));
        assert_eq!(info.end, info.start + FIELD);
        assert_eq!(info.parity, Parity::Progressive);
        assert_eq!(info.standard, VideoStandard::Ntsc);
        assert!(field.digest.is_some());
        let rows: Vec<_> = field.lines.iter().map(|line| line.0).collect();
        assert_eq!(rows, (27..227).collect::<Vec<_>>());
        for (raster, origin, spans) in &field.lines {
            assert_eq!(*origin, info.start + u64::from(*raster) * LINE);
            // The palette can change inside the line, but nothing is missing.
            let [(start, period, codes)] = &spans[..] else {
                panic!("{} spans", spans.len());
            };
            assert_eq!((*start, *period), (300 * 1206, 1206));
            assert_eq!(codes.len(), 256);
        }
        // The program changes the blue of colour 0 only.
        let blues = |code: &PixelCode| {
            (0..16).any(|blue| *code == PixelCode::rgb888(SOURCE, Some([0, 0, blue * 0x11])))
        };
        assert!(field.lines[100].2[0].2.iter().all(blues));
    }
    assert_eq!(pairs.len() as u64, (3 * FIELD - 1) / PAIR);
    assert!(pairs.iter().any(|pair| *pair != [0; 2]));
}

#[test]
fn cuts_do_not_change_what_the_host_gets() {
    let run = |stride| {
        let mut system = power_on(show_launch());
        let mut pairs = Vec::new();
        let fields = [(); 2].map(|()| next_field(&mut system, &mut pairs, stride));
        (fields, pairs)
    };
    let whole = run(FIELD);
    for stride in [FIELD / 3, 3_333_333] {
        assert!(run(stride) == whole, "cuts after {stride}");
    }
}

/// A console that shows a picture with other registers, then runs some more code.
fn picture(changes: &[(u8, u16)], more: &Code) -> System<Marty> {
    let mut main = Code::default();
    main.start().out(0xff81, 0x0f);
    for (register, value) in PICTURE {
        let change = changes.iter().find(|change| change.0 == register);
        main.crtc(register, change.map_or(value, |change| change.1));
    }
    for (port, value) in LAYERS {
        main.out(port, value);
    }
    main.bytes(&more.0);
    power_on(launch(&[(0, &main)]))
}

/// 640 by 480 dots at 31 kHz.
const VGA: [(u8, u16); 15] = [
    (0x00, 0x60),
    (0x04, 0x31f),
    (0x05, 0),
    (0x08, 0x419),
    (0x09, 0x8a),
    (0x0a, 0x30a),
    (0x0b, 0x8a),
    (0x0c, 0x30a),
    (0x0d, 0x46),
    (0x0e, 0x406),
    (0x0f, 0x46),
    (0x10, 0x406),
    (0x12, 0x8a),
    (0x16, 0x8a),
    (0x1d, 2),
];

#[test]
fn the_fields_of_an_interlaced_picture_have_a_parity() {
    let mut system = picture(&VGA, Code::default().wait_for_ever());
    let mut pairs = Vec::new();
    next_field(&mut system, &mut pairs, FIELD);
    for parity in [Parity::Odd, Parity::Even, Parity::Odd] {
        let field = next_field(&mut system, &mut pairs, FIELD);
        assert_eq!(field.info.parity, parity);
        assert!(field.info.complete);
        // 480 lines in two fields.
        assert_eq!(field.lines.len(), 240);
        assert_eq!(field.lines[239].0, field.lines[0].0 + 239);
        assert!(field.lines[239].0 <= 262);
        for line in &field.lines {
            let dots: usize = line.2.iter().map(|span| span.2.len()).sum();
            assert_eq!((line.2[0].1, dots), (LINE / 800, 640));
        }
    }
}

/// The parity is that of the lines that were shown, also after a state.
#[test]
fn a_change_below_the_picture_does_not_change_the_parity() {
    let mut system = picture(&[], Code::default().crtc(0x13, 0x50).wait_for_ever());
    let mut recovery = system.slot();
    let mut run = |system: &mut System<Marty>, edge| {
        let at = Time::marty(edge);
        let outcome = system.run_until(&mut Play, at, &mut recovery);
        assert_eq!(outcome, RunOutcome::Reached(at));
    };
    run(&mut system, 3 * FIELD);
    for parity in [Parity::Odd, Parity::Progressive] {
        let field = system.marty_field_target().unwrap();
        run(&mut system, field.target.edge - 10 * LINE);
        system
            .access(&crate::run::owner::KEY)
            .admit(|machine| {
                let now = machine.time() - 1;
                for (port, value) in [(0x440, 0x13), (0x442, 0), (0x443, 0)] {
                    machine.board.video.write_port(port, value, now, &mut ());
                }
                Ok::<_, top_state::StateError>(())
            })
            .unwrap();
        let mut slot = system.slot();
        system.save(&mut slot).unwrap();
        system.load(&mut slot).unwrap();
        run(&mut system, field.target.edge);
        let writer = FieldWriter::new(&mut [], &mut [], &mut []);
        let field = system.marty_finish_field(field, writer).unwrap();
        assert_eq!(field.info.parity, parity);
    }
}

#[test]
fn a_capture_from_inside_a_field_says_so() {
    let mut system = power_on(show_launch());
    let cut = Time::marty(FIELD + 100 * LINE + 7);
    let mut recovery = system.slot();
    assert_eq!(
        system.run_until(&mut Play, cut, &mut recovery),
        RunOutcome::Reached(cut)
    );
    let field = system.marty_field_target().unwrap();
    assert_eq!(field.target, Time::marty(2 * FIELD));
    let writer = FieldWriter::new(&mut [], &mut [], &mut []);
    assert!(system.marty_finish_field(field, writer).is_none());

    let mut pairs = vec![[0; 2]; (cut.edge - 1) as usize / PAIR as usize];
    let late = next_field(&mut system, &mut pairs, FIELD);
    assert!(!late.info.complete && !late.info.aligned);
    let start = FieldCut {
        raster: 100,
        offset: 7,
        line_ticks: LINE,
    };
    assert_eq!(late.info.start_cut, Some(start));
    assert_eq!((late.info.index, late.digest), (1, None));
    let next = next_field(&mut system, &mut pairs, FIELD);
    assert!(next.info.complete && next.info.index == 2);
}

/// A program that changes the mode all the time still gives each television line
/// at most once, from the top, in one piece.
#[test]
fn a_mode_that_moves_keeps_the_order_of_the_lines() {
    let mut more = Code::default();
    let start = more.0.len();
    // HST, VST1, the dot clock, and stop and start.
    for (register, value) in [
        (0x04, 1559),
        (0x04, 1819),
        (0x05, 60),
        (0x1d, 1),
        (0x04, 1399),
        (0x05, 6),
        (0x1c, 0x0030),
        (0x04, 1819),
        (0x1c, 0x8030),
        (0x1d, 2),
        (0x04, 799),
        (0x1d, 0),
        (0x04, 1819),
    ] {
        more.crtc(register, value).pause(200).pause(200).pause(177);
    }
    let length = u16::try_from(more.0.len() + 3 - start).unwrap();
    let [low, high] = length.wrapping_neg().to_le_bytes();
    more.bytes(&[0xe9, low, high]); // JMP
    let mut system = picture(&[], &more);
    let mut pairs = Vec::new();
    let mut lines = 0;
    for _ in 0..12 {
        let field = next_field(&mut system, &mut pairs, FIELD);
        assert!(field.info.complete);
        for pair in field.lines.windows(2) {
            assert!(pair[0].0 < pair[1].0);
        }
        lines += field.lines.len();
    }
    assert!(lines > 500, "{lines}");
}
