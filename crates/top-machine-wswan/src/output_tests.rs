// SPDX-License-Identifier: MPL-2.0
//! Picture and sound of a run (ADR-0051, acceptance tests).

extern crate std;

use std::{vec, vec::Vec};

use top_bus::av::{SourceLine, SourceSpan, ends_frame_step};
use top_core::{Play, RunOutcome};
use top_time::Time;
use top_v30mz::Seg;
use top_wswan::system::SystemControl;

use super::*;
use crate::{
    Cartridge, Machine, Mapper, Model, SaveType, WswanExt,
    run_tests::{busy_slot, file, image, load, out, power_on},
};

/// A field and when its rows start.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Picture {
    start: u64,
    origins: Vec<u64>,
    codes: Vec<PixelCode>,
}

/// Collects what a run delivers, over any number of runs.
#[derive(Default)]
struct Sink {
    fields: Vec<Picture>,
    pcm: Vec<[i16; 2]>,
    first: Option<u64>,
    restarts: u32,
}

impl FrameSink for Sink {
    fn span(&mut self, _: Span, _: &[PixelCode]) {
        panic!("every row has an origin");
    }

    fn raster_span(&mut self, origin: u64, span: Span, codes: &[PixelCode]) {
        assert_eq!((span.start, span.period), (origin, 4));
        assert_eq!(codes.len(), 224);
        if span.raster == 0 {
            self.fields.push(Picture {
                start: origin,
                origins: vec![],
                codes: vec![],
            });
        }
        let field = self.fields.last_mut().unwrap();
        assert_eq!(field.origins.len(), usize::from(span.raster));
        field.origins.push(origin);
        field.codes.extend(codes);
    }

    fn field_restart(&mut self, _: u64) {
        self.restarts += 1;
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        let first = *self.first.get_or_insert(batch.first);
        assert_eq!(batch.first, first + self.pcm.len() as u64, "a gap");
        self.pcm.extend(batch.frames);
    }
}

fn run(system: &mut System<Wswan>, tick: u64, sink: &mut Sink) {
    let mut recovery = system.slot();
    let at = Time::ngp(tick);
    let outcome = system.run_wswan_with_output(&mut Play, at, &mut recovery, sink);
    assert_eq!(outcome, RunOutcome::Reached(at));
    assert_eq!(system.cut(), at);
}

/// The next end of a field.
fn run_field(system: &mut System<Wswan>, sink: &mut Sink) -> u64 {
    let mut recovery = system.slot();
    let limit = Time::ngp(system.cut().edge + 1_000 * LINE_TICKS);
    let outcome = system.run_wswan_field(&mut Play, limit, &mut recovery, sink);
    assert_eq!(outcome, RunOutcome::Reached(system.cut()));
    assert_eq!(system.cut(), system.machine().field_start());
    system.cut().edge
}

/// A console that writes ports and halts.
fn halted(model: Model, writes: &[(u8, u8)]) -> System<Wswan> {
    let program = [out(writes), vec![0xFA, 0xF4]].concat();
    let cartridge = Cartridge::new(image(&program), Mapper::Bandai2001, SaveType::None);
    power_on(model, cartridge)
}

#[test]
fn output_is_the_picture_and_sound_of_the_plain_loop() {
    for model in [Model::Aswan, Model::Sphinx, Model::Sphinx2] {
        let mut system = power_on(model, busy_slot());
        let mut sink = Sink::default();
        run(&mut system, 2 * FIELD_TICKS, &mut sink);
        assert_eq!((sink.fields.len(), sink.restarts), (2, 1));

        let mut plain = Machine::new(model, busy_slot(), None);
        let (mut samples, mut fields) = (Vec::<[i16; 2]>::new(), 0);
        while plain.now().edge < 2 * FIELD_TICKS {
            let before = plain.field_start();
            plain.step();
            samples.extend(plain.board.sound.samples());
            plain.board.sound.clear_samples();
            if plain.field_start() != before {
                let picture = plain.board.picture.bytes().chunks_exact(2);
                let codes = picture
                    .map(|word| {
                        PixelCode(0x2600_0000 | u32::from(word[0]) << 8 | u32::from(word[1]))
                    })
                    .collect::<Vec<_>>();
                assert!(sink.fields[fields].codes == codes, "field {fields}");
                fields += 1;
            }
        }
        assert_eq!(fields, 2);
        assert_eq!(sink.first, Some(0));
        let doubled: Vec<_> = samples.iter().flat_map(|&sample| [sample; 2]).collect();
        assert_eq!(sink.pcm, doubled);
        assert!(doubled.iter().any(|&frame| frame != doubled[0]));
        // Two frames of 318 samples, less the open window.
        assert!((1_268..=1_272).contains(&doubled.len()));
        // Something is in the picture.
        let codes = &sink.fields[1].codes;
        assert!(codes.iter().any(|&code| code != codes[0]));
    }
}

/// Stopped anywhere, a run delivers the same fields and sound, and the state
/// does not depend on who listens.
#[test]
fn cuts_do_not_change_the_output() {
    let end = 2 * FIELD_TICKS + 77;
    let mut whole = Sink::default();
    let mut system = power_on(Model::Sphinx, busy_slot());
    run(&mut system, end, &mut whole);
    let last = file(&system);
    for step in [1_013, 9_973, 163_001] {
        let mut sink = Sink::default();
        let mut system = power_on(Model::Sphinx, busy_slot());
        let mut at = 0;
        while at < end {
            at = (at + step).min(end);
            // Every second run goes on in another machine.
            if at / step % 2 == 0 && step > 2_000 {
                let bytes = file(&system);
                system = power_on(Model::Sphinx, busy_slot());
                load(&mut system, &bytes).unwrap();
            }
            assert_eq!(
                system.wswan_audio_position(),
                sink.pcm.len() as u64,
                "at {at}"
            );
            run(&mut system, at, &mut sink);
        }
        assert!(
            sink.fields == whole.fields && sink.pcm == whole.pcm,
            "{step}"
        );
        assert_eq!(file(&system), last);
    }
}

#[test]
fn fields_end_the_run_and_have_every_row() {
    let mut system = power_on(Model::Aswan, busy_slot());
    for index in 0..3 {
        let mut lines = vec![SourceLine::default(); ROWS];
        let mut spans = vec![SourceSpan::default(); ROWS];
        let mut codes = vec![PixelCode(0); ROWS * ROW_DOTS];
        let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        let mut recovery = system.slot();
        let limit = Time::ngp(u64::MAX / 2);
        let cut = system.cut();
        assert!(
            system
                .wswan_finish_field(FieldWriter::new(&mut [], &mut [], &mut []))
                .is_none_or(|field| !field.info.complete)
        );
        let outcome = system.run_wswan_field(&mut Play, limit, &mut recovery, &mut writer);
        let end = 145 * LINE_TICKS + index * FIELD_TICKS;
        assert_eq!(outcome, RunOutcome::Reached(Time::ngp(end)));
        let field = system.wswan_finish_field(writer).unwrap();
        assert!(field.info.complete && field.digest().is_some());
        assert_eq!((field.info.index, field.source), (index, SOURCE));
        assert_eq!((field.info.start, field.info.end), (cut.edge, end));
        // Row 0 is shown in line 1, row 143 in line 144.
        assert_eq!(field.lines[0].origin, end - 144 * LINE_TICKS);
        assert_eq!(field.lines[143].origin, end - LINE_TICKS);
    }
}

/// A run that stops inside the step that ends a field does not lose the end.
#[test]
fn a_field_end_behind_the_cut_still_stops_the_run() {
    // MOV CL, 31; then SHL AX, CL without end.
    let program = [0xB1, 0x1F, 0xD3, 0xE0, 0xEB, 0xFC];
    let cartridge = || Cartridge::new(image(&program), Mapper::Bandai2001, SaveType::None);
    let end = 145 * LINE_TICKS;
    let mut ahead = 0;
    for early in 1..60 {
        let mut system = power_on(Model::Aswan, cartridge());
        let mut sink = Sink::default();
        run(&mut system, end - early, &mut sink);
        ahead += u32::from(system.machine().now().edge >= end);
        assert_eq!(run_field(&mut system, &mut sink), end);
        assert_eq!(sink.fields.len(), 1);
        assert_eq!(system.machine().field_ends().map(|end| end.edge), [0, end]);
    }
    assert!(ahead > 0);
}

#[test]
fn short_frames_and_a_dark_panel() {
    let white = PixelCode(0x2600_0FFF);
    // The darkest shade behind everything, then a frame of 101 lines.
    let dark = [(0x1C, 0xFF), (0x1D, 0xFF), (0x1E, 0xFF), (0x1F, 0xFF)];
    let on = [(0x14, 0x01)];
    let mut system = halted(Model::Aswan, &[&dark[..], &on, &[(0x16, 100)]].concat());
    let mut sink = Sink::default();
    let first = run_field(&mut system, &mut sink);
    assert_eq!(first, 101 * LINE_TICKS);
    assert_eq!(run_field(&mut system, &mut sink), 202 * LINE_TICKS);
    let field = &sink.fields[1];
    assert_eq!(field.start, first + LINE_TICKS);
    assert_eq!(field.origins.len(), ROWS);
    assert!(field.origins.is_sorted());
    let (shown, rest) = field.codes.split_at(100 * ROW_DOTS);
    assert!(shown.iter().all(|&code| code == PixelCode(0x2600_0000)));
    assert!(rest.iter().all(|&code| code == white));

    // A panel that is off, and a last line of 255.
    for writes in [[(0x14, 0x00)], [(0x16, 0xFF)]] {
        let mut system = halted(Model::Aswan, &[&dark[..], &on, &writes].concat());
        let mut sink = Sink::default();
        run_field(&mut system, &mut sink);
        run_field(&mut system, &mut sink);
        assert!(sink.fields[1].codes.iter().all(|&code| code == white));
    }
}

/// A last line of 0 gives a field for each line. The rule of ADR-0063 §12
/// joins them into two frame steps in a nominal field.
#[test]
fn a_field_for_each_line() {
    let mut system = halted(Model::Sphinx, &[(0x16, 0)]);
    let mut sink = Sink::default();
    run_field(&mut system, &mut sink);
    let mut steps = 0;
    for _ in 0..318 {
        let before = system.cut().edge;
        assert_eq!(run_field(&mut system, &mut sink), before + LINE_TICKS);
        let [start, end] = system.machine().field_ends().map(|end| end.edge);
        assert_eq!(start, before);
        steps += u32::from(ends_frame_step(start, end, FIELD_TICKS));
    }
    assert_eq!((sink.fields.len(), steps), (319, 4));
}

/// The power button in the middle of a sound window leaves no gap, and the
/// program is heard again.
#[test]
fn a_power_cycle_keeps_the_sound_grid() {
    for offset in [0, 3, 300, 509, 511, 512] {
        let mut system = power_on(Model::Sphinx, busy_slot());
        let mut sink = Sink::default();
        run(&mut system, 100 * LINE_TICKS + offset, &mut sink);
        system.wswan_reset().unwrap();
        assert_eq!(system.wswan_audio_position(), sink.pcm.len() as u64);
        let off = system.machine().now().edge;
        let heard = sink.pcm.len();
        run(&mut system, off + FIELD_TICKS, &mut sink);
        let frames = sink.pcm.len() - heard;
        assert!((634..=640).contains(&frames), "{frames}");
        assert!(sink.pcm[heard + 4..].iter().any(|&frame| frame != [0; 2]));
        assert_eq!(system.machine().field_ends()[0].edge, off);
    }
}

/// A step of a whole segment of prefixes is longer than the sound unit holds.
#[test]
fn a_very_long_step_delivers_everything() {
    #[derive(Default)]
    struct Seen {
        samples: u64,
        fields: Vec<u64>,
    }

    impl Output for Seen {
        fn field(&mut self, _: u64, end: u64, _: &MemBlock) {
            self.fields.push(end);
        }

        fn sample(&mut self, index: u64, _: [i16; 2]) {
            assert_eq!(index, self.samples);
            self.samples += 1;
        }
    }

    let rom = vec![0x26; 0x1_0000].into_boxed_slice();
    let cartridge = Cartridge::new(rom, Mapper::Bandai2001, SaveType::None);
    let mut machine = Machine::new(Model::Sphinx, cartridge, None);
    machine.cpu.regs.set_seg(Seg::Cs, 0x4000);
    machine.cpu.regs.ip = 0;
    // The slow 8-bit bus.
    machine.board.system = SystemControl(0x08);
    let mut seen = Seen::default();
    for _ in 0..2 {
        machine.step_with(&mut seen);
        machine.board.drain_sound(&mut seen);
    }
    let clocks = machine.clock();
    assert!(clocks > 0x3_0000, "{clocks}");
    assert_eq!(seen.samples, machine.board.next_sample());
    assert!(clocks / 128 - seen.samples <= 1);
    let expected: Vec<_> = (0..20)
        .map(|field| 145 * 256 + field * 159 * 256)
        .take_while(|&end| end <= clocks)
        .collect();
    assert!(expected.len() > 3);
    assert_eq!(seen.fields, expected);
}
