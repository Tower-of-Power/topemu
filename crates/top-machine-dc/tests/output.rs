// SPDX-License-Identifier: MPL-2.0
//! Picture and sound as a session gets them. The register values are those of
//! the usual 640 by 480 modes; the expected times follow from ADR-0060 §2.
mod common;

use core::num::NonZeroU64;

use common::{CORE, CORE_REGS, MASK_6, NOP, Program, SECOND};
use top_bus::DevicePath;
use top_bus::av::{
    Field, FieldWriter, FrameSink, Parity, PcmBatch, PixelCode, SourceId, SourceLine, SourceSpan,
    Span, VideoStandard,
};
use top_core::{Play, RunOutcome, System};
use top_dc::ConsoleProfile;
use top_machine_dc::{Dc, DcExt, HostError};
use top_maple::ControllerCondition;
use top_state::Scratch;
use top_state::file::Directory;
use top_time::{DcTimebase, Time};

/// Ticks of a 27 MHz clock and of a line of 858 of them.
const PIXEL: u64 = DcTimebase::VIDEO_CLOCK;
const LINE: u64 = 858 * PIXEL;
const FB_R_CTRL: u32 = CORE_REGS + 0x044;

/// Two fields of a raster register.
const fn pair(high: u32, low: u32) -> u32 {
    (high << 16) | low
}

/// `FB_R_SIZE`: the modulus, the lines and the words of a line, less one.
const fn size(modulus: u32, lines: u32, words: u32) -> u32 {
    (modulus << 20) | (lines << 10) | words
}

const VGA: [(u32, u32); 11] = [
    (CORE_REGS + 0x0D8, 0x020C_0359), // SPG_LOAD
    (CORE_REGS + 0x0D0, 0x100),       // SPG_CONTROL
    (CORE_REGS + 0x0D4, pair(126, 837)),
    (CORE_REGS + 0x0DC, pair(36, 516)),
    (CORE_REGS + 0x0EC, 172), // VO_STARTX
    (CORE_REGS + 0x0F0, pair(40, 40)),
    (CORE_REGS + 0x0E8, 0x0016_0000),
    (CORE_REGS + 0x05C, size(1, 479, 319)),
    (CORE_REGS + 0x050, 0),           // FB_R_SOF1
    (CORE_REGS + 0x040, 0x0012_3456), // VO_BORDER_COL
    (FB_R_CTRL, 0x0080_0005),
];
/// 320 pixels in a line of 240 of each field, two clocks a pixel.
const NTSC: [(u32, u32); 12] = [
    (CORE_REGS + 0x0D8, 0x020C_0359),
    (CORE_REGS + 0x0D0, 0x150),
    (CORE_REGS + 0x0D4, pair(126, 837)),
    (CORE_REGS + 0x0DC, pair(36, 516)),
    (CORE_REGS + 0x0EC, 164),
    (CORE_REGS + 0x0F0, pair(18, 18)),
    (CORE_REGS + 0x0E8, 0x0016_0100),
    (CORE_REGS + 0x05C, size(161, 239, 159)),
    (CORE_REGS + 0x050, 0),
    (CORE_REGS + 0x054, 640), // FB_R_SOF2
    (CORE_REGS + 0x040, 0),
    (FB_R_CTRL, 0x0000_0005),
];

fn start(program: &Program) -> System<Dc> {
    let setup = program.setup(ConsoleProfile::default());
    Dc::power_on(setup, NonZeroU64::MIN).unwrap()
}

/// Runs until a field has ended and shows it to `check`.
fn next_field(system: &mut System<Dc>, check: impl FnOnce(&Field<'_>)) {
    let mut lines = vec![SourceLine::default(); 1_100];
    let mut spans = vec![SourceSpan::default(); 10_000];
    let mut codes = vec![PixelCode(0); 900_000];
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    let mut recovery = system.slot();
    let before = system.dc_fields_completed();
    while system.dc_fields_completed() == before {
        let target = system.dc_field_candidate().unwrap();
        let outcome = system.run_dc_with_output(&mut Play, target, &mut recovery, &mut writer);
        assert_eq!(outcome, RunOutcome::Reached(target));
    }
    assert_eq!(system.dc_fields_completed(), before + 1);
    check(&system.dc_finish_field(writer).unwrap());
}

/// The spans of a line: start, period and codes.
fn spans<'a>(field: &'a Field<'_>, line: usize) -> Vec<(u64, u64, &'a [PixelCode])> {
    let line = &field.lines[line];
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

fn colour(red: u8, green: u8, blue: u8) -> PixelCode {
    PixelCode::rgb888(SourceId::DcHolly, Some([red, green, blue]))
}

const BLANK: PixelCode = PixelCode::rgb888(SourceId::DcHolly, None);

#[test]
fn a_vga_field_has_the_picture_its_border_and_the_blanking() {
    let mut program = Program::new();
    program.store(&VGA);
    // Red and green, then blue in the second line.
    program.store(&[(0xA500_0000, 0x07E0_F800), (0xA500_0500, 0x001F)]);
    program.halt();
    let mut system = start(&program);
    let mut end = 0;
    next_field(&mut system, |field| {
        assert_eq!((field.info.index, field.info.start), (0, 0));
        end = field.info.end;
    });
    next_field(&mut system, |field| {
        let info = field.info;
        assert!(info.complete && info.aligned && info.start_cut.is_none());
        assert_eq!(field.source, SourceId::DcHolly);
        assert_eq!((info.index, info.start), (1, end));
        assert_eq!(info.end - info.start, 6_709_903_200);
        assert_eq!(info.standard, VideoStandard::Ntsc);
        assert_eq!(info.parity, Parity::Progressive);
        assert_eq!(field.lines.len(), 525);
        for (n, line) in (0..).zip(field.lines) {
            assert_eq!(line.origin, info.start + n * LINE);
        }
        assert_eq!(spans(field, 0), [(0, LINE, &[BLANK][..])]);
        let border = colour(0x12, 0x34, 0x56);
        assert_eq!(
            spans(field, 38),
            [
                (0, 126 * PIXEL, &[BLANK][..]),
                (126 * PIXEL, PIXEL, &[border; 711][..]),
                (837 * PIXEL, 21 * PIXEL, &[BLANK][..]),
            ]
        );
        // The border and the picture have the same pixels, so they are one
        // span.
        for (line, first) in [
            (40, [colour(0xF8, 0, 0), colour(0, 0xFC, 0)]),
            (41, [colour(0, 0, 0xF8), colour(0, 0, 0)]),
        ] {
            let mut pixels = vec![border; 711];
            pixels[46..46 + 640].fill(colour(0, 0, 0));
            pixels[46..48].copy_from_slice(&first);
            assert_eq!(spans(field, line)[1], (126 * PIXEL, PIXEL, &pixels[..]));
        }
        assert_eq!(spans(field, 520), spans(field, 0));
        assert!(field.digest().is_some());
    });
}

#[test]
fn interlaced_fields_follow_each_other() {
    let mut program = Program::new();
    program.store(&NTSC);
    // The first line is in field 1 and the second in field 2.
    program.store(&[(0xA500_0000, 0xF800), (0xA500_0280, 0x07E0)]);
    program.halt();
    let mut system = start(&program);
    // The first field is the one in which the program sets the picture up.
    let mut end = 0;
    next_field(&mut system, |field| end = field.info.end);
    let mut fields = Vec::new();
    for _ in 0..4 {
        next_field(&mut system, |field| {
            let info = field.info;
            assert!(info.complete);
            assert_eq!(info.start, end);
            end = info.end;
            let lines = u64::try_from(field.lines.len()).unwrap();
            assert_eq!(info.end - info.start, lines * 2 * LINE);
            let picture = spans(field, 18)[1];
            assert_eq!((picture.0, picture.1), (126 * 2 * PIXEL, 4 * PIXEL));
            fields.push((info.parity, lines, picture.2[19]));
        });
    }
    let red = (Parity::Even, 263, colour(0xF8, 0, 0));
    let green = (Parity::Odd, 262, colour(0, 0xFC, 0));
    let expected = if fields[0] == red {
        [red, green, red, green]
    } else {
        [green, red, green, red]
    };
    assert_eq!(fields[..], expected);
}

/// Everything that a run gives out.
#[derive(Default, PartialEq)]
struct Recorder {
    /// Start of the line, the pixels' place, and the pixels.
    spans: Vec<(u64, u16, u64, u64, Vec<PixelCode>)>,
    frames: Vec<[i16; 2]>,
}

impl FrameSink for Recorder {
    fn span(&mut self, _: Span, _: &[PixelCode]) {
        panic!("a span without its line");
    }

    fn raster_span(&mut self, origin: u64, span: Span, codes: &[PixelCode]) {
        let row = (origin, span.raster, span.start, span.period, codes.to_vec());
        self.spans.push(row);
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        assert_eq!(batch.first, self.frames.len() as u64);
        self.frames.extend(batch.frames);
    }
}

fn record(system: &mut System<Dc>, cuts: impl IntoIterator<Item = u64>) -> Recorder {
    let mut recorder = Recorder::default();
    let mut recovery = system.slot();
    for cut in cuts {
        let target = Time::dc(cut * CORE);
        let outcome = system.run_dc_with_output(&mut Play, target, &mut recovery, &mut recorder);
        assert_eq!(outcome, RunOutcome::Reached(target));
    }
    recorder
}

/// Changes the pixel clock and the length of the line all the time, and
/// resets the console now and then.
fn restless() -> Program {
    let mut program = Program::new();
    program.store(&VGA);
    program.store(&[(MASK_6, 0xFF)]);
    program.set(2, FB_R_CTRL).set(3, 0x0080_0005).set(4, 5);
    program.set(5, CORE_REGS + 0x0D8);
    program.set(6, 0x0005_0359).set(7, 0x0003_0100).set(8, 900);
    // mov.l r4,@r2; mov.l r7,@r5; mov.l r3,@r2; nop; mov.l r6,@r5; dt r8;
    // bf to the start
    program.code(&[0x2242, 0x2572, 0x2232, NOP, 0x2562, 0x4810, 0x8BF8]);
    program.store(&[(0xA05F_6890, 0x7611)]);
    program.halt();
    program
}

#[test]
fn the_lines_have_no_gap_whatever_the_program_does() {
    let mut system = start(&restless());
    let recorder = record(&mut system, [600_000]);
    let (mut line, mut at) = (0, 0);
    let mut lines = 0;
    for (origin, raster, start, period, codes) in &recorder.spans {
        assert_eq!(*start, at, "line {raster} at {origin}");
        if *origin != line {
            assert_eq!(*origin, at);
            line = at;
            lines += 1;
        }
        at += period * codes.len() as u64;
    }
    assert!(lines > 50, "{lines} lines");
    assert!(system.dc_fields_completed() > 5);
}

#[test]
fn the_cuts_do_not_change_what_comes_out() {
    for program in [restless(), {
        let mut program = Program::new();
        program.store(&NTSC).halt();
        program
    }] {
        let end = 150_000;
        let whole = record(&mut start(&program), [end]);
        let cuts = (1..end).step_by(61).chain([end]);
        let pieces = record(&mut start(&program), cuts);
        assert!(whole == pieces, "the cuts changed the output");
        assert!(!whole.spans.is_empty());
    }
}

#[test]
fn a_second_has_48000_frames_of_sound() {
    let mut system = start(Program::new().halt());
    assert_eq!(system.dc_audio_position(), 0);
    let recorder = record(&mut system, [SECOND / 2 / CORE, SECOND / CORE]);
    assert_eq!(recorder.frames.len(), 48_000);
    assert_eq!(system.dc_audio_position(), 48_000);
}

#[test]
fn a_session_plugs_controllers_and_keeps_states() {
    let mut program = Program::new();
    program.store(&VGA).halt();
    let mut system = start(&program);
    let idle = Some(ControllerCondition::idle());
    for port in 0..4 {
        assert_eq!(
            system.dc_set_controller(DevicePath::port(port), idle),
            Ok(())
        );
    }
    let socket = DevicePath {
        port: 0,
        sockets: [1, 0, 0],
    };
    for path in [DevicePath::port(4), DevicePath::CONSOLE, socket] {
        assert_eq!(system.dc_set_controller(path, idle), Err(HostError::Path));
    }
    // A target between two core clocks is the next one.
    let mut recovery = system.slot();
    let outcome = system.run_dc_with_output(
        &mut Play,
        Time::dc(100_000 * CORE - 1),
        &mut recovery,
        &mut (),
    );
    assert_eq!(outcome, RunOutcome::Reached(Time::dc(100_000 * CORE)));
    let horizon = Time::dc(DcTimebase::HORIZON);
    let outcome = system.run_dc_with_output(&mut Play, horizon, &mut recovery, &mut ());
    assert_eq!(outcome, RunOutcome::InvalidTarget);

    let mut scratch = Scratch::new(system.machine().scalars());
    let (size, entries) = system.dc_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let length = system.dc_save_file(&mut file, &mut scratch).unwrap();
    file.truncate(length);
    let mut other = start(&program);
    let mut directory = Directory::new(entries);
    other
        .dc_load_file(&file, &mut scratch, &mut directory)
        .unwrap();
    let positions = [&system, &other].map(DcExt::dc_audio_position);
    assert_eq!(positions[0], positions[1]);
    let mut sinks = [Vec::new(), Vec::new()];
    for (system, sink) in [&mut system, &mut other].into_iter().zip(&mut sinks) {
        let mut recovery = system.slot();
        for cut in (105_000..=200_000).step_by(5_000) {
            let mut lines = Lines(sink);
            let target = Time::dc(cut * CORE);
            let outcome = system.run_dc_with_output(&mut Play, target, &mut recovery, &mut lines);
            assert_eq!(outcome, RunOutcome::Reached(target));
        }
    }
    assert!(sinks[0] == sinks[1] && !sinks[0].is_empty());

    let mut console = start(Program::new().halt());
    let refused = console.dc_load_file(&file, &mut scratch, &mut directory);
    assert!(refused.is_err(), "the boot ROM is another one");
}

#[test]
fn filtered_aica_voice_is_deterministic_across_cuts_and_portable_state() {
    let mut program = Program::new();
    program
        .store(&[
            // Looping 4-sample square wave in AICA sound RAM.
            (0xA080_0000, 0x4000_4000),
            (0xA080_0004, 0xC000_C000),
            (0xA080_0008, 0x4000_4000),
            // AICA master volume and slot 0 with an active sweeping resonant filter.
            (0xA070_2800, 0x000F),
            (0xA070_0008, 0),
            (0xA070_000C, 4),
            (0xA070_0010, 31),
            (0xA070_0014, (0xF << 10) | (31 << 5) | 31),
            (0xA070_0018, 0xE << 11),
            (0xA070_0024, 0x0F00),
            (0xA070_0028, 24),
            (0xA070_002C, 0x0800),
            (0xA070_0030, 0x1C00),
            (0xA070_0034, 0x1000),
            (0xA070_0038, 0x1400),
            (0xA070_003C, 0x0200),
            (0xA070_0040, (28 << 8) | 28),
            (0xA070_0044, (28 << 8) | 28),
            (0xA070_0000, (1 << 15) | (1 << 14) | (1 << 9)),
        ])
        .halt();

    // Uninterrupted run over 10 ms (~480 host PCM frames, ~441 AICA samples).
    let end = SECOND / 100 / CORE;
    let mid = end / 2;
    let whole = record(&mut start(&program), [end]);
    assert!(whole.frames.len() >= 470, "frames={}", whole.frames.len());
    assert!(
        whole.frames.iter().any(|&[l, r]| l != 0 && l == r),
        "expected audible filtered stereo output"
    );

    // Splitting across many arbitrary core-clock cuts produces identical PCM.
    let cuts = (1_000..end).step_by(3_137).chain([end]);
    let split = record(&mut start(&program), cuts);
    assert_eq!(split.frames, whole.frames);

    // Saving a portable state file mid-sweep and resuming in a fresh console
    // reproduces the remaining filtered PCM frames bit-for-bit.
    let mut first = start(&program);
    let prefix = record(&mut first, [mid]);
    let mut scratch = Scratch::new(first.machine().scalars());
    let (size, entries) = first.dc_file_requirements(&mut scratch).unwrap();
    let mut image = vec![0; size];
    let len = first.dc_save_file(&mut image, &mut scratch).unwrap();
    image.truncate(len);

    let mut second = start(&program);
    let mut directory = Directory::new(entries);
    second
        .dc_load_file(&image, &mut scratch, &mut directory)
        .unwrap();
    let mut tail = Vec::new();
    let mut recovery = second.slot();
    let mut sink = TailPcm {
        expected: second.dc_audio_position(),
        frames: &mut tail,
    };
    let target = Time::dc(end * CORE);
    let outcome = second.run_dc_with_output(&mut Play, target, &mut recovery, &mut sink);
    assert_eq!(outcome, RunOutcome::Reached(target));

    let mut combined = prefix.frames;
    combined.extend(tail);
    assert_eq!(combined, whole.frames);
}

struct TailPcm<'a> {
    expected: u64,
    frames: &'a mut Vec<[i16; 2]>,
}

impl FrameSink for TailPcm<'_> {
    fn span(&mut self, _: Span, _: &[PixelCode]) {}

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        assert_eq!(batch.first, self.expected);
        self.expected += batch.frames.len() as u64;
        self.frames.extend(batch.frames);
    }
}

/// Keeps the places of the pixels.
struct Lines<'a>(&'a mut Vec<(u64, u64, usize)>);

impl FrameSink for Lines<'_> {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.0.push((span.start, span.period, codes.len()));
    }
}
