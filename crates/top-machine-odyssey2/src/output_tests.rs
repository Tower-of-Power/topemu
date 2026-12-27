// SPDX-License-Identifier: MPL-2.0
//! Picture and sound of small programs of our own.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::av::{SourceLine, SourceSpan};
use top_core::{Play, RunOutcome};
use top_i8244::CHARACTER_ROM_LEN;
use top_state::{StateHash, file::Directory};

use super::*;
use crate::{CharacterRom, Model, Odyssey2Ext};

const MODELS: [Model; 3] = [Model::Odyssey2, Model::VideopacG7000, Model::PhilipsC52];

/// Room for one field: the boundary line is there twice, and up to 19 codes
/// of it belong to the next field.
struct Capture {
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
}

impl Capture {
    fn new() -> Self {
        Self {
            lines: vec![SourceLine::default(); 314],
            spans: vec![SourceSpan::default(); 314],
            codes: vec![PixelCode(0); 313 * LINE_CODES + 20],
        }
    }

    fn writer(&mut self) -> FieldWriter<'_> {
        FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes)
    }
}

struct Both<'a, 'b> {
    video: &'a mut FieldWriter<'b>,
    pcm: &'a mut Vec<i16>,
}

impl FrameSink for Both<'_, '_> {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.video.span(span, codes);
    }

    fn raster_span(&mut self, origin: u64, span: Span, codes: &[PixelCode]) {
        self.video.raster_span(origin, span, codes);
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        assert_eq!(batch.first, self.pcm.len() as u64, "a gap in the sound");
        for [left, right] in batch.frames {
            assert_eq!(left, right);
            self.pcm.push(*left);
        }
    }
}

/// Sound only.
struct Pcm<'a>(&'a mut Vec<i16>);

impl FrameSink for Pcm<'_> {
    fn wants_pixels(&self) -> bool {
        false
    }

    fn span(&mut self, _: Span, _: &[PixelCode]) {
        panic!("a picture nobody asked for");
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.first, self.0.len() as u64, "a gap in the sound");
        self.0.extend(batch.frames.iter().map(|frame| frame[0]));
    }
}

/// Video chip selected, background red, then `shift` in every byte of the
/// shift register and `control` in the sound register. The main loop counts
/// into the background colour when `stripes` is set.
fn power_on(model: Model, shift: u8, control: u8, stripes: bool) -> System<Odyssey2> {
    let mut program = vec![0x23, 0xb7, 0x39, 0xb8, 0xa3, 0x23, 0x20, 0x90, 0x23, shift];
    for address in 0xa7..=0xa9 {
        program.extend([0xb8, address, 0x90]);
    }
    program.extend([0xb8, 0xaa, 0x23, control, 0x90, 0xb8, 0xa3]);
    let end = u8::try_from(program.len()).unwrap();
    if stripes {
        program.extend([0x17, 0x90]); // INC A; MOVX @R0,A
    }
    program.extend([0x04, end]);
    let mut firmware = Box::new([0; 1024]);
    firmware[..program.len()].copy_from_slice(&program);
    let characters = CharacterRom([0; CHARACTER_ROM_LEN]);
    Odyssey2::power_on(model, firmware, characters, None, NonZeroU64::MIN).unwrap()
}

fn run(system: &mut System<Odyssey2>, tick: u64, sink: &mut impl FrameSink) {
    let mut recovery = system.slot();
    let outcome =
        system.run_odyssey2_with_output(&mut Play, Time::odyssey2(tick), &mut recovery, sink);
    assert!(matches!(outcome, RunOutcome::Reached(at) if at.edge >= tick));
}

fn hash(system: &mut System<Odyssey2>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

#[test]
fn every_field_after_power_on_is_whole() {
    let red = SourceId::I8244.pixel_tag() | 1;
    let blank = SourceId::I8244.pixel_tag() | PixelCode::SOURCE_BLANK;
    for model in MODELS {
        let mut system = power_on(model, 0, 0, false);
        let grid = system.machine().timebase();
        let width = usize::from(video_model(ConsoleModel::Base(model)).half_dots());
        let mut end = 0;
        // Five fields see every phase of the field against a machine cycle.
        for index in 0..6 {
            let target = system.odyssey2_field_target().unwrap();
            let mut capture = Capture::new();
            let mut writer = capture.writer();
            run(&mut system, target.target.edge, &mut writer);
            let field = system.odyssey2_finish_field(target, writer).unwrap();
            assert_eq!(field.source, SourceId::I8244);
            assert_eq!((field.info.index, field.info.start), (index, end));
            end = field.info.end;
            assert_eq!(field.info.complete, index != 0);
            assert_eq!(field.info.aligned, index != 0);
            // No half dot is lost or doubled between two fields.
            assert_eq!(
                field.codes.len() as u64,
                (field.info.end - field.info.start) / grid.half_dot()
            );
            if index == 0 {
                let cut = field.info.start_cut.unwrap();
                assert_eq!((cut.raster, cut.offset), (0, grid.half_dot()));
                assert_eq!(cut.line_ticks, grid.line());
                continue;
            }
            assert_eq!(field.info.start_cut, None);
            for line in field.lines {
                let span = field.spans[line.first_span as usize];
                let first = usize::try_from(span.start / grid.half_dot()).unwrap();
                let codes = &field.codes[span.first as usize..][..usize::from(span.count)];
                if line.raster != 243 {
                    assert_eq!((first, codes.len()), (0, width));
                }
                for (at, code) in (first..).zip(codes) {
                    let lit = line.raster <= 242 && at < 366;
                    assert_eq!(code.0, if lit { red } else { blank });
                }
            }
        }
    }
}

#[test]
fn a_half_dot_changes_at_the_tick_the_line_origin_gives() {
    // Port 1 selects the video chip; A = background red; MOVX. The first
    // half dot after the strobe is position 190 of line 0 (`tests`).
    let mut system = power_on(Model::Odyssey2, 0, 0, false);
    let mut capture = Capture::new();
    let mut writer = capture.writer();
    let target = system.odyssey2_field_target().unwrap();
    run(&mut system, target.target.edge, &mut writer);
    let field = system.odyssey2_finish_field(target, writer).unwrap();
    // The first code of the machine is position 1.
    let at = field.codes.iter().position(|code| code.0 & 15 == 1);
    assert_eq!(at, Some(189));
    // Line 1 starts 455 half dots after a position 0 that power-on skipped.
    assert_eq!((field.lines[1].raster, field.lines[1].origin), (1, 454 * 3));
}

#[test]
fn a_steady_level_has_the_height_and_the_start_of_the_chip_output() {
    for model in MODELS {
        let mut system = power_on(model, 0xff, 0xaf, false);
        let grid = system.machine().timebase();
        let mut pcm = Vec::new();
        run(&mut system, grid.field(), &mut Pcm(&mut pcm));
        let first = pcm.iter().position(|level| *level != 0).unwrap();
        // The bit leaves the register at the start of a horizontal blank.
        // Work in parts of a tick, as the exact rate asks.
        let (rate, parts) = grid.rate();
        let edge = |index: usize| index as u64 * rate / 48_000;
        let (from, to) = (edge(first - 1), edge(first));
        let means: Vec<_> = (0..64)
            .map(|line| (line * grid.line() + 365 * grid.half_dot()) * parts)
            .filter(|rise| (from..to).contains(rise))
            .map(|rise| i16::try_from((to - rise) * 15_360 / (to - from)).unwrap())
            .collect();
        assert_eq!(means, [pcm[first]]);
        assert!(pcm[first + 1..].iter().all(|level| *level == 15_360));
    }
}

#[test]
fn a_square_wave_has_its_period() {
    // Alternating bits at one shift every 4 lines: 8 lines per period.
    let mut system = power_on(Model::Odyssey2, 0xaa, 0xaf, false);
    let grid = system.machine().timebase();
    let mut pcm = Vec::new();
    run(&mut system, 60 * grid.field(), &mut Pcm(&mut pcm));
    let rises = pcm
        .windows(2)
        .filter(|pair| pair[0] < 7_680 && pair[1] >= 7_680)
        .count() as u64;
    let periods = 60 * 263 / 8;
    assert!(rises.abs_diff(periods) <= 2, "{rises} of {periods}");
}

#[test]
fn output_does_not_depend_on_the_cuts() {
    for model in [Model::Odyssey2, Model::VideopacG7000] {
        // Noise at the fast rate, and a colour that changes all the time.
        let start = || power_on(model, 0x35, 0xb9, true);
        let mut system = start();
        let grid = system.machine().timebase();
        let mut skipped = Vec::new();
        let first = system.odyssey2_field_target().unwrap().target.edge;
        let play = |cuts: &mut dyn Iterator<Item = u64>| {
            let mut system = start();
            let mut pcm = Vec::new();
            run(&mut system, first, &mut Pcm(&mut pcm));
            let field = system.odyssey2_field_target().unwrap();
            let end = field.target.edge;
            let mut capture = Capture::new();
            let mut writer = capture.writer();
            for cut in cuts.take_while(|cut| *cut < end).chain([end]) {
                let mut both = Both {
                    video: &mut writer,
                    pcm: &mut pcm,
                };
                run(&mut system, cut, &mut both);
            }
            let field = system.odyssey2_finish_field(field, writer).unwrap();
            assert!(field.info.complete);
            let spans = field.spans.to_vec();
            let codes = field.codes.to_vec();
            (spans, codes, pcm, hash(&mut system))
        };
        let whole = play(&mut core::iter::empty());
        // Every machine cycle for ten lines, then a step that shares no
        // factor with one. A sample lasts about seven cycles on NTSC.
        let cycle = grid.machine_cycle();
        let dense = (0..10 * grid.line() / cycle).map(|step| first + step * cycle);
        let sparse = (0..).map(|step| first + 10 * grid.line() + step * 9_973);
        assert_eq!(play(&mut dense.chain(sparse)), whole);

        // The sink does not change the machine.
        run(&mut system, first, &mut Pcm(&mut skipped));
        let end = system.odyssey2_field_target().unwrap().target;
        let mut recovery = system.slot();
        system.run_until(&mut Play, end, &mut recovery);
        assert_eq!(hash(&mut system), whole.3);
    }
}

#[test]
fn a_file_saved_inside_a_sample_continues_with_the_same_sound() {
    let mut system = power_on(Model::Odyssey2, 0x35, 0xb9, true);
    let grid = system.machine().timebase();
    let end = 40 * grid.line();
    let mut whole = Vec::new();
    run(&mut system, end, &mut Pcm(&mut whole));
    let mut inside = 0;
    for step in 0..24 {
        let cut =
            25 * grid.line().next_multiple_of(grid.machine_cycle()) + step * grid.machine_cycle();
        let mut system = power_on(Model::Odyssey2, 0x35, 0xb9, true);
        let mut pcm = Vec::new();
        run(&mut system, cut, &mut Pcm(&mut pcm));
        inside += usize::from(system.machine().console.mixer.partial_area() != 0);
        let mut scratch = system.state_scratch();
        let (bytes, entries) = system.odyssey2_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let length = system.odyssey2_save_file(&mut file, &mut scratch).unwrap();

        let mut fresh = power_on(Model::Odyssey2, 0x35, 0xb9, true);
        fresh
            .odyssey2_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
            .unwrap();
        run(&mut fresh, end, &mut Pcm(&mut pcm));
        assert_eq!(pcm, whole, "saved at {cut}");
    }
    assert!(inside > 0, "no cut fell inside a sounding sample");
}

#[test]
fn a_field_target_from_another_cut_is_refused() {
    let mut system = power_on(Model::Odyssey2, 0, 0, false);
    let target = system.odyssey2_field_target().unwrap();
    run(&mut system, 600, &mut ());
    let mut capture = Capture::new();
    assert!(
        system
            .odyssey2_finish_field(target, capture.writer())
            .is_none()
    );
}

#[test]
fn videopac_plus_fields_cover_each_half_dot_between_unaligned_cuts() {
    use crate::{PlusModel, ef934x};

    for model in [PlusModel::VideopacG7400, PlusModel::Jopac] {
        let mut system = Odyssey2::power_on_plus(
            model,
            Box::new([0; 1024]),
            CharacterRom([0; 512]),
            ef934x::CharacterRom::EMPTY,
            None,
            NonZeroU64::MIN,
        )
        .unwrap();
        let grid = system.machine().timebase();
        let mut count = 0;
        for index in 0..4 {
            let target = system.odyssey2_field_target().unwrap();
            let mut capture = Capture::new();
            let mut writer = capture.writer();
            run(&mut system, target.target.edge, &mut writer);
            let field = system.odyssey2_finish_field(target, writer).unwrap();
            assert_eq!(field.info.complete, index > 0);
            assert_eq!(field.info.index, index);
            count += field.codes.len() as u64;
            assert_eq!(count, field.info.end.div_ceil(grid.half_dot()));
        }
    }
}
