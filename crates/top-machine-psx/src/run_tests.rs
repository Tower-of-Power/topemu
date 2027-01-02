// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: runs, saved states and host access.

use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use core::{
    num::NonZeroU64,
    sync::atomic::{AtomicBool, Ordering},
};

use top_bus::av::{FrameSink, PcmBatch, PixelCode, Span};
use top_core::{Play, RunOutcome, System};
use top_disc::{CdMedia, DiscSet, Frame, FrameSource, LidAction, MediaFault, SectorKind};
use top_psx::{Board, ConsoleProfile, ConsoleRegion, DigitalPad, SerialPins, pad::button};
use top_r3000::cop0::SR_IEC;
use top_state::{Slot, StateError, StateHash, Synced, file::Directory};
use top_time::Time;

use crate::{
    LinkedPsx, Machine, Psx, PsxExt,
    debug::tests as debug,
    run::owner,
    tests::{Program, card_of, data_disc, disc_command, screen_list, turning_disc},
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
pub(crate) fn busy() -> Program {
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
    let mut machine = Machine::new(PROFILE, busy().image(), DiscSet::default()).unwrap();
    machine.set_pad(0, Some(DigitalPad::new()));
    machine
}

fn power_on() -> System<Psx> {
    let mut system =
        Psx::power_on(PROFILE, busy().image(), DiscSet::default(), NonZeroU64::MIN).unwrap();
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

/// Counts interrupts in RAM and answers them, with a target and a mode for
/// each timer, beside everything that [`busy`] does.
fn interrupted(timers: [(u32, u32); 3]) -> Program {
    let handler = [
        0x3c1a_1f80, // lui k0, 0x1f80
        0x8f5b_1070, // lw k1, 0x1070(k0)
        0xaf40_1070, // sw zero, 0x1070(k0)
        0x3c1a_8000, // lui k0, 0x8000
        0x8f5b_0100, // lw k1, 0x100(k0)
        0,
        0x277b_0001, // addiu k1, k1, 1
        0xaf5b_0100, // sw k1, 0x100(k0)
        0x401a_7000, // mfc0 k0, epc
        0,
        0x0340_0008, // jr k0
        0x4200_0010, // rfe
    ];
    let mut program = busy();
    for (address, word) in (0x8000_0080..).step_by(4).zip(handler) {
        program.store(address, word);
    }
    for (base, (target, mode)) in (0x1f80_1100..).step_by(16).zip(timers) {
        program.store(base + 8, target);
        program.store(base + 4, mode);
    }
    program.store(0x1f80_1074, 0x07ff);
    program.status(SR_IEC | 1 << 10);
    program
}

/// Sends two blocks of pixels through the motion decoder beside everything
/// that [`busy`] does.
fn decoding() -> Program {
    let mut program = busy();
    program.store(0x1f80_10f0, 0x0808_0888);
    program.store(0x1f80_1824, 0x6000_0000);
    program.store(0x1f80_1820, 0x3800_0180);
    program.store(0x1f80_1090, 0x0001_8000);
    program.store(0x1f80_1094, 0x0008_0020);
    program.store(0x1f80_1098, 0x0100_0200);
    program.store(0x1f80_1080, 0x0001_0000);
    program.store(0x1f80_1084, 0x000c_0020);
    program.store(0x1f80_1088, 0x0100_0201);
    program
}

/// Reads registers that do not end a stretch, over and over, and keeps a sum
/// of what they answer in RAM, beside everything that `program` does.
fn watching(mut program: Program) -> Program {
    const REGISTERS: [u16; 16] = [
        0x1070, 0x1074, 0x1088, 0x1098, 0x10a0, 0x10a8, 0x10c8, 0x10e8, 0x10f0, 0x10f4, 0x1100,
        0x1108, 0x1110, 0x1120, 0x1128, 0x1814,
    ];
    program.0.extend([
        0x3c10_1f80, // lui s0, 0x1f80
        0x3c11_8000, // lui s1, 0x8000
        0x2412_0000, // li s2, 0
    ]);
    for register in REGISTERS {
        program.0.extend([
            0x8e08_0000 | u32::from(register), // lw t0, register(s0)
            0x0012_4840,                       // sll t1, s2, 1
            0x0012_97c2,                       // srl s2, s2, 31
            0x0249_9021,                       // addu s2, s2, t1
            0x0248_9021,                       // addu s2, s2, t0
        ]);
    }
    // Back to the first load, with the store in the delay slot.
    let back = 0xffff - 5 * REGISTERS.len() as u32;
    program.0.extend([
        0x1000_0000 | back,
        0xae32_0104, // sw s2, 0x104(s1)
    ]);
    program
}

/// The machine on the kernel at `cut`, for its hash.
fn adopt(machine: Machine, cut: u64) -> System<Psx> {
    let identity = machine.identity();
    let mut synced = Synced::new(machine, NonZeroU64::MIN, &identity).unwrap();
    synced.set_cut(Time::psx(cut));
    System::from_synced(synced)
}

/// Runs one machine with a stop after each instruction and the other in
/// stretches with cuts at the multiples of `period`. They must give the same
/// (notes 22 and 23 of `top_psx::board`). Returns the second at tick `end`.
fn check_stretches(start: impl Fn() -> Machine, end: u64, period: u64) -> System<Psx> {
    let mut expected = Log::default();
    let mut slow = start();
    slow.board.picture.wanted = true;
    let (mut steps, mut passed) = (0, 0);
    while slow.now().edge < end {
        slow.advance().unwrap();
        steps += 1;
        slow.deliver(&mut expected);
    }
    slow.board.picture.wanted = false;
    let now = slow.now();

    let mut log = Log::default();
    let mut fast = start();
    fast.board.picture.wanted = true;
    let mut cut = fast.now().edge;
    while cut < end {
        cut = (cut + period).min(end);
        while fast.now().edge < cut {
            passed += fast.advance_to(cut).unwrap();
            fast.deliver(&mut log);
        }
    }
    fast.board.picture.wanted = false;
    assert_eq!(fast.now(), now);
    assert_eq!(passed, steps, "{period}");
    assert!(!log.spans.is_empty());
    assert_eq!(log, expected);
    let mut fast = adopt(fast, end);
    assert_eq!(hash(&mut fast), hash(&mut adopt(slow, end)), "{period}");
    fast
}

#[test]
fn a_stretch_gives_what_its_instructions_give() {
    let tick = plain().board().timebase().system_clock();
    let end = RUN * tick;
    let machine = |program: &Program| {
        let mut machine =
            Machine::new(PROFILE, program.clone().image(), DiscSet::default()).unwrap();
        machine.set_pad(0, Some(DigitalPad::new()));
        machine
    };
    // The dot clock, lines and the slow clock; the system clock, cut short by
    // each line, toggled and with both conditions; gates and a single shot.
    for timers in [
        [(0x380, 0x0158), (5, 0x0158), (0x123, 0x0258)],
        [(0x500, 0x0053), (0x600, 0x00d8), (0x700, 0x0078)],
        [(0x200, 0x0159), (3, 0x015f), (0x900, 0x0018)],
    ] {
        let program = interrupted(timers);
        for period in [end, 1_009 * tick + 1] {
            let system = check_stretches(|| machine(&program), end, period);
            let count = &system.machine().board().ram()[0x100..0x104];
            let count = u32::from_le_bytes(count.try_into().unwrap());
            assert!(count > 10, "{timers:x?} {count}");
        }
    }
    let system = check_stretches(|| machine(&decoding()), end, 7_919 * tick);
    assert_ne!(system.machine().board().ram()[0x1_8000], 0);
    let tail: Vec<_> = (0..9).flat_map(|x| [0x6800_ff00, x]).collect();
    let list = screen_list(&tail, top_psx::dma::LIST_END);
    check_stretches(|| machine(&list), 220_000 * tick, 30_011 * tick);
}

/// Words of an image of 64 by 64 pixels with its command.
const IMAGE: u32 = 3 + 64 * 64 / 2;

/// Sends an image to video memory beside everything that [`interrupted`]
/// does, with a block count and a channel control.
fn upload(count: u32, control: u32) -> Machine {
    let mut program = interrupted([(0x380, 0x0158), (5, 0x0158), (0x123, 0x0258)]);
    program.store(0x8000_3000, 0xa000_0000);
    program.store(0x8000_3004, 512);
    program.store(0x8000_3008, 64 << 16 | 64);
    program.store(0x8000_3000 + (IMAGE - 1) * 4, 0x7fff_1234);
    program.store(0x1f80_10a0, 0x3000);
    program.store(0x1f80_10a4, count);
    program.store(0x1f80_10a8, control);
    let mut machine = Machine::new(PROFILE, program.image(), DiscSet::default()).unwrap();
    machine.set_pad(0, Some(DigitalPad::new()));
    machine
}

#[test]
fn words_for_the_graphics_chip_can_go_before_the_other_devices() {
    let tick = plain().board().timebase().system_clock();
    let end = RUN * tick;
    // Blocks of 16 words, one burst longer than a line, and a burst with a
    // window for the processor after every four words.
    for (count, control) in [
        (IMAGE.div_ceil(16) << 16 | 16, 0x0100_0201),
        (IMAGE, 0x1100_0001),
        (IMAGE, 0x1142_0101),
    ] {
        for period in [end, 1_009 * tick + 1] {
            let system = check_stretches(|| upload(count, control), end, period);
            let memory = system.machine().board().video_memory();
            assert_eq!(memory.get(63 * 1024 + 512 + 62), 0x1234, "{control:x}");
            assert_eq!(memory.get(63 * 1024 + 512 + 63), 0x7fff, "{control:x}");
        }
    }

    let mut machine = upload(IMAGE, 0x1100_0001);
    let mut longest = 0;
    while machine.now().edge < end {
        let stopped = machine.board.gpu_transfer.is_some();
        let parts = machine.advance_to(end).unwrap();
        if stopped {
            longest = longest.max(parts);
        }
    }
    assert!(longest > 300, "{longest}");
}

#[test]
fn a_load_that_changes_nothing_keeps_the_stretch() {
    let tick = plain().board().timebase().system_clock();
    let end = RUN * tick;
    let start = |program: &Program| {
        let mut machine =
            Machine::new(PROFILE, program.clone().image(), DiscSet::default()).unwrap();
        machine.set_pad(0, Some(DigitalPad::new()));
        machine
    };
    let timers = [(0x380, 0x0158), (5, 0x0158), (0x123, 0x0258)];
    let drawing = screen_list(&[0x6800_ff00, 0], top_psx::dma::LIST_END);
    for program in [interrupted(timers), decoding(), drawing] {
        let program = watching(program);
        for period in [end, 1_009 * tick + 1] {
            let system = check_stretches(|| start(&program), end, period);
            assert_ne!(system.machine().board().ram()[0x104..0x108], [0; 4]);
        }
    }

    // With nothing else to do, the loads leave the stretches long.
    let mut machine = start(&watching(Program::start()));
    let end = 600_000 * tick;
    let (mut stretches, mut steps) = (0, 0);
    while machine.now().edge < end {
        steps += machine.advance_to(end).unwrap();
        stretches += 1;
    }
    assert!(stretches < 1_600, "{stretches}");
    assert!(steps > 4 * stretches, "{steps}");
}

#[test]
fn a_stretch_keeps_the_time_of_the_disc() {
    let reading = || {
        let mut machine = turning_disc(vec![data_disc()]);
        disc_command(&mut machine, 0x0e, &[0x80]);
        disc_command(&mut machine, 0x02, &[0, 2, 4]);
        disc_command(&mut machine, 0x06, &[]);
        machine.take_audio();
        machine
    };
    let tick = plain().board().timebase().system_clock();
    let end = reading().now().edge + 2_500_000 * tick;
    let system = check_stretches(reading, end, 400_009 * tick);
    assert!(system.machine().cd_sector(0).is_some());
}

/// A console with nothing to do stops for display edges and sound samples.
#[test]
fn a_quiet_field_takes_few_stretches() {
    let image = Program::start().image();
    let mut machine = Machine::new(PROFILE, image, DiscSet::default()).unwrap();
    let end = 600_000 * machine.board().timebase().system_clock();
    let (mut stretches, mut steps) = (0, 0);
    while machine.now().edge < end {
        steps += machine.advance_to(end).unwrap();
        stretches += 1;
    }
    assert!(stretches < 1_600, "{stretches}");
    assert!(steps > 4 * stretches, "{steps}");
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
fn a_state_inside_a_fifo_wait_keeps_the_word_and_the_drawing_time() {
    // A single node longer than the FIFO. The last dot cannot enter it
    // until the background has finished.
    let tail: Vec<_> = (0..9).flat_map(|x| [0x6800_ff00, x]).collect();
    let program = screen_list(&tail, top_psx::dma::LIST_END);
    let start = || {
        Psx::power_on(
            PROFILE,
            program.clone().image(),
            DiscSet::default(),
            NonZeroU64::MIN,
        )
        .unwrap()
    };
    let mut system = start();
    let clock = system.machine().board().timebase().system_clock();
    run_to(&mut system, 50_000 * clock);
    let board = system.machine().board();
    assert!(board.gpu_transfer.is_some());
    assert_eq!(board.gpu.queued(), 16);
    assert!(board.gpu.wait().unwrap() > 100_000);
    assert_eq!(board.video_memory.get(0), 31);
    let mut scratch = system.state_scratch();
    let (bytes, entries) = system.psx_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = system.psx_save_file(&mut file, &mut scratch).unwrap();
    let epoch = top_state::file::image_epoch(&file[..length]).unwrap();
    assert_eq!(system.behaviour_epoch(), 4);
    assert_eq!(epoch, system.behaviour_epoch());
    let mut restored = start();
    restored
        .psx_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
        .unwrap();
    assert_eq!(hash(&mut restored), hash(&mut system));
    let end = 220_000 * clock;
    assert_eq!(run_to(&mut restored, end), run_to(&mut system, end));
    assert_eq!(hash(&mut restored), hash(&mut system));
    let board = restored.machine().board();
    assert!(board.gpu_transfer.is_none());
    for x in 0..9 {
        assert_eq!(board.video_memory.get(x), 0x03e0);
    }
}

#[test]
fn the_host_changes_the_machine_at_a_cut() {
    let mut system = power_on();
    run_to(&mut system, 1_000);
    system.psx_set_buttons(0, button::CROSS).unwrap();
    system.psx_set_buttons(1, button::CROSS).unwrap();
    system.psx_move_lid(LidAction::Open).unwrap().unwrap();
    assert!(system.psx_move_lid(LidAction::Insert(0)).unwrap().is_err());
    let pads = system.machine().board().endpoint.front.pads();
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
    assert_eq!(system.machine().board().endpoint.front.pads(), [None; 2]);
}

/// A disc image that cannot always be read.
struct Loose {
    disc: CdMedia,
    lost: Arc<AtomicBool>,
}

impl FrameSource for Loose {
    fn identity(&self) -> [u8; 32] {
        self.disc.media_digest()
    }

    fn media_digest(&self) -> [u8; 32] {
        self.disc.media_digest()
    }

    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        if self.lost.load(Ordering::Relaxed) {
            return Err(MediaFault {
                frame,
                container: "test".into(),
                path: "disc".into(),
                code: 5,
                reason: "gone".into(),
            });
        }
        let sector = self.disc.sector(frame).expect("a frame of the disc");
        out.raw = sector.raw;
        out.subcode = sector.subcode;
        out.kind = SectorKind::Mode1;
        Ok(())
    }
}

fn with_disc() -> (System<Psx>, Arc<AtomicBool>) {
    let lost = Arc::new(AtomicBool::new(false));
    let disc = data_disc();
    let source = Loose {
        disc: disc.clone(),
        lost: Arc::clone(&lost),
    };
    let disc = CdMedia::new(disc.tracks().into(), disc.lead_out())
        .unwrap()
        .with_lead_in(disc.lead_in())
        .with_frame_source(Arc::new(source))
        .unwrap();
    let discs = DiscSet::new(Box::new([disc])).unwrap();
    let system = Psx::power_on(PROFILE, busy().image(), discs, NonZeroU64::MIN).unwrap();
    (system, lost)
}

/// Crate note 18: the run stops at a cut with the error of the host, and what
/// is saved there goes on wherever the disc can be read.
#[test]
fn a_frame_that_cannot_be_read_stops_the_run() {
    const STOP: u32 = 2_000_000;
    let tick = plain().board().timebase().system_clock();
    let (mut system, lost) = with_disc();
    // A stopped processor, so that the motor starts in few steps.
    let mut clocks = 0;
    while clocks < 34_000_000 {
        let start = |machine: &mut Machine| {
            machine.board.stopped = STOP;
            Ok::<_, top_state::StateError>(())
        };
        system.access(&owner::KEY).admit(start).unwrap();
        clocks += u64::from(STOP);
        run_to(&mut system, clocks * tick);
    }

    let mut slot = system.slot();
    system.save(&mut slot).unwrap();
    let end = Time::psx((clocks + 1_500_000) * tick);
    run_to(&mut system, end.edge);
    let expected = hash(&mut system);

    system.load(&mut slot).unwrap();
    lost.store(true, Ordering::Relaxed);
    let mut recovery = system.slot();
    let mut log = Log::default();
    let outcome = system.run_psx_with_output(&mut Play, end, &mut recovery, &mut log);
    let RunOutcome::MediaFault { cut, fault } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(fault.code, 5);
    // The head rests at the start of the program.
    assert!((141..=150).contains(&fault.frame), "{}", fault.frame);
    assert!(cut.edge < end.edge);
    assert_eq!(system.cut(), cut);
    // The kernel's own loop stops at the same place.
    let mut other = system.slot();
    system.save(&mut other).unwrap();
    let stopped = hash(&mut system);
    system.load(&mut slot).unwrap();
    assert_eq!(
        system.run_until(&mut Play, end, &mut recovery),
        RunOutcome::MediaFault {
            cut,
            fault: fault.clone()
        }
    );
    assert_eq!(hash(&mut system), stopped);
    // A debugger that waits for something else keeps the same interval.
    system.load(&mut slot).unwrap();
    let mut heard = debug::Log::default();
    let mut inspect = debug::watch(debug::Want::Nothing);
    let outcome = debug::seek(&mut system, &mut inspect, end.edge, &mut heard);
    assert_eq!(outcome, RunOutcome::MediaFault { cut, fault });
    // The failed pass and the retained replay both reach GetID. Keep one
    // command and its first response, with the latter still pending.
    assert!(matches!(
        inspect.obs.cd.as_slice(),
        [crate::debug::CdEvent::Command(at, request), crate::debug::CdEvent::Interrupt(reply, snapshot)]
            if request.number == 0x1a && snapshot.response().0 == 3
                && at.edge < reply.edge && reply.edge < cut.edge
    ));
    assert_eq!(hash(&mut system), stopped);
    assert_eq!(heard.heard(), log.frames.len());

    let mut scratch = system.state_scratch();
    let (bytes, entries) = system.psx_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = system.psx_save_file(&mut file, &mut scratch).unwrap();
    let (mut elsewhere, _) = with_disc();
    let mut directory = Directory::new(entries);
    elsewhere
        .psx_load_file(&file[..length], &mut scratch, &mut directory)
        .unwrap();
    run_to(&mut elsewhere, end.edge);
    assert_eq!(hash(&mut elsewhere), expected);

    lost.store(false, Ordering::Relaxed);
    run_to(&mut system, end.edge);
    assert_eq!(hash(&mut system), expected);
}

/// Crate note 16: the button acts once, and its position is saved.
#[test]
fn the_reset_button_acts_as_it_goes_down() {
    let mut system = power_on();
    let tick = system.machine().board().timebase().system_clock();
    run_to(&mut system, 1_000 * tick);
    let start = 0xbfc0_0000;
    assert_ne!(system.machine().cpu().pc(), start);
    system.psx_set_reset_button(true, &mut ()).unwrap();
    assert_eq!(system.machine().cpu().pc(), start);
    assert!(system.machine().reset_button());

    run_to(&mut system, 2_000 * tick);
    let mut slot = system.slot();
    system.save(&mut slot).unwrap();
    let held = hash(&mut system);
    system.psx_set_reset_button(true, &mut ()).unwrap();
    assert_eq!(hash(&mut system), held);
    system.psx_set_reset_button(false, &mut ()).unwrap();
    assert_ne!(system.machine().cpu().pc(), start);
    assert_ne!(hash(&mut system), held);
    system.load(&mut slot).unwrap();
    assert!(system.machine().reset_button());
}

/// Crate note 20.
#[test]
fn the_power_switch_leaves_what_is_plugged_in() {
    let mut fresh = power_on();
    let first = hash(&mut fresh);
    run_to(&mut fresh, 5_000_000);
    assert_ne!(hash(&mut fresh), first);
    let mut fresh = Psx::power_cycle(&fresh, NonZeroU64::MIN).unwrap();
    assert_eq!(fresh.cut(), Time::psx(0));
    assert_eq!(hash(&mut fresh), first);

    let (mut system, _) = with_disc();
    system.psx_set_pad(1, true).unwrap();
    system.psx_set_buttons(1, button::START).unwrap();
    system.psx_set_card(1, Some(&card_of(9))).unwrap();
    let whole = hash(&mut system);
    let mut again = Psx::power_cycle(&system, NonZeroU64::MIN).unwrap();
    assert_eq!(hash(&mut again), whole);

    system.psx_move_lid(LidAction::Open).unwrap().unwrap();
    run_to(&mut system, 5_000_000);
    let mut again = Psx::power_cycle(&system, NonZeroU64::MIN).unwrap();
    let machine = again.machine();
    assert_eq!(machine.lid(), (true, Some(0)));
    assert_eq!(machine.buttons(0), None);
    assert_eq!(machine.buttons(1), Some(button::START));
    assert_eq!(machine.card(1), Some(&card_of(9)[..]));
    // The state of an open lid is one that loads.
    let mut slot = again.slot();
    again.save(&mut slot).unwrap();
    again.load(&mut slot).unwrap();
}

#[test]
fn linked_psx_refuses_psone_and_non_zero_cut() {
    let psone = ConsoleProfile::new(Board::Pm41, ConsoleRegion::NorthAmerica);
    let system = Psx::power_on(psone, busy().image(), DiscSet::default(), NonZeroU64::MIN).unwrap();
    assert_eq!(
        LinkedPsx::new(system).err(),
        Some(StateError::InvalidScalar)
    );

    let mut moved = power_on();
    run_to(&mut moved, 100);
    assert_eq!(LinkedPsx::new(moved).err(), Some(StateError::InvalidScalar));
}

#[test]
fn linked_psx_checkpoint_rejects_damage_and_foreign_profile() {
    let mut linked = LinkedPsx::new(power_on()).unwrap();
    let tick = linked.timebase().system_clock();
    let mut drives = Vec::new();
    linked.advance(Time::psx(10 * tick), &mut drives).unwrap();
    let saved = linked.checkpoint().unwrap();
    let digest = linked.digest().unwrap();

    // Truncated and bad checksum.
    assert_eq!(linked.restore(&saved[..4]), Err(StateError::Truncated));
    let mut bad_sum = saved.clone();
    *bad_sum.last_mut().unwrap() ^= 1;
    assert_eq!(linked.restore(&bad_sum), Err(StateError::Envelope));

    // Bad magic with valid checksum.
    let mut bad_magic = saved.clone();
    bad_magic[0] ^= 1;
    let body_len = bad_magic.len() - 8;
    let sum = top_state::xxh64(0, &bad_magic[..body_len]).to_be_bytes();
    bad_magic[body_len..].copy_from_slice(&sum);
    assert_eq!(linked.restore(&bad_magic), Err(StateError::Envelope));

    // Invalid wire_out (> 7) with valid checksum.
    let mut bad_wire = saved.clone();
    bad_wire[8] = 8;
    let sum = top_state::xxh64(0, &bad_wire[..body_len]).to_be_bytes();
    bad_wire[body_len..].copy_from_slice(&sum);
    assert_eq!(linked.restore(&bad_wire), Err(StateError::InvalidScalar));

    // Foreign console profile is rejected as Identity mismatch.
    let ntsc = ConsoleProfile::new(Board::Pu18, ConsoleRegion::NorthAmerica);
    let foreign = LinkedPsx::new(
        Psx::power_on(ntsc, busy().image(), DiscSet::default(), NonZeroU64::MIN).unwrap(),
    )
    .unwrap();
    let foreign_cp = foreign.checkpoint().unwrap();
    assert_eq!(linked.restore(&foreign_cp), Err(StateError::Identity));

    // Original state remained intact after every refusal.
    assert_eq!(linked.digest().unwrap(), digest);
    linked.receive(SerialPins::IDLE).unwrap();
    linked.restore(&saved).unwrap();
    assert_eq!(linked.digest().unwrap(), digest);
}
