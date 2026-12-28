// SPDX-License-Identifier: MPL-2.0
//! Picture and sound of programs assembled here by hand.

extern crate alloc;

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::av::{
    FieldWriter, FrameSink, PcmBatch, PixelCode, SourceId, SourceLine, SourceSpan, Span,
    VideoStandard as RasterStandard,
};
use top_coleco::{memory::FIRMWARE_LEN, timing};
use top_core::{Play, RunOutcome, System};
use top_state::{StateHash, xxh64};
use top_time::Time;
use top_vdp::ti::PICTURE_DOTS;

use super::*;

const DOTS: usize = PICTURE_DOTS as usize;
const LINES: usize = timing::ACTIVE_LINES as usize;

/// One 192-line raster and the sound that came with it.
struct Capture {
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
}

impl Capture {
    fn new() -> Self {
        Self {
            lines: vec![SourceLine::default(); LINES],
            spans: vec![SourceSpan::default(); LINES],
            codes: vec![PixelCode(0); LINES * DOTS],
        }
    }

    fn writer(&mut self) -> FieldWriter<'_> {
        FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes)
    }
}

struct Sink<'a, 'b> {
    video: &'a mut FieldWriter<'b>,
    pcm: &'a mut Vec<[i16; 2]>,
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
        assert_eq!(batch.first, self.pcm.len() as u64, "a gap in the sound");
        self.pcm.extend_from_slice(batch.frames);
    }
}

fn power_on(video: VideoStandard, code: &[(usize, &[u8])]) -> System<Coleco> {
    let mut rom = vec![0; FIRMWARE_LEN];
    for (at, code) in code {
        rom[*at..*at + code.len()].copy_from_slice(code);
    }
    let config = Config {
        profile: BoardProfile::new(Model::ColecoVision, video),
        ..Config::default()
    };
    Coleco::power_on(config, Some(rom.into()), Cartridge::Empty, NonZeroU64::MIN).unwrap()
}

fn run(system: &mut System<Coleco>, tick: u64, sink: &mut impl FrameSink) {
    let at = Time::md(tick);
    let mut recovery = system.slot();
    let outcome = system.run_coleco_with_output(&mut Play, at, &mut recovery, sink);
    assert!(matches!(outcome, RunOutcome::Reached(reached) if reached == at));
}

fn hash(system: &mut System<Coleco>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

/// Fills video RAM with the low byte of each address, hides the sprites and
/// shows Graphics I with names at `$1800`, colours at `$2000`, patterns at
/// zero and backdrop 4. Then a 440 Hz tone at full level on channel one.
const PICTURE: [(usize, &[u8]); 2] = [
    (
        0,
        &[
            0x21, 0x50, 0x00, // LD HL,$0050
            0x01, 0xbf, 0x12, // LD BC,$12BF
            0xed, 0xb3, // OTIR
            0xaf, // XOR A
            0x0e, 0x40, // LD C,$40
            0x06, 0x00, // LD B,0
            0xd3, 0xbe, // $0D: OUT ($BE),A
            0x3c, // INC A
            0x10, 0xfb, // DJNZ $0D
            0x0d, // DEC C
            0x20, 0xf8, // JR NZ,$0D
            0xaf, 0xd3, 0xbf, 0x3e, 0x5b, 0xd3, 0xbf, // write at $1B00
            0x3e, 0xd0, 0xd3, 0xbe, // end of the sprite list
            0x3e, 0xc0, 0xd3, 0xbf, 0x3e, 0x81, 0xd3, 0xbf, // register 1 = $C0
            0x3e, 0x8e, 0xd3, 0xff, 0x3e, 0x0f, 0xd3, 0xff, // period 254
            0x3e, 0x90, 0xd3, 0xff, // attenuation 0
            0x76, // HALT
        ],
    ),
    (
        0x50,
        &[
            0x00, 0x80, 0x80, 0x81, 0x06, 0x82, 0x80, 0x83, // registers 0 to 3
            0x00, 0x84, 0x36, 0x85, 0x00, 0x86, 0x04, 0x87, // registers 4 to 7
            0x00, 0x40, // write at $0000
        ],
    ),
];

/// XXH64 of the big-endian codes of the picture, from a separate script that
/// applies the Graphics I rules.
const PICTURE_DIGEST: u64 = 0x650a_9809_4d08_6962;

/// First field after the program has halted, at either field rate.
const SETTLED: u64 = 10;

/// Code of one dot by the Graphics I rules, for the picture above.
fn expected(line: usize, dot: usize) -> u32 {
    let low = |address: usize| address & 0xff;
    let Some(x) = dot.checked_sub(13).filter(|x| *x < 256) else {
        return PixelCode::TI_COMPONENT | 1 << 19 | 4;
    };
    let name = low(0x1800 + line / 8 * 32 + x / 8);
    let pattern = low(name * 8 + line % 8);
    let colours = low(0x2000 + name / 8);
    let index = if pattern >> (7 - x % 8) & 1 == 1 {
        colours >> 4
    } else {
        colours & 15
    };
    PixelCode::TI_COMPONENT | u32::try_from(if index == 0 { 4 } else { index }).unwrap()
}

#[test]
fn a_known_picture_reaches_the_sink_at_both_field_rates() {
    for video in [VideoStandard::Ntsc, VideoStandard::Pal] {
        let mut system = power_on(video, &PICTURE);
        run(&mut system, SETTLED * video.field_ticks(), &mut ());
        let target = system.coleco_field_target().unwrap();
        assert_eq!(target.target, Time::md((SETTLED + 1) * video.field_ticks()));
        let mut capture = Capture::new();
        let mut writer = capture.writer();
        run(&mut system, target.target.edge, &mut writer);
        let field = system.coleco_finish_field(target, writer).unwrap();
        assert_eq!(field.source, SourceId::DiscreteTiVdp);
        assert!(field.info.complete && field.info.aligned);
        assert_eq!(field.info.index, SETTLED);
        assert_eq!(field.lines.len(), LINES);
        assert_eq!(field.codes.len(), LINES * DOTS);
        for (at, code) in field.codes.iter().enumerate() {
            let (line, dot) = (at / DOTS, at % DOTS);
            assert_eq!(code.0, expected(line, dot), "line {line}, dot {dot}");
        }
        let bytes: Vec<u8> = field
            .codes
            .iter()
            .flat_map(|code| code.0.to_be_bytes())
            .collect();
        assert_eq!(xxh64(0, &bytes), PICTURE_DIGEST);
    }
}

#[test]
fn a_tone_has_its_period_and_level() {
    let video = VideoStandard::Ntsc;
    let mut system = power_on(video, &PICTURE);
    let mut capture = Capture::new();
    let mut pcm = Vec::new();
    // Only the sound is kept: the arena is too short for all these fields.
    let mut writer = capture.writer();
    let mut sink = Sink {
        video: &mut writer,
        pcm: &mut pcm,
    };
    run(&mut system, (SETTLED + 60) * video.field_ticks(), &mut sink);

    let first = usize::try_from(SETTLED * video.field_ticks() * 48_000 / timing::TICKS_PER_SECOND)
        .unwrap()
        + 1;
    assert!(pcm[..first / 2].iter().all(|frame| *frame == [0; 2]));
    let tone = &pcm[first..];
    assert!(tone.iter().all(|[left, right]| left == right));
    // One channel at attenuation 0 gets one quarter of full scale.
    let high = 8191;
    assert_eq!(tone.iter().map(|frame| frame[0]).max(), Some(high));
    assert_eq!(tone.iter().map(|frame| frame[0]).min(), Some(0));
    // A half period lasts 16 input clocks for each unit of the register.
    let period = u64::from(timing::PSG_INPUT_TICKS) * 32 * 254;
    let cycles = tone.len() as u64 * timing::TICKS_PER_SECOND / 48_000 / period;
    let rises = tone
        .windows(2)
        .filter(|pair| pair[0][0] < high / 2 && pair[1][0] >= high / 2)
        .count() as u64;
    assert!(
        rises.abs_diff(cycles) <= 1,
        "{rises} rises, {cycles} cycles"
    );
}

#[test]
fn output_does_not_depend_on_the_cuts() {
    let video = VideoStandard::Ntsc;
    let start = SETTLED * video.field_ticks();
    let end = start + video.field_ticks();
    let play = |cuts: &[u64]| {
        let mut system = power_on(video, &PICTURE);
        let mut capture = Capture::new();
        let mut pcm = Vec::new();
        let mut discard = Capture::new();
        let mut writer = discard.writer();
        run(
            &mut system,
            start,
            &mut Sink {
                video: &mut writer,
                pcm: &mut pcm,
            },
        );
        let field = system.coleco_field_target().unwrap();
        let mut writer = capture.writer();
        for cut in cuts.iter().copied().chain([end]) {
            run(
                &mut system,
                cut,
                &mut Sink {
                    video: &mut writer,
                    pcm: &mut pcm,
                },
            );
        }
        let field = system.coleco_finish_field(field, writer).unwrap();
        assert!(field.info.complete);
        let spans: Vec<_> = field.spans.to_vec();
        let codes: Vec<_> = field.codes.to_vec();
        (spans, codes, pcm, hash(&mut system))
    };
    let whole = play(&[]);
    // Off the dot, clock and line grids, and one tick around each of them.
    let mut cuts: Vec<_> = (1..80).map(|step| start + step * 33_347).collect();
    let line = start + 100 * u64::from(timing::LINE_TICKS);
    cuts.extend([line - 1, line, line + 1, line + 30, line + 45, line + 46]);
    cuts.sort_unstable();
    assert_eq!(play(&cuts), whole);

    // The sink does not change the machine.
    let mut silent = power_on(video, &PICTURE);
    let mut recovery = silent.slot();
    silent.run_until(&mut Play, Time::md(end), &mut recovery);
    assert_eq!(hash(&mut silent), whole.3);
}

#[test]
fn a_field_entered_part_way_is_marked_incomplete() {
    let mut system = power_on(VideoStandard::Ntsc, &PICTURE);
    let line = u64::from(timing::LINE_TICKS);
    run(&mut system, 50 * line + 300, &mut ());
    let target = system.coleco_field_target().unwrap();
    let mut capture = Capture::new();
    let mut writer = capture.writer();
    run(&mut system, target.target.edge, &mut writer);
    let field = system.coleco_finish_field(target, writer).unwrap();
    assert!(!field.info.complete && !field.info.aligned);
    let cut = field.info.start_cut.unwrap();
    assert_eq!((cut.raster, cut.offset, cut.line_ticks), (50, 300, line));
    // The first line keeps its physical origin.
    assert_eq!(
        (field.lines[0].raster, field.lines[0].origin),
        (50, 50 * line)
    );
    assert_eq!(field.spans[0].start, 300);
}

#[test]
fn field_standard_and_duration_follow_the_profile() {
    for (video, expected_standard, expected_ticks) in [
        (VideoStandard::Ntsc, RasterStandard::Ntsc, 2_688_120_u64),
        (VideoStandard::Pal, RasterStandard::Pal, 3_211_380_u64),
    ] {
        let mut system = power_on(video, &PICTURE);
        let target = system.coleco_field_target().unwrap();
        assert_eq!(target.target, Time::md(expected_ticks));
        let mut capture = Capture::new();
        let mut writer = capture.writer();
        run(&mut system, target.target.edge, &mut writer);
        let field = system.coleco_finish_field(target, writer).unwrap();
        assert_eq!(field.info.standard, expected_standard);
        assert_eq!(field.info.end - field.info.start, expected_ticks);
        assert!(field.info.complete && field.info.aligned);
    }
}

#[test]
fn a_pal_field_entered_past_line_262_keeps_its_raster_origin() {
    let mut system = power_on(VideoStandard::Pal, &PICTURE);
    let line = u64::from(timing::LINE_TICKS);
    run(&mut system, 290 * line + 300, &mut ());
    let target = system.coleco_field_target().unwrap();
    assert_eq!(target.target, Time::md(313 * line));
    let mut capture = Capture::new();
    let mut writer = capture.writer();
    run(&mut system, target.target.edge, &mut writer);
    let field = system.coleco_finish_field(target, writer).unwrap();
    assert_eq!(field.info.standard, RasterStandard::Pal);
    assert!(!field.info.complete && !field.info.aligned);
    assert!(field.lines.is_empty());
    let cut = field.info.start_cut.unwrap();
    assert_eq!((cut.raster, cut.offset, cut.line_ticks), (290, 300, line));
    assert_eq!(field.info.end, 313 * line);
}

#[test]
fn sgm_guest_mixes_ay_and_console_sound_on_the_same_grid() {
    // Program AY A for a 16 * 128 input-clock period, then read its
    // volume back. The optional PSG tone is one octave lower.
    let play = |expansion, psg, cuts: &[u64]| {
        let mut code = Vec::new();
        for (reg, value) in [(0, 128), (1, 0), (7, 0x3e), (8, 15)] {
            code.extend([0x3e, reg, 0xd3, 0x50, 0x3e, value, 0xd3, 0x51]);
        }
        code.extend([0xdb, 0x52, 0x32, 0x00, 0x70]);
        if psg {
            for byte in [0x80, 0x10, 0x90] {
                code.extend([0x3e, byte, 0xd3, 0xff]);
            }
        }
        code.push(0x76);
        code.resize(FIRMWARE_LEN, 0);
        let config = Config {
            expansion,
            ..Config::default()
        };
        let mut system =
            Coleco::power_on(config, Some(code.into()), Cartridge::Empty, NonZeroU64::MIN).unwrap();
        let mut pcm = Vec::new();
        let mut capture = Capture::new();
        let mut writer = capture.writer();
        let mut sink = Sink {
            video: &mut writer,
            pcm: &mut pcm,
        };
        for &tick in cuts {
            run(&mut system, tick, &mut sink);
        }
        let register = system.machine().board().memory().read_ram(0);
        (register, pcm, hash(&mut system))
    };
    let end = VideoStandard::Ntsc.field_ticks();
    let module = Expansion::SuperGameModule;
    let (absent, quiet, _) = play(Expansion::None, false, &[end]);
    assert_eq!(absent, 0xff);
    assert!(quiet.iter().all(|&frame| frame == [0; 2]));
    let (volume, tone, _) = play(module, false, &[end]);
    assert_eq!(volume, 15);
    assert!(tone.iter().all(|[l, r]| l == r));
    let peak = |pcm: &[[i16; 2]]| pcm.iter().map(|frame| frame[0]).max().unwrap();
    // Four PSG and three AY channels share the available range.
    let high = 4681;
    assert_eq!(peak(&tone), high);
    let rises = tone
        .windows(2)
        .filter(|pair| pair[0][0] < high / 2 && pair[1][0] >= high / 2)
        .count();
    assert!((14..=15).contains(&rises));
    let mixed = play(module, true, &[end]);
    assert_eq!(peak(&mixed.1), 9362);
    assert_eq!(mixed, play(module, true, &[89, 90, 12_345, 78_901, end]));
}
