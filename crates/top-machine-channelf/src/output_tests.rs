// SPDX-License-Identifier: MPL-2.0
//! Picture and sound of programs of our own.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::av::{SourceLine, SourceSpan};
use top_channelf::video::Colour;
use top_core::{Play, RunOutcome};
use top_state::file::Directory;

use super::*;
use crate::{ChannelFExt, Firmware, Model};

const FIELD: usize = LINES as usize;
const WHOLE: u64 = u64::MAX / 2;

/// Selects the tone of a port 5 value and draws three red cells, each with a
/// wait of more than a line: the palette column 126 of row 5, which makes the
/// background of that row light grey, and column 10 of rows 5 and 6. Then a
/// branch to itself.
fn power_on(tone: u8) -> System<ChannelF> {
    let mut program = vec![];
    for (colour, column, row) in [(0x40, 126, 5), (0x40, 10, 5), (0x40, 10, 6)] {
        program.extend([0x20, colour, 0xb1]); // LI colour; OUTS 1
        program.extend([0x20, !column & 0x7f, 0xb4]); // LI column; OUTS 4
        program.extend([0x20, tone | (!row & 0x3f), 0xb5]); // LI row; OUTS 5
        program.extend([0x20, 0x20, 0xb0, 0x70, 0xb0]); // the strobe
        program.extend([0x20, 0x08, 0x51, 0x31, 0x94, 0xfe]); // the wait
    }
    program.extend([0x90, 0xff]);
    ChannelF::power_on(
        Model::FirstNtsc,
        Firmware::authored(&program),
        None,
        NonZeroU64::MIN,
    )
    .unwrap()
}

struct Sink<'a, 'b> {
    video: &'a mut FieldWriter<'b>,
    pcm: &'a mut Vec<(u64, [i16; 2])>,
}

impl FrameSink for Sink<'_, '_> {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.video.span(span, codes);
    }

    fn raster_span(&mut self, origin: u64, span: Span, codes: &[PixelCode]) {
        self.video.raster_span(origin, span, codes);
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        self.pcm
            .extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

#[derive(Debug, Eq, PartialEq)]
struct Picture {
    info: FieldInfo,
    lines: Vec<SourceLine>,
    codes: Vec<PixelCode>,
}

impl Picture {
    fn line(&self, index: usize) -> &[PixelCode] {
        &self.codes[index * LINE_CODES..][..LINE_CODES]
    }
}

/// Runs to the end of the field in steps of about `step` ticks.
fn field(system: &mut System<ChannelF>, step: u64, pcm: &mut Vec<(u64, [i16; 2])>) -> Picture {
    let count = system.machine().timing().lines_per_frame() as usize;
    let mut lines = vec![SourceLine::default(); count];
    let mut spans = vec![SourceSpan::default(); count];
    let mut codes = vec![PixelCode(0); count * LINE_CODES];
    let mut video = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    let mut recovery = system.slot();
    let field = system.channelf_field_target().unwrap();
    while system.cut() != field.target {
        let to = Time {
            edge: (system.cut().edge + step).min(field.target.edge),
            ..field.target
        };
        let mut sink = Sink {
            video: &mut video,
            pcm,
        };
        let outcome = system.run_channelf_with_output(&mut Play, to, &mut recovery, &mut sink);
        assert!(matches!(outcome, RunOutcome::Reached(at) if at == system.cut()));
    }
    let captured = system.channelf_finish_field(field, video).unwrap();
    assert_eq!(captured.source, SOURCE);
    Picture {
        info: captured.info,
        lines: captured.lines.to_vec(),
        codes: captured.codes.to_vec(),
    }
}

fn code(colour: Colour) -> PixelCode {
    PixelCode(0x2100_0000 | colour as u32)
}

#[test]
fn a_field_has_every_line_with_the_colours_of_its_cells() {
    let mut system = power_on(0);
    let mut pcm = Vec::new();
    let first = field(&mut system, WHOLE, &mut pcm);
    // Power-on starts a whole frame.
    assert!(first.info.complete && first.info.aligned);
    assert_eq!((first.info.start, first.info.end), (0, 2_661_120));
    let second = field(&mut system, WHOLE, &mut pcm);
    assert!(second.info.complete);
    assert_eq!((second.info.index, second.info.start), (1, 2_661_120));
    let blank = PixelCode(0x2104_0000);
    assert!(blank.is_blank(SOURCE));
    for index in 0..264 {
        assert_eq!(usize::from(second.lines[index].raster), index);
        assert_eq!(
            second.lines[index].origin,
            second.info.start + index as u64 * 10_080
        );
        for (column, pixel) in second.line(index).iter().enumerate() {
            let expected = match (index / 4, column) {
                (64.., _) => blank,
                (5, 10 | 126) => code(Colour::Red),
                (5, _) => code(Colour::LightGrey),
                (6, 10) => code(Colour::White),
                _ => code(Colour::Black),
            };
            assert_eq!(*pixel, expected, "line {index}, column {column}");
        }
    }
    // The first picture shows a cell from the line in which it landed on.
    assert!(
        first
            .line(0)
            .iter()
            .all(|&pixel| pixel == code(Colour::Black))
    );
    assert_eq!(first.line(20), second.line(20));
}

#[test]
fn a_tone_has_its_period_and_decays() {
    // Tone select 1 follows row bit 1: a period of 4 rows.
    let mut system = power_on(0x40);
    let mut pcm = Vec::new();
    for _ in 0..4 {
        field(&mut system, WHOLE, &mut pcm);
    }
    assert!(pcm.iter().zip(0..).all(|(frame, index)| frame.0 == index));
    assert_eq!(system.channelf_audio_position(), pcm.len() as u64);
    assert!(pcm.iter().all(|(_, [left, right])| left == right));
    let level = |index: usize| pcm[index].1[0];
    let full = i16::try_from(u32::from(u16::MAX / 6) * 32_767 / 48_000).unwrap();
    let peak = pcm.iter().map(|frame| frame.1[0]).max().unwrap();
    // The first high phase starts at row 2, 8 lines into the decay.
    assert!((full - full / 10..full).contains(&peak), "{peak} of {full}");
    let rises: Vec<usize> = (1..pcm.len())
        .filter(|&index| level(index - 1) == 0 && level(index) > 0)
        .collect();
    // 16 high phases in each frame, 16 lines of 10,080 ticks apart, which is
    // 48.06 samples. The gap over the end of a frame is 2 rows longer.
    assert_eq!(rises.len(), 4 * 16);
    for (index, pair) in rises.windows(2).enumerate() {
        let gap = pair[1] - pair[0];
        let expected = if index % 16 == 15 { 72 } else { 48 };
        assert!(gap.abs_diff(expected) <= 1, "{gap} after rise {index}");
    }
    // Three frames are 792 lines of 62.6 us. A half-life of 9 ms leaves
    // 1/45.5 of the amplitude.
    let first = i32::from(level(rises[0] + 10));
    let fourth = i32::from(level(rises[48] + 10));
    assert!((44..=47).contains(&(first / fourth)), "{first} {fourth}");

    let mut silent = power_on(0);
    pcm.clear();
    field(&mut silent, WHOLE, &mut pcm);
    assert!(!pcm.is_empty() && pcm.iter().all(|frame| frame.1 == [0; 2]));
}

#[test]
fn output_does_not_depend_on_where_a_run_is_cut() {
    let capture = |step| {
        let mut system = power_on(0x80);
        let mut pcm = Vec::new();
        let fields: Vec<Picture> = (0..2).map(|_| field(&mut system, step, &mut pcm)).collect();
        (fields, pcm)
    };
    let whole = capture(WHOLE);
    // One clock, one line, and steps that divide neither a line nor a frame.
    for step in [90, 10_080, 9_973, 777_777] {
        assert!(capture(step) == whole, "{step}");
    }
}

#[test]
fn a_restored_state_delivers_the_rest_of_the_field() {
    let mut whole = power_on(0x40);
    let mut pcm = Vec::new();
    let expected = field(&mut whole, WHOLE, &mut pcm);
    // At the start of a line, inside one, and in the last line.
    for (line, clock) in [(0, 1), (21, 0), (21, 50), (263, 111)] {
        let cut = Time::md(line * 10_080 + clock * 90);
        let mut early = power_on(0x40);
        let mut recovery = early.slot();
        assert!(matches!(
            early.run_until(&mut Play, cut, &mut recovery),
            RunOutcome::Reached(at) if at == cut
        ));
        let played = usize::try_from(early.channelf_audio_position()).unwrap();
        let mut scratch = early.state_scratch();
        let (bytes, entries) = early.channelf_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let length = early.channelf_save_file(&mut file, &mut scratch).unwrap();
        let mut fresh = power_on(0x40);
        let mut directory = Directory::new(entries);
        fresh
            .channelf_load_file(&file[..length], &mut scratch, &mut directory)
            .unwrap();

        let mut rest = Vec::new();
        let partial = field(&mut fresh, WHOLE, &mut rest);
        assert!(!partial.info.complete && !partial.info.aligned);
        assert_eq!(partial.info.end, expected.info.end);
        // A line that starts on the cut is still to come.
        let first = usize::try_from(line).unwrap() + usize::from(clock != 0);
        assert_eq!(partial.lines.len(), FIELD - first);
        for index in first..FIELD {
            assert_eq!(partial.line(index - first), expected.line(index));
        }
        // The last clock of the field may hold no sample.
        assert!(rest == pcm[played..], "line {line}, clock {clock}");
    }
}

#[test]
fn single_source_pal_raster_and_sound_survive_irregular_cuts() {
    for model in [Model::FirstPal, Model::SecondPal] {
        let capture = |step| {
            let mut system = ChannelF::power_on(
                model,
                Firmware::authored(&[0x20, 0x40, 0xb5, 0x90, 0xff]),
                None,
                NonZeroU64::MIN,
            )
            .unwrap();
            let mut pcm = Vec::new();
            for index in 0..2 {
                let picture = field(&mut system, step, &mut pcm);
                assert!(picture.info.complete);
                assert_eq!(picture.info.standard, VideoStandard::Pal);
                assert_eq!(picture.info.end, (index + 1) * 319_488);
                assert_eq!(picture.lines.len(), 312);
                for (line, source) in picture.lines.iter().enumerate() {
                    assert_eq!(source.origin, index * 319_488 + line as u64 * 1024);
                }
            }
            assert!(pcm.iter().any(|(_, frame)| frame[0] > 0));
            assert!((1916..=1917).contains(&pcm.len()));
            pcm
        };
        assert_eq!(capture(997), capture(WHOLE));
    }
}
