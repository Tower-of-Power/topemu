// SPDX-License-Identifier: MPL-2.0
//! Samples from memory to the host.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_awacs::Levels;
use top_core::{Play, RunOutcome, System};
use top_pippin::map::IO_BASE;
use top_ppc::{Access, Size};
use top_state::Slot;
use top_time::Time;

use super::*;
use crate::{
    Machine, Pippin, PippinExt,
    tests::{LOOP, Program, hash},
};

const BASE: u32 = IO_BASE + 0x1_4000;
const OUTPUT: u32 = IO_BASE + 0x8800;
const INPUT: u32 = IO_BASE + 0x8900;
const RUN: u32 = 0x8000_8000;
/// Where the DMA commands and the data are in memory.
const COMMANDS: u32 = 0x4000;
const DATA: u32 = 0x5000;
const STOP: [u32; 3] = [0x7000_0000, 0, 0];

fn write_le(machine: &mut Machine, address: u32, value: u32) {
    let value = value.swap_bytes().into();
    let done = machine.board.write(address, Size::Word, value);
    assert_eq!((done, machine.board.refusal), (Ok(()), None));
}

fn word(machine: &Machine, address: u32) -> u32 {
    let at = address as usize;
    let bytes = &machine.board().memory().ram().bytes()[at..at + 4];
    u32::from_be_bytes(bytes.try_into().unwrap())
}

/// A machine that loops, with DMA commands and data in memory.
fn start(commands: &[[u32; 3]], data: &[u32]) -> Machine {
    let mut program = Program::new();
    program.open_io().commands(COMMANDS, commands);
    for (address, &word) in (DATA..).step_by(4).zip(data) {
        program.store(address, word);
    }
    let mut machine = program.word(LOOP).machine();
    machine.run(500).unwrap();
    machine
}

/// Each new level of the codec, and the number of the sample period of
/// `clocks` codec clocks in which it came.
fn levels(machine: &mut Machine, clocks: u64, periods: u64) -> Vec<(u64, [i16; 2])> {
    let period = clocks / u64::from(EDGE_CLOCKS) * EDGE;
    let mut seen = Vec::new();
    let mut last = machine.board.sound.unit.level;
    while machine.now().edge < periods * period {
        let before = machine.now().edge;
        machine.advance().unwrap();
        let level = machine.board.sound.unit.level;
        if level != last {
            // The part that saw it started on the first clock after the edge.
            assert!(before % period < 64 * PippinTimebase::CORE_CLOCK);
            seen.push((before / period, level));
            last = level;
        }
    }
    seen
}

#[test]
fn samples_play_at_the_rate_of_the_codec() {
    let data = [0x0001_0002, 0x7FFF_8000, 0x0003_0004];
    let samples = [[1, 2], [0x7FFF, -0x8000], [3, 4], [0, 0]];
    for (rate, clocks) in [(0, 512), (3, 1280), (7, 3072)] {
        let mut machine = start(&[[0x1000_000C, DATA, 0], STOP], &data);
        write_le(&mut machine, BASE, rate << 8);
        write_le(&mut machine, OUTPUT + 0x0C, COMMANDS);
        write_le(&mut machine, OUTPUT, RUN);
        let expected: Vec<_> = (1..).zip(samples).collect();
        assert_eq!(levels(&mut machine, clocks, 6), expected);
        // Nothing is left to do, and the command says so.
        assert_eq!(word(&machine, COMMANDS + 12), 0x0000_0084);
    }
}

#[test]
fn a_new_rate_starts_at_a_multiple_of_its_period() {
    // The command repeats one sample, and byte swap makes the edge visible.
    let again = [0x000C_0004, DATA, COMMANDS];
    let mut machine = start(&[again], &[0x0100_0200]);
    write_le(&mut machine, OUTPUT + 0x0C, COMMANDS);
    write_le(&mut machine, OUTPUT, RUN);
    assert_eq!(levels(&mut machine, 512, 2), [(1, [0x100, 0x200])]);
    write_le(&mut machine, BASE, 1 << 8);
    write_le(&mut machine, BASE + 0x40, 1);
    // 768 clocks: the edge at tick 440,000 is none, the next is at 660,000.
    assert_eq!(levels(&mut machine, 768, 3), [(2, [1, 2])]);
}

#[test]
fn a_sample_can_come_from_two_commands() {
    let commands = [[0x0000_0002, DATA, 0], [0x1000_0003, DATA + 2, 0], STOP];
    let mut machine = start(&commands, &[0x1234_5678, 0x7700_0000]);
    write_le(&mut machine, OUTPUT + 0x0C, COMMANDS);
    write_le(&mut machine, OUTPUT, RUN);
    // One byte is not a sample: it waits.
    let expected = [(1, [0x1234, 0x5678]), (2, [0, 0])];
    assert_eq!(levels(&mut machine, 512, 5), expected);
    assert_eq!(machine.board.sound.unit.output.count, 1);
}

#[test]
fn the_input_gives_one_sample_in_each_period() {
    let mut machine = start(&[[0x3000_0008, DATA, 0], STOP], &[u32::MAX; 3]);
    write_le(&mut machine, INPUT + 0x0C, COMMANDS);
    write_le(&mut machine, INPUT, RUN);
    let period = 2 * EDGE;
    let read = |machine: &Machine| [0, 4, 8].map(|offset| word(machine, DATA + offset));
    for (periods, expected) in [
        (1, [u32::MAX; 3]),
        (2, [0, u32::MAX, u32::MAX]),
        (3, [0, 0, u32::MAX]),
        (4, [0, 0, u32::MAX]),
    ] {
        while machine.now().edge < periods * period {
            machine.advance().unwrap();
        }
        assert_eq!(read(&machine), expected, "{periods}");
    }
}

#[test]
fn the_registers_are_little_endian_words() {
    let mut machine = start(&[], &[]);
    let status = machine.board.sound.codec().read(Register::Status);
    let board = &mut machine.board;
    for (offset, size, value) in [
        (0x20, Size::Word, u64::from(status.swap_bytes())),
        (0x21, Size::Byte, u64::from(status >> 8 & 0xFF)),
        (0x22, Size::Byte, u64::from(status >> 16 & 0xFF)),
    ] {
        assert_eq!(board.read(BASE + offset, size, Access::Read), Ok(value));
    }
    // Attenuation of output A through the command register.
    board
        .write(BASE + 0x10, Size::Word, 0x0000_2041_u32.swap_bytes().into())
        .unwrap();
    assert_eq!(board.refusal, None);
    assert_eq!(board.sound.codec().codec_register(2), 0x041);
    let sample = Some([0x40, 0, 0x40, 0]);
    let Levels { a, c } = board.sound.codec().play(sample);
    assert_eq!((a[0], c), (a[1], [0x4000; 2]));
    assert!(a[0] < 0x4000);
    board.write(BASE, Size::Half, 0).unwrap();
    assert!(board.refusal.is_some());
}

#[test]
fn a_sample_that_nobody_takes_keeps_its_place() {
    let mut machine = start(&[[0x3000_0004, DATA, 0], STOP], &[u32::MAX; 1]);
    let first = Buffer {
        bytes: [1, 2, 3, 4],
        count: 4,
    };
    machine.board.sound.unit.input = first;
    // Three samples come after it, and are lost.
    while machine.now().edge < 7 * EDGE {
        machine.advance().unwrap();
    }
    write_le(&mut machine, INPUT + 0x0C, COMMANDS);
    write_le(&mut machine, INPUT, RUN);
    machine.run(20).unwrap();
    assert_eq!(word(&machine, DATA), 0x0102_0304);
}

/// What the host hears, without a gap, and in how many batches.
#[derive(Default)]
struct Ear(Vec<[i16; 2]>, usize);

impl FrameSink for Ear {
    fn wants_pixels(&self) -> bool {
        false
    }

    fn span(&mut self, _: top_bus::av::Span, _: &[top_bus::av::PixelCode]) {}

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        assert_eq!(batch.first, self.0.len() as u64, "a gap in the sound");
        self.0.extend_from_slice(batch.frames);
        self.1 += 1;
    }
}

/// A console whose program repeats two samples.
fn playing(samples: [u32; 2]) -> System<Pippin> {
    let mut program = Program::new();
    program
        .open_io()
        .commands(COMMANDS, &[[0x000C_0008, DATA, COMMANDS]])
        .store(DATA, samples[0])
        .store(DATA + 4, samples[1])
        .channel(COMMANDS)
        .start_channel()
        .word(LOOP);
    Pippin::power_on(program.launch(), NonZeroU64::MIN).unwrap()
}

fn listen(system: &mut System<Pippin>, clock: u64, ear: &mut Ear) {
    let mut recovery = system.slot();
    let at = Time::pippin(clock * PippinTimebase::CORE_CLOCK);
    let outcome = system.run_pippin_with_output(&mut Play, at, &mut recovery, ear);
    assert_eq!(outcome, RunOutcome::Reached(at));
    let frames = at.edge.div_ceil(FRAME);
    assert_eq!(ear.0.len() as u64, frames, "frames before {clock}");
}

#[test]
fn a_steady_level_reaches_the_host_unchanged() {
    let mut system = playing([0x4000_E000; 2]);
    let mut ear = Ear::default();
    listen(&mut system, 100_000, &mut ear);
    assert_eq!(ear.0[0], [0; 2]);
    assert_eq!(ear.0.last(), Some(&[0x4000, -0x2000]));

    // The reset button ends it. The frames go on.
    system.pippin_reset(&mut ear).unwrap();
    assert_eq!(*system.machine().board().sound().codec(), Awacs::new(2));
    let state = system.machine().board().sound().unit;
    assert_eq!((state.level, state.output.count), ([0; 2], 0));
    listen(&mut system, 100_001, &mut ear);
}

#[test]
fn a_long_run_gives_its_sound_in_batches() {
    let mut system = playing([0x4000_E000; 2]);
    let mut ear = Ear::default();
    let frames = 2 * BATCH as u64 + 10;
    listen(
        &mut system,
        frames * FRAME / PippinTimebase::CORE_CLOCK,
        &mut ear,
    );
    assert_eq!(ear.1, 3);
    assert_eq!(ear.0.last(), Some(&[0x4000, -0x2000]));
}

#[test]
fn cuts_and_restores_change_no_sound() {
    let end = 60_000;
    let samples = [0x7000_1000, 0x9000_3000];
    let mut whole = Ear::default();
    let mut system = playing(samples);
    listen(&mut system, end, &mut whole);
    let expected = hash(&mut system);
    assert!(whole.0.iter().any(|&frame| frame != [0; 2]));

    let mut parts = Ear::default();
    let mut system = playing(samples);
    let mut first: Slot<Machine> = system.slot();
    let mut kept: Slot<Machine> = system.slot();
    system.save(&mut first).unwrap();
    let mut clock = 0;
    while clock < end {
        clock = (clock + 1 + clock * 5 % 1_483).min(end);
        listen(&mut system, clock, &mut parts);
        system.save(&mut kept).unwrap();
        system.load(&mut first).unwrap();
        system.load(&mut kept).unwrap();
    }
    assert_eq!(parts.0, whole.0);
    assert_eq!(hash(&mut system), expected);

    // A run that nobody hears leaves the same machine.
    let mut system = playing(samples);
    let mut recovery = system.slot();
    let at = Time::pippin(end * PippinTimebase::CORE_CLOCK);
    let outcome = system.run_until(&mut Play, at, &mut recovery);
    assert_eq!(outcome, RunOutcome::Reached(at));
    assert_eq!(hash(&mut system), expected);
}

#[test]
fn a_refusal_keeps_the_sound_before_it() {
    let mut program = Program::new();
    // mtctr r1; bdnz .; lis r2, 0xF200; lwz r2, 0(r2)
    program
        .set(1, 5_000)
        .words(&[0x7C29_03A6, 0x4200_0000, 0x3C40_F200, 0x8042_0000]);
    let mut system = Pippin::power_on(program.launch(), NonZeroU64::MIN).unwrap();
    let mut recovery = system.slot();
    let mut ear = Ear::default();
    let far = Time::pippin(1_000_000 * PippinTimebase::CORE_CLOCK);
    let outcome = system.run_pippin_with_output(&mut Play, far, &mut recovery, &mut ear);
    let RunOutcome::UnknownHardware { cut, .. } = outcome else {
        panic!("{outcome:?}");
    };
    assert!(cut.edge > 2 * FRAME);
    assert_eq!(ear.0, vec![[0; 2]; cut.edge.div_ceil(FRAME) as usize]);
}

#[test]
fn an_impossible_state_of_the_sound_is_refused() {
    let (unit, path) = Sound::new().scalars();
    assert!(unit.is_valid() && path.is_valid());
    assert!(unit.has_reached(0) && path.has_reached(0));
    let mut full = unit;
    full.input.count = 5;
    let mut between = unit;
    between.edge += 1;
    let mut none = unit;
    none.edge = 0;
    assert!(![full, between, none].iter().any(CodecScalars::is_valid));
    // Behind the cut, and ahead of it.
    assert!(unit.has_reached(EDGE - 1) && !unit.has_reached(EDGE));
    let mut later = unit;
    later.edge += EDGE;
    assert!(later.has_reached(EDGE) && !later.has_reached(EDGE - 1));
    assert!(!path.has_reached(1));
}

#[test]
fn the_disc_is_added_to_the_codec() {
    let mut sound = Sound::new();
    for _ in 0..200 {
        let step = sound.disc_due(u64::MAX).unwrap();
        assert_eq!(sound.disc_due(step - 1), None);
        sound.hear_disc([0x7000, -0x100]);
        assert_eq!(sound.disc_due(step), None);
        sound.run(step - EDGE);
        (sound.unit.level, sound.path.first) = ([0x4000; 2], [0x4000; 2]);
        sound.run(step);
    }
    assert_eq!(sound.frames.last(), Some(&[0x7FFF, 0x3F00]));
}
