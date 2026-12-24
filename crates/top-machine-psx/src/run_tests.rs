// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: runs, saved states and host access.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::av::{FrameSink, PcmBatch, PixelCode, Span};
use top_core::{Play, RunOutcome, System};
use top_psx::{Board, ConsoleProfile, ConsoleRegion, DigitalPad, pad::button};
use top_state::{Slot, StateHash, file::Directory};
use top_time::Time;

use crate::{
    Machine, Psx, PsxExt, Tray,
    tests::{Program, card_of},
};

const PROFILE: ConsoleProfile = ConsoleProfile::new(Board::Pu18, ConsoleRegion::Europe);
/// System clocks of a run.
const RUN: u64 = 120_000;

/// Everything a run gives.
#[derive(Debug, Default, Eq, PartialEq)]
struct Log {
    frames: Vec<(u64, [i16; 2])>,
    /// Line, line origin, start, period and codes.
    spans: Vec<(u16, u64, u64, u64, Vec<PixelCode>)>,
}

impl FrameSink for Log {
    fn span(&mut self, _: Span, _: &[PixelCode]) {
        panic!("every span has a line origin")
    }

    fn raster_span(&mut self, origin: u64, span: Span, codes: &[PixelCode]) {
        let Span {
            raster,
            start,
            period,
        } = span;
        self.spans
            .push((raster, origin, start, period, codes.to_vec()));
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        self.frames
            .extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

/// Keeps every device busy: noise, a chopped burst to the sound chip, a long
/// ordering table, a list for the graphics chip, a timer, a byte to the pad
/// and a command of the CD controller.
fn busy() -> Program {
    let mut program = Program::start();
    program.store(0x1f80_1014, 0x2009_31e1);
    program.store(0x1f80_1018, 0x0002_0843);
    program.store(0x1f80_1114, 0x0100);
    // The sound chip: on, one voice of noise at the fastest rate.
    program.store(0x1f80_1da8, 0xff00_0000);
    program.store(0x1f80_1d80, 0x3fff_3fff);
    program.store(0x1f80_1c00, 0x3fff_3fff);
    program.store(0x1f80_1c04, 0x0200_1000);
    program.store(0x1f80_1c08, 0x1fc0_000f);
    program.store(0x1f80_1d94, 1);
    program.store(0x1f80_1d88, 1);
    // The pad's address byte.
    program.store_half(0x1f80_104e, 0x0088);
    program.store_half(0x1f80_104a, 0x1003);
    program.store_byte(0x1f80_1040, 0x01);
    // The CD controller's identification command.
    program.store_byte(0x1f80_1801, 0x1a);
    program.store(0x1f80_10f0, 0x0808_0800);
    program.store(0x1f80_10c0, 0x0000_4000);
    program.store(0x1f80_10c4, 0x40);
    program.store(0x1f80_10c8, 0x1142_0101);
    program.store(0x1f80_10e0, 0x0001_0000);
    program.store(0x1f80_10e4, 0x0800);
    program.store(0x1f80_10e8, 0x1100_0002);
    program.store(0x8000_2000, 0x03ff_ffff);
    program.store(0x8000_2004, 0x0200_00f8);
    program.store(0x8000_2008, 0x0004_0010);
    program.store(0x8000_200c, 0x0002_0010);
    program.store(0x1f80_1814, 0x0400_0002);
    program.store(0x1f80_10a0, 0x0000_2000);
    program.store(0x1f80_10a8, 0x0100_0401);
    program
}

fn plain() -> Machine {
    let mut machine = Machine::new(PROFILE, busy().image()).unwrap();
    machine.set_pad(0, Some(DigitalPad::new()));
    machine
}

fn power_on() -> System<Psx> {
    let mut system = Psx::power_on(PROFILE, busy().image(), NonZeroU64::MIN).unwrap();
    system.psx_set_pad(0, true).unwrap();
    system
}

fn run_to(system: &mut System<Psx>, tick: u64) -> Log {
    let mut recovery = system.slot();
    let mut log = Log::default();
    let at = Time::psx(tick);
    assert_eq!(
        system.run_psx_with_output(&mut Play, at, &mut recovery, &mut log),
        RunOutcome::Reached(at)
    );
    log
}

fn hash(system: &mut System<Psx>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

/// The kernel run gives what the plain run loop gives, with or without a
/// receiver.
#[test]
fn the_kernel_run_matches_the_plain_loop() {
    let mut machine = plain();
    machine.run(RUN).unwrap();
    let end = RUN * machine.board().timebase().system_clock();
    let expected = machine.take_audio();
    assert!(expected.iter().any(|sample| *sample != [0; 2]));

    let mut system = power_on();
    let log = run_to(&mut system, end);
    assert!(log.frames.iter().zip(0..).all(|(entry, n)| entry.0 == n));
    assert!(!log.spans.is_empty());
    let heard: Vec<_> = log.frames.into_iter().map(|(_, frame)| frame).collect();
    assert_eq!(heard, expected);
    assert_eq!(system.machine().now(), machine.now());
    // The list has drawn and the pad has answered.
    let board = system.machine().board();
    assert_eq!(board.video_memory().get(4 * 1024 + 16), 0x001f);

    let mut silent = power_on();
    let mut recovery = silent.slot();
    let at = Time::psx(end);
    assert_eq!(
        silent.run_until(&mut Play, at, &mut recovery),
        RunOutcome::Reached(at)
    );
    assert_eq!(hash(&mut silent), hash(&mut system));
}

/// Saves at a cut, by slot and by file, then compares both continuations
/// with the run that never stopped.
fn check_cut(cut: u64, end: u64, expected: StateHash) {
    let mut system = power_on();
    run_to(&mut system, cut);
    let at_cut = hash(&mut system);
    let mut slot: Slot<Machine> = system.slot();
    system.save(&mut slot).unwrap();
    let mut scratch = system.state_scratch();
    let (bytes, entries) = system.psx_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = system.psx_save_file(&mut file, &mut scratch).unwrap();
    let rest = run_to(&mut system, end);
    assert_eq!(hash(&mut system), expected, "stopped at {cut}");

    system.load(&mut slot).unwrap();
    assert_eq!(system.cut(), Time::psx(cut));
    assert_eq!(hash(&mut system), at_cut);
    assert_eq!(run_to(&mut system, end), rest);
    assert_eq!(hash(&mut system), expected, "slot at {cut}");

    let mut fresh = power_on();
    let mut directory = Directory::new(entries);
    fresh
        .psx_load_file(&file[..length], &mut scratch, &mut directory)
        .unwrap();
    assert_eq!(fresh.cut(), Time::psx(cut));
    assert_eq!(run_to(&mut fresh, end), rest);
    assert_eq!(hash(&mut fresh), expected, "file at {cut}");
}

/// ADR-0053, acceptance tests. The cuts fall on the first and the last tick
/// of a step, one tick to either side and in the middle: in ordinary
/// instructions, in the longest transfer and between the parts of a chopped
/// one. The middle ones are inside rounds, where the state holds the end of
/// the part (crate note 12).
#[test]
fn a_restored_run_is_the_same_run() {
    let mut machine = plain();
    let mut steps = Vec::new();
    while machine.board().clock() < RUN {
        let start = machine.now().edge;
        machine.step().unwrap();
        steps.push((start, machine.now().edge, machine.board().open != 0));
    }
    let end = RUN * machine.board().timebase().system_clock();
    let longest = *steps.iter().max_by_key(|step| step.1 - step.0).unwrap();
    assert!(longest.1 - longest.0 > 0x800 * machine.board().timebase().system_clock());
    let chopped = *steps.iter().find(|step| step.2).unwrap();
    let ordinary = steps[steps.len() / 2];

    let mut whole = power_on();
    run_to(&mut whole, end);
    let expected = hash(&mut whole);
    for (start, stop, _) in [longest, chopped, ordinary] {
        for cut in [start, start + 1, start.midpoint(stop), stop - 1, stop] {
            check_cut(cut.max(1), end, expected);
        }
    }
}

#[test]
fn the_host_changes_the_machine_at_a_cut() {
    let mut system = power_on();
    run_to(&mut system, 1_000);
    system.psx_set_buttons(0, button::CROSS).unwrap();
    system.psx_set_buttons(1, button::CROSS).unwrap();
    system.psx_set_tray(Tray::Open).unwrap();
    let pads = system.machine().board().front.pads();
    let mut pressed = DigitalPad::new();
    pressed.set_buttons(button::CROSS);
    assert_eq!(pads, [Some(pressed), None]);

    let first = card_of(1);
    system.psx_set_card(0, Some(&first)).unwrap();
    let mut slot = system.slot();
    system.save(&mut slot).unwrap();
    let with_card = hash(&mut system);
    system.psx_set_card(0, Some(&card_of(2))).unwrap();
    assert_ne!(hash(&mut system), with_card);
    system.psx_set_card(0, None).unwrap();
    assert_eq!(system.psx_card(0), None);
    system.load(&mut slot).unwrap();
    assert_eq!(system.psx_card(0), Some(&first[..]));
    assert_eq!(hash(&mut system), with_card);

    system.psx_set_pad(0, false).unwrap();
    assert_eq!(system.machine().board().front.pads(), [None; 2]);
}
