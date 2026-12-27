// SPDX-License-Identifier: MPL-2.0
//! Picture and sound of programs assembled here by hand.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::av::{SourceLine, SourceSpan};
use top_core::{Play, RunOutcome};
use top_state::file::Directory;

use super::*;
use crate::{BoardProfile, Firmware, FirmwareImage, IntellivisionExt, Model, VideoStandard};

const PROFILE: BoardProfile = BoardProfile {
    model: Model::MasterComponent,
    video: VideoStandard::Ntsc,
    voice: false,
    ecs: false,
};
/// Every row of every card.
const CARD: u8 = 0x5a;
const FIELD_LINES: usize = super::FIELD_LINES as usize;

/// The handler sets border colour 5, stack colour 2 and both delay registers
/// every frame and, when asked, turns the picture on. The main program plays a tone of period 254
/// at full level on channel A.
fn power_on(picture: bool) -> System<Intellivision> {
    delayed(picture, 0)
}

fn delayed(picture: bool, delay: u16) -> System<Intellivision> {
    build(PROFILE, picture, delay, 254)
}

fn build(
    profile: BoardProfile,
    picture: bool,
    delay: u16,
    tone_period: u16,
) -> System<Intellivision> {
    let strobe = if picture { 0x0020 } else { 0x0200 };
    let handler: &[u16] = &[
        0x02b8, 0x0005, // $1004: MVII #5, R0
        0x0240, 0x002c, // MVO R0, $002C: border colour
        0x02b8, 0x0002, // MVII #2, R0
        0x0240, 0x0028, // MVO R0, $0028: colour stack entry 0
        0x02b8, delay, // MVII #delay, R0
        0x0240, 0x0030, // MVO R0, $0030: horizontal delay
        0x0240, 0x0031, // MVO R0, $0031: vertical delay
        0x0240, strobe, // MVO R0: the display enable strobe, or RAM
        0x02b7, // PULR R7
    ];
    let main: &[u16] = &[
        0x02be,
        0x0300, // $1020: MVII #$0300, R6
        0x02b8,
        tone_period, // MVII #tone_period, R0
        0x0240,
        0x01f0, // MVO R0, $01F0: tone period
        0x02b8,
        0x003e, // MVII #$3E, R0
        0x0240,
        0x01f8, // MVO R0, $01F8: tone A only
        0x02b8,
        0x000f, // MVII #15, R0
        0x0240,
        0x01fb, // MVO R0, $01FB: level of channel A
        0x0002, // EIS
        0x0220,
        0x0001, // B: branch to itself
    ];
    let mut executive = vec![0; 4096];
    // $1000: B $1020.
    for (at, code) in [(0, [0x0200, 0x001e].as_slice()), (4, handler), (0x20, main)] {
        executive[at..at + code.len()].copy_from_slice(code);
    }
    let firmware = Firmware {
        executive: executive.into_boxed_slice(),
        grom: vec![CARD; 2048].into_boxed_slice(),
        extension: None,
        ecs_rom: None,
    };
    Intellivision::power_on(profile, firmware, None, NonZeroU64::MIN).unwrap()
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
    codes: Box<[PixelCode]>,
}

impl Picture {
    fn line(&self, index: usize) -> &[PixelCode] {
        &self.codes[index * LINE_CODES..][..LINE_CODES]
    }
}

/// Runs to the end of the field in steps of about `step` ticks.
fn field(system: &mut System<Intellivision>, step: u64, pcm: &mut Vec<(u64, [i16; 2])>) -> Picture {
    let mut lines = vec![SourceLine::default(); FIELD_LINES];
    let mut spans = vec![SourceSpan::default(); FIELD_LINES];
    let mut codes = vec![PixelCode(0); FIELD_LINES * LINE_CODES];
    let mut video = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    let mut recovery = system.slot();
    let field = system.intv_field_target().unwrap();
    let pixel_ticks = system.machine().board().profile().video.ticks_per_crystal();
    while system.cut() != field.target {
        let to = Time {
            edge: (system.cut().edge + step).min(field.target.edge),
            ..field.target
        };
        let mut sink = Sink {
            video: &mut video,
            pcm,
        };
        let outcome = system.run_intv_with_output(&mut Play, to, &mut recovery, &mut sink);
        assert!(matches!(outcome, RunOutcome::Reached(at) if at == system.cut()));
    }
    let captured = system.intv_finish_field(field, video).unwrap();
    assert_eq!(captured.source, SourceId::Stic);
    for line in captured.lines {
        let span = captured.spans[line.first_span as usize];
        assert_eq!((span.start, span.period), (0, pixel_ticks));
        assert_eq!((line.span_count, usize::from(span.count)), (1, LINE_CODES));
    }
    let first = captured
        .lines
        .first()
        .map_or(0, |line| line.first_span as usize * LINE_CODES);
    Picture {
        info: captured.info,
        lines: captured.lines.to_vec(),
        codes: captured.codes[first..].into(),
    }
}

fn code(colour: u32) -> PixelCode {
    PixelCode(SourceId::Stic.pixel_tag() | colour)
}

const WHOLE: u64 = u64::MAX / 2;

/// Synthetic files tagged with the published identities at the machine
/// boundary. Hashing real inputs belongs to the host.
fn model_executive(colour: u16, combined: bool) -> Vec<u8> {
    let program = [
        0x02b8, colour, 0x0240, 0x002c, // MVII #colour, R0 / MVO R0, $2C
        0x0001, 0x02bc, 0x00, 0x04,   // SDBD / MVII #$0400, R4
        0x02a1, // MVI@ R4, R1
        0x0001, 0x02bc, 0xff, 0x04,   // SDBD / MVII #$04FF, R4
        0x02a2, // MVI@ R4, R2
        0x02a3, // MVI@ R4, R3 ($0500)
        0x0001, 0x02bc, 0x00, 0x30,   // SDBD / MVII #$3000, R4
        0x02a5, // MVI@ R4, R5 (GROM)
        0x0220, 0x0001, // B to itself
    ];
    let mut words = vec![0; 4096];
    words[..program.len()].copy_from_slice(&program);
    if combined {
        let mut extension = [0; 256];
        extension[0] = 0x155;
        extension[255] = 0x2aa;
        extension
            .into_iter()
            .chain(words)
            .flat_map(u16::to_le_bytes)
            .collect()
    } else {
        words.into_iter().flat_map(u16::to_be_bytes).collect()
    }
}

#[test]
fn cp1610_boots_each_executive_with_its_own_border_and_extension_map() {
    let master = model_executive(2, false);
    let sears = model_executive(5, false);
    let second = model_executive(7, true);
    let images = [
        FirmwareImage {
            sha1: "834339de056d42a35571cae7fd5b04d1344001e9",
            bytes: &sears,
        },
        FirmwareImage {
            sha1: "fb821a643b7714ed4c812553cd3f668766fd44ab",
            bytes: &second,
        },
        FirmwareImage {
            sha1: "5a65b922b562cb1f57dab51b73151283f0e20c7a",
            bytes: &master,
        },
        FirmwareImage {
            sha1: "f9608bb4ad1cfe3640d02844c7ad8e0bcd974917",
            bytes: &[CARD; 2048],
        },
    ];
    for (model, colour, extension) in [
        (Model::MasterComponent, 2, [0xffff; 2]),
        (Model::Sears, 5, [0xffff; 2]),
        (Model::IntellivisionII, 7, [0x155, 0x2aa]),
    ] {
        let profile = BoardProfile { model, ..PROFILE };
        let firmware = Firmware::from_images(profile, &images).unwrap();
        let mut system = Intellivision::power_on(profile, firmware, None, NonZeroU64::MIN).unwrap();
        let mut pcm = Vec::new();
        field(&mut system, WHOLE, &mut pcm);
        let picture = field(&mut system, WHOLE, &mut pcm);
        let r = system.machine().cpu().registers().r;
        assert_eq!([r[1], r[2]], extension, "{model:?}");
        assert_eq!((r[3], r[5]), (0xffff, u16::from(CARD)));
        assert_eq!(picture.lines.len(), 240);
        let border = code(BORDER | colour);
        assert_eq!(picture.line(0), &[border; 189]);
        let active = picture.line(24);
        assert_eq!(&active[..13], &[border; 13]);
        assert_eq!(&active[13..172], &[code(colour); 159]);
        assert_eq!(&active[172..], &[border; 17]);
    }
}

#[test]
fn a_known_picture_has_its_pixels_and_its_border() {
    let mut system = power_on(true);
    let mut pcm = Vec::new();
    // Power-on opens a field that ends with the border below the picture.
    let first = field(&mut system, WHOLE, &mut pcm);
    assert_eq!((first.info.index, first.lines.len()), (0, 24));
    assert!(!first.info.aligned && !first.info.complete);
    assert_eq!(first.info.start_cut.unwrap().raster, 238);

    let picture = field(&mut system, WHOLE, &mut pcm);
    assert!(picture.info.aligned && picture.info.complete);
    assert_eq!(picture.info.start, 24 * 57 * 180);
    assert_eq!(picture.info.end - picture.info.start, 2_688_120);
    let border = code(BORDER | 5);
    for index in 0..FIELD_LINES {
        let line = &picture.lines[index];
        assert_eq!(usize::from(line.raster), index + 22);
        assert_eq!(
            line.origin,
            picture.info.start + u64::from(line.raster) * 57 * 180
        );
        for (x, pixel) in picture.line(index).iter().enumerate() {
            let displayed = (24..216).contains(&index) && (13..172).contains(&x);
            let expected = if !displayed {
                border
            } else if CARD >> (7 - (x - 13) % 8) & 1 == 1 {
                code(0)
            } else {
                code(2)
            };
            assert_eq!(*pixel, expected, "line {index}, pixel {x}");
        }
    }
}

#[test]
fn a_delayed_picture_still_fills_the_field() {
    for delay in 1..8 {
        let mut system = delayed(true, delay);
        let mut pcm = Vec::new();
        field(&mut system, WHOLE, &mut pcm);
        let picture = field(&mut system, WHOLE, &mut pcm);
        assert!(picture.info.complete, "delay {delay}");
        // The first card moves by a pixel and two lines for every step.
        let delay = usize::from(delay);
        let line = picture.line(24 + 2 * delay);
        for x in 0..8 {
            let set = CARD >> (7 - x) & 1 == 1;
            assert_eq!(line[13 + delay + x], code(if set { 0 } else { 2 }));
        }
    }
}

#[test]
fn a_frame_without_the_strobe_shows_the_border_colour() {
    let mut system = power_on(false);
    let mut pcm = Vec::new();
    field(&mut system, WHOLE, &mut pcm);
    let picture = field(&mut system, WHOLE, &mut pcm);
    assert!(picture.info.complete);
    for index in 0..FIELD_LINES {
        let line = picture.line(index);
        assert_eq!(line[0], code(BORDER | 5));
        let shown = if (24..216).contains(&index) {
            code(5)
        } else {
            code(BORDER | 5)
        };
        assert!(line[13..172].iter().all(|pixel| *pixel == shown));
    }
}

#[test]
fn a_tone_has_its_period_and_level() {
    let mut system = power_on(true);
    let mut pcm = Vec::new();
    for _ in 0..8 {
        field(&mut system, WHOLE, &mut pcm);
    }
    assert!(pcm.iter().zip(0..).all(|(frame, index)| frame.0 == index));
    assert!(pcm.iter().all(|(_, [left, right])| left == right));
    let level = |index: usize| pcm[index].1[0];
    // A third of a full channel, at the gain of the mixer.
    let peak = i16::try_from(32_767 / 3 * 32_767 / 48_000).unwrap();
    assert_eq!(pcm.iter().map(|frame| frame.1[0]).max(), Some(peak));
    let rises: Vec<usize> = (1..pcm.len())
        .filter(|index| level(index - 1) < peak / 2 && level(*index) >= peak / 2)
        .collect();
    // Sixteen times 254 clocks of 90 ticks: 109 frames less a thousandth.
    let periods = rises.len() - 1;
    let ticks = periods as u64 * 16 * 254 * 90;
    let expected = grid_index(ticks);
    let measured = (rises[periods] - rises[0]) as u64;
    assert!(periods > 40);
    assert!(measured.abs_diff(expected) <= 1, "{measured} {expected}");
}

fn grid_index(ticks: u64) -> u64 {
    ticks * 48_000 / VideoStandard::Ntsc.ticks_per_second()
}

#[test]
fn output_does_not_depend_on_where_a_run_is_cut() {
    let capture = |step| {
        let mut system = power_on(true);
        let mut pcm = Vec::new();
        let fields: Vec<Picture> = (0..3).map(|_| field(&mut system, step, &mut pcm)).collect();
        (fields, pcm)
    };
    let whole = capture(WHOLE);
    // One machine cycle, and steps that divide neither a line nor a frame.
    for step in [180, 9_973, 777_777] {
        assert!(capture(step) == whole, "{step}");
    }
}

#[test]
fn a_restored_state_delivers_the_rest_of_the_field() {
    let mut system = power_on(true);
    let mut pcm = Vec::new();
    field(&mut system, WHOLE, &mut pcm);
    let start = system.cut().edge;
    // In the blank lines, in the border, between the start of the picture and
    // the drawing of its first row, in the picture and in the last line.
    for (line, cycle) in [
        (3, 30),
        (30, 30),
        (46, 5),
        (46, 30),
        (100, 30),
        (237, 30),
        (261, 30),
    ] {
        let mut whole = power_on(true);
        pcm.clear();
        field(&mut whole, WHOLE, &mut pcm);
        pcm.clear();
        let expected = field(&mut whole, WHOLE, &mut pcm);

        let mut early = power_on(true);
        let mut recovery = early.slot();
        let cut = Time::md(start + line * VideoStandard::Ntsc.ticks_per_line() + cycle * 180);
        assert!(matches!(
            early.run_until(&mut Play, cut, &mut recovery),
            RunOutcome::Reached(at) if at == cut
        ));
        let mut scratch = early.state_scratch();
        let (bytes, entries) = early.intv_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let length = early.intv_save_file(&mut file, &mut scratch).unwrap();
        let mut fresh = power_on(true);
        let mut directory = Directory::new(entries);
        fresh
            .intv_load_file(&file[..length], &mut scratch, &mut directory)
            .unwrap();

        let mut rest = Vec::new();
        let partial = field(&mut fresh, WHOLE, &mut rest);
        assert!(!partial.info.complete && !partial.info.aligned);
        assert_eq!(partial.info.end, expected.info.end);
        let skipped = FIELD_LINES - partial.lines.len();
        assert!(partial.lines.iter().all(|line| line.origin >= cut.edge));
        for (index, line) in partial.lines.iter().enumerate() {
            assert_eq!(line.raster, expected.lines[skipped + index].raster);
            assert_eq!(partial.line(index), expected.line(skipped + index));
        }
        assert!(!rest.is_empty() && pcm.ends_with(&rest));
    }
}

#[test]
fn pal_picture_and_psg_pitch_scale_against_ntsc() {
    let pal_profile = BoardProfile {
        video: VideoStandard::Pal,
        ..PROFILE
    };
    let mut pal = build(pal_profile, true, 0, 250);
    let mut pal_pcm = Vec::new();
    // Power-on opens a short 24-line field ending at STIC line 24 (field raster 288..312).
    let first = field(&mut pal, WHOLE, &mut pal_pcm);
    assert_eq!(first.info.standard, RasterStandard::Pal);
    assert_eq!((first.info.index, first.lines.len()), (0, 24));
    assert!(!first.info.aligned && !first.info.complete);
    assert_eq!(first.info.start_cut.unwrap().raster, 288);

    let picture = field(&mut pal, WHOLE, &mut pal_pcm);
    assert_eq!(picture.info.standard, RasterStandard::Pal);
    assert!(picture.info.aligned && picture.info.complete);
    assert_eq!(picture.info.start, 24 * 64 * 16);
    assert_eq!(picture.info.end - picture.info.start, 319_488);
    assert_eq!(picture.lines.len(), FIELD_LINES);
    let border = code(BORDER | 5);
    for index in 0..FIELD_LINES {
        let line = &picture.lines[index];
        assert_eq!(usize::from(line.raster), index + 72);
        assert_eq!(
            line.origin,
            picture.info.start + u64::from(line.raster) * 1_024
        );
        for (x, pixel) in picture.line(index).iter().enumerate() {
            let displayed = (24..216).contains(&index) && (13..172).contains(&x);
            let expected = if !displayed {
                border
            } else if CARD >> (7 - (x - 13) % 8) & 1 == 1 {
                code(0)
            } else {
                code(2)
            };
            assert_eq!(*pixel, expected, "PAL line {index}, pixel {x}");
        }
    }

    // Run 6 more PAL fields and 8 NTSC fields with identical tone period P = 250.
    for _ in 0..6 {
        field(&mut pal, WHOLE, &mut pal_pcm);
    }
    let mut ntsc = build(PROFILE, true, 0, 250);
    let mut ntsc_pcm = Vec::new();
    for _ in 0..8 {
        field(&mut ntsc, WHOLE, &mut ntsc_pcm);
    }
    let peak = i16::try_from(32_767 / 3 * 32_767 / 48_000).unwrap();
    let measure = |pcm: &[(u64, [i16; 2])]| -> (u64, u64) {
        assert!(pcm.iter().zip(0..).all(|(frame, index)| frame.0 == index));
        assert_eq!(pcm.iter().map(|frame| frame.1[0]).max(), Some(peak));
        let rises: Vec<usize> = (1..pcm.len())
            .filter(|&i| pcm[i - 1].1[0] < peak / 2 && pcm[i].1[0] >= peak / 2)
            .collect();
        let periods = (rises.len() - 1) as u64;
        let frames = (rises[rises.len() - 1] - rises[0]) as u64;
        (periods, frames)
    };
    let (pal_periods, pal_frames) = measure(&pal_pcm);
    let (ntsc_periods, ntsc_frames) = measure(&ntsc_pcm);
    assert!(pal_periods > 60 && ntsc_periods > 40);
    // PAL P = 250: 4,000,000 / (32 * 250) = 500.000 Hz -> exact 96 PCM frames per period.
    assert!(pal_frames.abs_diff(pal_periods * 96) <= 1);
    // NTSC P = 250: 3,579,545 / (32 * 250) ≈ 447.443 Hz -> ~107.276 PCM frames per period.
    let ntsc_expected =
        ntsc_periods * 16 * 250 * 90 * 48_000 / VideoStandard::Ntsc.ticks_per_second();
    assert!(ntsc_frames.abs_diff(ntsc_expected) <= 1);
    // Pitch ratio (PAL / NTSC) == (ntsc_frames / ntsc_periods) / (pal_frames / pal_periods)
    // == 4,000,000 / 3,579,545 within 0.5%.
    let lhs = u128::from(ntsc_frames) * u128::from(pal_periods) * 3_579_545;
    let rhs = u128::from(pal_frames) * u128::from(ntsc_periods) * 4_000_000;
    assert!(lhs.abs_diff(rhs) * 200 < rhs, "{lhs} vs {rhs}");

    // PAL picture and sound are invariant to run cut granularity.
    let capture = |step| {
        let mut system = build(pal_profile, true, 0, 250);
        let mut pcm = Vec::new();
        let fields: Vec<Picture> = (0..3).map(|_| field(&mut system, step, &mut pcm)).collect();
        (fields, pcm)
    };
    let whole = capture(WHOLE);
    for step in [16_u64, 997, 77_777] {
        assert!(capture(step) == whole, "PAL step {step}");
    }
}
