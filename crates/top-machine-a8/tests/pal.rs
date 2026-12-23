// SPDX-License-Identifier: MPL-2.0
//! PAL profile witnesses with a project-authored reset program: field length
//! and geometry, the GTIA PAL register, VCOUNT and continuation. NTSC runs
//! beside it where the two differ.

use core::num::NonZeroU64;

use top_bus::av::{
    FieldWriter, FrameSink, PcmBatch, PixelCode, Retain, SourceId, SourceLine, SourceSpan, Span,
    VideoStandard as RasterStandard,
};
use top_core::{Play, RunOutcome, System};
use top_machine_a8::{A8, A8Ext, BoardProfile, Config, Model, RomImages, VideoStandard};
use top_time::Time;

const LINE: u64 = 114 * 90;
/// The first (248,0) cut is at the same tick in both standards.
const FIRST_CUT: u64 = 248 * LINE;
const PAL_FIELD: u64 = 3_201_120;
const NTSC_FIELD: u64 = 2_688_120;
const VSYNC: u32 = 1 << 19;

struct Standard {
    video: VideoStandard,
    raster: RasterStandard,
    hz: u64,
    field: u64,
    lines: u16,
    sync: core::ops::Range<u16>,
    pal_register: u8,
    /// VCOUNT on the last line before, during and after its final increment.
    last_vcount: [u8; 3],
}

const STANDARDS: [Standard; 2] = [
    Standard {
        video: VideoStandard::Ntsc,
        raster: RasterStandard::Ntsc,
        hz: 161_079_525,
        field: NTSC_FIELD,
        lines: 262,
        sync: 251..254,
        pal_register: 0x0f,
        last_vcount: [0x82, 0x83, 0],
    },
    Standard {
        video: VideoStandard::Pal,
        raster: RasterStandard::Pal,
        hz: 159_610_272,
        field: PAL_FIELD,
        lines: 312,
        sync: 275..278,
        pal_register: 0x01,
        last_vcount: [0x9b, 0x9c, 0],
    },
];

/// Store the GTIA PAL register, then give every scan line a background colour
/// derived from VCOUNT.
fn program() -> RomImages {
    let code = [
        0x78, // SEI
        0xad, 0x14, 0xd0, // LDA $D014
        0x85, 0x80, // STA $80
        0xad, 0x0b, 0xd4, // $D806: LDA VCOUNT
        0x0a, // ASL
        0x8d, 0x0a, 0xd4, // STA WSYNC
        0x8d, 0x1a, 0xd0, // STA COLBK
        0x4c, 0x06, 0xd8, // JMP $D806
    ];
    let mut os = vec![0xea; 0x4000];
    os[0x1800..0x1800 + code.len()].copy_from_slice(&code);
    os[0x3ffc..0x3ffe].copy_from_slice(&0xd800_u16.to_le_bytes());
    RomImages {
        os: Some(os.into()),
        ..RomImages::default()
    }
}

fn system(instance: u64, standard: VideoStandard) -> System<A8> {
    let mut config = Config {
        profile: BoardProfile::new(Model::Xegs, standard, None).unwrap(),
        ..Config::default()
    };
    config.power.profile = top_state::file::FillProfile::Zeros;
    A8::power_on(config, program(), NonZeroU64::new(instance).unwrap()).unwrap()
}

fn run(machine: &mut System<A8>, tick: u64, output: &mut impl FrameSink) {
    let mut recovery = machine.slot();
    let time = Time::md(tick);
    assert!(
        matches!(machine.run_a8_with_output(&mut Play, time, &mut recovery, output), RunOutcome::Reached(cut) if cut == time)
    );
}

fn peek(machine: &System<A8>, address: u16) -> u8 {
    machine.machine().peek(machine.cut().edge, address).value
}

#[test]
fn a_field_has_the_line_count_and_length_of_its_standard() {
    for standard in STANDARDS {
        assert_eq!(standard.video.ticks_per_second(), standard.hz);
        assert_eq!(standard.video.field_ticks(), standard.field);
        assert_eq!(u64::from(standard.lines) * LINE, standard.field);

        let mut machine = system(1, standard.video);
        let first = machine.a8_field_target().unwrap();
        assert_eq!(first.target, Time::md(FIRST_CUT));
        run(&mut machine, FIRST_CUT, &mut ());

        let target = machine.a8_field_target().unwrap();
        assert_eq!(target.target, Time::md(FIRST_CUT + standard.field));
        let mut lines = vec![SourceLine::default(); 320];
        let mut spans = vec![SourceSpan::default(); 1024];
        let mut codes = vec![PixelCode(0); 320 * 228];
        let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        run(&mut machine, target.target.edge, &mut writer);
        let field = machine.a8_finish_field(target, writer).unwrap();

        assert!(field.info.complete && field.info.aligned);
        assert_eq!(field.info.standard, standard.raster);
        assert_eq!(field.info.end - field.info.start, standard.field);
        assert_eq!(field.source, SourceId::A8Gtia);
        assert_eq!(field.lines.len(), usize::from(standard.lines));
        let rasters = (248..standard.lines).chain(0..248);
        let mut origin = FIRST_CUT;
        for (line, raster) in field.lines.iter().zip(rasters) {
            assert_eq!(line.raster, raster);
            assert_eq!(line.origin, origin);
            assert_eq!(line.span_count, 1);
            let span = field.spans[line.first_span as usize];
            assert_eq!(span.count, 228);
            // Colour clock 100 is inside the picture on visible lines.
            let word = field.codes[span.first as usize + 100];
            assert_eq!(word.0 & VSYNC != 0, standard.sync.contains(&raster));
            assert_eq!(
                word.0 & PixelCode::SOURCE_BLANK != 0,
                !(8..248).contains(&raster)
            );
            origin += LINE;
        }
    }
}

#[test]
fn the_gtia_pal_register_follows_the_profile() {
    for standard in STANDARDS {
        let mut machine = system(1, standard.video);
        // Reset and the three instructions take far less than one line.
        run(&mut machine, LINE, &mut ());
        for address in [0x0080, 0xd014, 0xd034] {
            assert_eq!(peek(&machine, address), standard.pal_register);
        }
    }
}

#[test]
fn vcount_covers_every_line_and_wraps_one_cycle_after_the_last_increment() {
    for standard in STANDARDS {
        let mut machine = system(1, standard.video);
        let vcount = |machine: &mut System<A8>, line: u16, cycle: u8| {
            let tick = (u64::from(line) * 114 + u64::from(cycle)) * 90;
            run(machine, tick, &mut ());
            let beam = machine.machine().beam();
            assert_eq!(
                (beam.line, beam.cycle),
                (line % standard.lines, cycle),
                "tick {tick}"
            );
            peek(machine, 0xd40b)
        };
        for line in 0..standard.lines {
            assert_eq!(u16::from(vcount(&mut machine, line, 0)), line >> 1);
        }
        let last = standard.lines - 1;
        let [before, final_increment, wrapped] = standard.last_vcount;
        assert_eq!(vcount(&mut machine, last, 110), before);
        assert_eq!(vcount(&mut machine, last, 111), final_increment);
        assert_eq!(vcount(&mut machine, last, 112), wrapped);
        assert_eq!(vcount(&mut machine, last, 113), wrapped);
        assert_eq!(vcount(&mut machine, standard.lines, 0), 0);
        assert_eq!(vcount(&mut machine, standard.lines + 2, 0), 1);
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Capture {
    raster: Vec<(u16, u64, u64, PixelCode)>,
    pcm: Vec<(u64, [i16; 2])>,
}

impl FrameSink for Capture {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.raster_span(span.start, span, codes);
    }

    fn raster_span(&mut self, origin: u64, span: Span, codes: &[PixelCode]) {
        self.raster
            .extend(codes.iter().enumerate().map(|(index, code)| {
                (
                    span.raster,
                    origin,
                    span.start + index as u64 * span.period,
                    *code,
                )
            }));
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.pcm.extend(
            batch
                .frames
                .iter()
                .enumerate()
                .map(|(index, frame)| (batch.first + index as u64, *frame)),
        );
    }
}

impl Retain for Capture {
    type Mark = (usize, usize);

    fn mark(&self) -> Self::Mark {
        (self.raster.len(), self.pcm.len())
    }

    fn resume(&mut self, (video, audio): Self::Mark) {
        self.raster.truncate(video);
        self.pcm.truncate(audio);
    }
}

#[test]
fn continuous_split_and_restored_pal_runs_agree_across_the_wrap() {
    const END: u64 = PAL_FIELD + 10 * LINE;
    let mut straight = system(1, VideoStandard::Pal);
    let mut split = system(2, VideoStandard::Pal);
    let mut output = Capture::default();
    let mut split_output = Capture::default();
    run(&mut straight, END, &mut output);

    // The field cut, a vertical sync line, then half a colour clock short of
    // the wrap from line 311.
    for tick in [
        1,
        FIRST_CUT - 1,
        FIRST_CUT,
        FIRST_CUT + 23,
        275 * LINE + 46,
        PAL_FIELD - 90,
        PAL_FIELD - 68,
    ] {
        run(&mut split, tick, &mut split_output);
    }
    let prefix = split_output.mark();
    let mut checkpoint = split.slot();
    split.save(&mut checkpoint).unwrap();
    run(&mut split, END, &mut split_output);
    assert_eq!(output, split_output);
    split.load(&mut checkpoint).unwrap();
    split_output.resume(prefix);

    for tick in [PAL_FIELD - 45, PAL_FIELD - 1, PAL_FIELD, PAL_FIELD + 1, END] {
        run(&mut split, tick, &mut split_output);
    }
    assert!(output.raster.iter().any(|&(raster, ..)| raster == 311));
    assert_eq!(output, split_output);
    let (mut scratch, mut cache) = straight.hash_tools();
    let hash = straight.state_hash(&mut scratch, &mut cache).unwrap();
    let (mut scratch, mut cache) = split.hash_tools();
    assert_eq!(split.state_hash(&mut scratch, &mut cache), Ok(hash));
}
