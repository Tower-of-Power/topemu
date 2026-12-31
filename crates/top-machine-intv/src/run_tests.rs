// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel, checked against its plain cycle loop and
//! across cuts, with a program of our own.

use alloc::{boxed::Box, vec, vec::Vec};

use top_core::{Play, RunOutcome};
use top_cp1610::Activity;
use top_intv::{
    cartridge::{
        MapDescription, RamRange, Width,
        rom::{Intellicart, READ, WRITE, checksum},
    },
    controller::Key,
    profile::{NTSC_TICKS_PER_CYCLE, PAL_TICKS_PER_CYCLE},
};
use top_state::{StateHash, scalar_hash};

use super::*;
use crate::{LEFT, Model, RIGHT, VideoStandard};

const PROFILE: BoardProfile = BoardProfile {
    model: Model::MasterComponent,
    video: VideoStandard::Ntsc,
    voice: false,
    ecs: false,
};
pub(crate) const FRAME: u64 = 14_934;

/// The handler counts frames at `$0150` and turns the picture on. The main
/// loop counts at `$0200` and in the cartridge RAM at `$9000`, and reads the
/// left hand controller.
fn firmware() -> Firmware {
    let handler: &[u16] = &[
        0x0280, 0x0150, // $1004: MVI $0150, R0
        0x0008, // INCR R0
        0x0240, 0x0150, // MVO R0, $0150
        0x0240, 0x0020, // MVO R0, $0020: the display enable strobe
        0x0240, 0x002c, // MVO R0, $002C: border colour
        0x0240, 0x01fb, // MVO R0, $01FB: level of channel A
        0x02b7, // PULR R7
    ];
    let main: &[u16] = &[
        0x02be, 0x0300, // $1020: MVII #$0300, R6
        0x02b9, 0x0038, // MVII #$0038, R1
        0x0241, 0x01f8, // MVO R1, $01F8: tones on, ports are inputs
        0x0241, 0x01f0, // MVO R1, $01F0: tone period
        0x0002, // EIS
        0x0282, 0x0200, // loop: MVI $0200, R2
        0x000a, // INCR R2
        0x0242, 0x0200, // MVO R2, $0200
        0x0001, // SDBD
        0x02bc, 0x0000, 0x0090, // MVII #$9000, R4
        0x0262, // MVO@ R2, R4
        0x0283, 0x01ff, // MVI $01FF, R3
        0x0220, 0x000d, // B loop
    ];
    let mut executive = vec![0; 4096];
    // $1000: B $1020.
    for (at, code) in [(0, [0x0200, 0x001e].as_slice()), (4, handler), (0x20, main)] {
        executive[at..at + code.len()].copy_from_slice(code);
    }
    Firmware {
        executive: executive.into_boxed_slice(),
        grom: vec![0x5a; 2048].into_boxed_slice(),
        extension: None,
        ecs_rom: None,
    }
}

pub(crate) fn ram_cartridge() -> Cartridge {
    let map = MapDescription {
        ram: vec![RamRange {
            start: 0x9000,
            end: 0x90ff,
            width: Width::Sixteen,
        }],
        ..MapDescription::standard(1)
    };
    Cartridge::new(map, vec![0x0123].into_boxed_slice()).unwrap()
}

/// A container with one page at `$9000` that also takes writes.
pub(crate) fn intellicart() -> Cartridge {
    let mut file = vec![0xa8, 1, !1];
    let mut sealed = |block: &[u8]| {
        file.extend_from_slice(block);
        file.extend_from_slice(&checksum(block).to_be_bytes());
    };
    let mut segment = vec![0x90, 0x90];
    segment.resize(2 + 512, 0x11);
    sealed(&segment);
    // The 2K range at $9000 is the even one of pair 9, pages 0 to 7.
    let mut tables = [0; 48];
    tables[9] = READ | WRITE;
    tables[16 + 9] = 0x07;
    sealed(&tables);
    Cartridge::from_intellicart(Intellicart::parse(&file).unwrap())
}

pub(crate) fn power_on(cartridge: Cartridge) -> System<Intellivision> {
    Intellivision::power_on(PROFILE, firmware(), Some(cartridge), NonZeroU64::MIN).unwrap()
}

pub(crate) fn run_to(system: &mut System<Intellivision>, cycle: u64) {
    let cut = Time::md(cycle * NTSC_TICKS_PER_CYCLE);
    let mut recovery = system.slot();
    assert!(matches!(
        system.run_until(&mut Play, cut, &mut recovery),
        RunOutcome::Reached(at) if at == cut
    ));
    assert_eq!(system.cut(), cut);
}

pub(crate) fn hash(system: &mut System<Intellivision>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

pub(crate) fn save_file(system: &System<Intellivision>) -> (Vec<u8>, usize) {
    let mut scratch = system.state_scratch();
    let (bytes, entries) = system.intv_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = system.intv_save_file(&mut file, &mut scratch).unwrap();
    file.truncate(length);
    (file, entries)
}

pub(crate) fn load_file(
    system: &mut System<Intellivision>,
    (file, entries): &(Vec<u8>, usize),
) -> Result<LoadReport, file::Error> {
    let mut scratch = system.state_scratch();
    system.intv_load_file(file, &mut scratch, &mut Directory::new(*entries))
}

/// Saves at a cut, by slot and by file, and compares both continuations with
/// the run that never stopped.
fn check_cut(cartridge: fn() -> Cartridge, cut: u64, end: u64, expected: StateHash) {
    let mut system = power_on(cartridge());
    run_to(&mut system, cut);
    let at_cut = hash(&mut system);
    let mut slot = system.slot();
    system.save(&mut slot).unwrap();
    let file = save_file(&system);
    run_to(&mut system, end);
    assert_eq!(hash(&mut system), expected, "stopped at {cut}");

    system.load(&mut slot).unwrap();
    assert_eq!(hash(&mut system), at_cut);
    run_to(&mut system, end);
    assert_eq!(hash(&mut system), expected, "slot at {cut}");

    let mut fresh = power_on(cartridge());
    load_file(&mut fresh, &file).unwrap();
    assert_eq!(fresh.cut(), Time::md(cut * NTSC_TICKS_PER_CYCLE));
    run_to(&mut fresh, end);
    assert_eq!(hash(&mut fresh), expected, "file at {cut}");
}

#[test]
fn the_kernel_run_equals_the_plain_loop_wherever_it_stops() {
    let mut plain = Machine::power_on(PROFILE, firmware(), Some(ram_cartridge())).unwrap();
    let mut system = power_on(ram_cartridge());
    let mut recovery = system.slot();
    let mut tick = 0;
    while tick < 3 * FRAME * NTSC_TICKS_PER_CYCLE {
        // Steps that share no factor with a machine cycle.
        tick += 9_973;
        let cut = Time::md(tick.next_multiple_of(NTSC_TICKS_PER_CYCLE));
        assert!(matches!(
            system.run_until(&mut Play, Time::md(tick), &mut recovery),
            RunOutcome::Reached(at) if at == cut
        ));
        while plain.now() < cut.edge {
            plain.cycle();
        }
        assert_eq!(plain.now(), cut.edge);
        let words = |machine: &Machine| scalar_hash([0; 4], *b"TEST", &machine.scalars());
        assert_eq!(words(system.machine()), words(&plain));
    }
    // One interrupt per frame, and a main loop that keeps counting. The run
    // ends a few cycles into the fourth frame, before its handler counts.
    let ram = plain.board().ram();
    assert_eq!(ram.read_scratch(0x50), 3);
    assert!(ram.read_system(0) > 500);
}

#[test]
fn the_interrupt_comes_once_a_frame() {
    let mut machine = Machine::power_on(PROFILE, firmware(), None).unwrap();
    let (mut raised, mut entered) = (Vec::new(), Vec::new());
    let mut level = true;
    while machine.now() < 4 * FRAME * NTSC_TICKS_PER_CYCLE {
        machine.cycle();
        let now = machine.board().lines().intrm;
        if now && !level {
            raised.push(machine.now());
        }
        level = now;
        let micro = machine.cpu().snapshot().micro;
        if micro.activity == Activity::MaskableInterrupt && micro.step == 1 {
            entered.push(machine.now());
        }
    }
    assert_eq!(raised, [1, 2, 3, 4].map(|frame| frame * 2_688_120));
    // The first frame's request waits for EIS; the last one is not taken yet.
    assert_eq!(entered.len(), 4);
    for (request, entry) in raised.iter().zip(&entered[1..]) {
        assert!((180..=180 * 60).contains(&(entry - request)));
    }
}

#[test]
fn a_cut_anywhere_continues_identically() {
    // Reset, the first instructions, the first interrupt; then the first bus
    // request with the cycles before and after it.
    let windows = [0..220, 3_780..3_880];
    let end = 5_200;
    let mut seen = Vec::new();
    let mut double = 0;
    let mut probe = power_on(ram_cartridge());
    for cut in windows.clone().into_iter().flatten() {
        run_to(&mut probe, cut);
        let state = probe.machine().cpu().snapshot();
        double +=
            u32::from(state.registers.double_byte && state.micro.activity == Activity::Boundary);
        if !seen.contains(&state.micro.activity) {
            seen.push(state.micro.activity);
        }
    }
    for activity in [
        Activity::Boundary,
        Activity::Instruction,
        Activity::MaskableInterrupt,
        Activity::Released,
        Activity::Resuming,
        Activity::Reset,
    ] {
        assert!(seen.contains(&activity), "{activity:?}");
    }
    assert!(double > 0, "between SDBD and its instruction");

    run_to(&mut probe, end);
    let expected = hash(&mut probe);
    for cut in windows.into_iter().flatten() {
        check_cut(ram_cartridge, cut, end, expected);
    }
}

#[test]
fn a_cut_before_the_end_of_a_frame_continues_into_the_next() {
    let end = FRAME + 200;
    let mut whole = power_on(ram_cartridge());
    run_to(&mut whole, end);
    let expected = hash(&mut whole);
    for cut in FRAME - 3..FRAME + 60 {
        check_cut(ram_cartridge, cut, end, expected);
    }
}

#[test]
fn cartridge_memory_is_part_of_the_state() {
    for cartridge in [ram_cartridge, intellicart] {
        let mut whole = power_on(cartridge());
        run_to(&mut whole, 2_000);
        let machine = whole.machine();
        let count = machine.board().ram().read_system(0);
        let stored = machine.board().cartridge().unwrap().read(0x9000).unwrap();
        assert!(count > 1 && (stored == count || stored + 1 == count));
        run_to(&mut whole, 4_000);
        let expected = hash(&mut whole);
        check_cut(cartridge, 2_000, 4_000, expected);
    }
}

#[test]
fn a_power_cycle_starts_the_same_cartridge_afresh() {
    for cartridge in [ram_cartridge, intellicart] {
        let cold = hash(&mut power_on(cartridge()));
        let mut system = power_on(cartridge());
        run_to(&mut system, 2_000);
        let read = |system: &System<Intellivision>, address| {
            system.machine().board().cartridge().unwrap().read(address)
        };
        let fresh = power_on(cartridge());
        assert_ne!(read(&system, 0x9000), read(&fresh, 0x9000));
        let mut cycled = Intellivision::power_cycle(&system, NonZeroU64::MIN).unwrap();
        assert_eq!(cycled.cut(), Time::md(0));
        assert_eq!(hash(&mut cycled), cold);
        for address in [0x5000, 0x9000, 0x9001] {
            assert_eq!(read(&cycled, address), read(&fresh, address));
        }
    }
}

#[test]
fn input_and_reset_act_at_the_cut() {
    let mut system = power_on(ram_cartridge());
    run_to(&mut system, 1_000);
    let mut contacts = Contacts::RELEASED;
    contacts.set_key(Key::One, true);
    assert!(system.intv_set_controller(2, contacts).is_err());
    let invalid = Contacts {
        disc: 17,
        ..contacts
    };
    assert!(system.intv_set_controller(LEFT, invalid).is_err());
    system.intv_set_controller(LEFT, contacts).unwrap();
    run_to(&mut system, 1_200);
    assert_eq!(system.machine().cpu().registers().r[3], 0x007e);

    let frame = *system.machine().board().frame();
    let count = system.machine().board().ram().read_system(0);
    system.intv_reset().unwrap();
    assert_eq!(system.cut(), Time::md(1_200 * NTSC_TICKS_PER_CYCLE));
    assert_eq!(*system.machine().board().frame(), frame);
    assert_eq!(system.machine().board().ram().read_system(0), count);
    // A state saved right after the button restores.
    let file = save_file(&system);
    let mut fresh = power_on(ram_cartridge());
    load_file(&mut fresh, &file).unwrap();
    assert_eq!(hash(&mut fresh), hash(&mut system));
    run_to(&mut system, 1_205);
    assert_eq!(system.machine().cpu().registers().r[7], 0x1000);
}

#[test]
fn input_at_a_cut_reaches_the_first_port_read_after_it() {
    let mut contacts = Contacts::RELEASED;
    contacts.set_key(Key::One, true);
    // More cuts than the main loop has cycles, so one falls on every cycle
    // around the read. `r3` holds the last value the program read.
    let mut answers = Vec::new();
    for cut in 1_000..1_100 {
        let mut system = power_on(ram_cartridge());
        run_to(&mut system, cut);
        let micro = system.machine().cpu().snapshot().micro;
        let reading = micro.activity == Activity::Instruction && micro.word == 0x0283;
        system.intv_set_controller(RIGHT, contacts).unwrap();
        system.intv_set_controller(LEFT, contacts).unwrap();
        let mut step = cut;
        while reading && !system.machine().cpu().at_boundary() {
            step += 1;
            run_to(&mut system, step);
        }
        if reading {
            answers.push((micro.step, system.machine().cpu().registers().r[3]));
        }
    }
    // Every cut up to the read sees the key and every later one does not.
    let seen = answers.iter().filter(|answer| answer.1 == 0x007e).count();
    assert!(seen > 0 && seen < answers.len());
    let first_late = answers
        .iter()
        .filter(|answer| answer.1 == 0x00ff)
        .map(|answer| answer.0)
        .min();
    let last_seen = answers
        .iter()
        .filter(|answer| answer.1 == 0x007e)
        .map(|answer| answer.0)
        .max();
    assert_eq!(last_seen.map(|step| step + 1), first_late);
}

#[test]
fn the_two_controllers_are_independent() {
    let mut system = power_on(ram_cartridge());
    run_to(&mut system, 1_000);
    let mut contacts = Contacts::RELEASED;
    contacts.set_key(Key::One, true);
    system.intv_set_controller(RIGHT, contacts).unwrap();
    run_to(&mut system, 1_200);
    let left = |system: &System<Intellivision>| system.machine().cpu().registers().r[3];
    assert_eq!(left(&system), 0x00ff);
    system.intv_set_controller(LEFT, contacts).unwrap();
    system
        .intv_set_controller(RIGHT, Contacts::RELEASED)
        .unwrap();
    run_to(&mut system, 1_400);
    assert_eq!(left(&system), 0x007e);
}

#[test]
fn a_file_of_another_launch_is_refused() {
    let mut system = power_on(ram_cartridge());
    run_to(&mut system, 100);
    let file = save_file(&system);
    let mut other = power_on(intellicart());
    let before = hash(&mut other);
    assert!(load_file(&mut other, &file).is_err());
    assert_eq!(hash(&mut other), before);
}

#[test]
fn a_target_off_the_grid_domain_is_refused() {
    let mut system = power_on(ram_cartridge());
    let mut recovery = system.slot();
    for target in [Time::odyssey2(60), Time::lynx(16), Time::md(u64::MAX)] {
        assert!(matches!(
            system.run_until(&mut Play, target, &mut recovery),
            RunOutcome::InvalidTarget
        ));
    }

    let pal = BoardProfile {
        video: VideoStandard::Pal,
        ..PROFILE
    };
    let mut pal_system = Intellivision::power_on(pal, firmware(), None, NonZeroU64::MIN).unwrap();
    assert_eq!(pal_system.cut(), Time::lynx(0));
    let mut pal_recovery = pal_system.slot();
    for target in [Time::md(180), Time::odyssey2(60), Time::lynx(u64::MAX)] {
        assert!(matches!(
            pal_system.run_until(&mut Play, target, &mut pal_recovery),
            RunOutcome::InvalidTarget
        ));
    }
}

#[test]
fn pal_interrupt_and_frame_period_follow_the_4mhz_grid() {
    const PAL_FRAME: u64 = 19_968;
    let pal = BoardProfile {
        video: VideoStandard::Pal,
        ..PROFILE
    };
    let mut machine = Machine::power_on(pal, firmware(), None).unwrap();
    let (mut raised, mut entered) = (Vec::new(), Vec::new());
    let mut level = true;
    while machine.now() < 4 * PAL_FRAME * PAL_TICKS_PER_CYCLE {
        machine.cycle();
        let now = machine.board().lines().intrm;
        if now && !level {
            raised.push(machine.now());
        }
        level = now;
        let micro = machine.cpu().snapshot().micro;
        if micro.activity == Activity::MaskableInterrupt && micro.step == 1 {
            entered.push(machine.now());
        }
    }
    // 312 lines * 64 cycles * 16 ticks/cycle = 319,488 ticks per 50.0801 Hz frame.
    assert_eq!(raised, [1, 2, 3, 4].map(|frame| frame * 319_488));
    assert_eq!(entered.len(), 4);
    for (request, entry) in raised.iter().zip(&entered[1..]) {
        assert!((16..=16 * 60).contains(&(entry - request)));
    }
}

#[test]
fn pal_savestate_roundtrip_and_ntsc_pal_mismatch_refusal() {
    let pal = BoardProfile {
        video: VideoStandard::Pal,
        ..PROFILE
    };
    let power_pal = || {
        Intellivision::power_on(pal, firmware(), Some(ram_cartridge()), NonZeroU64::MIN).unwrap()
    };
    let run_pal_to = |system: &mut System<Intellivision>, cycle: u64| {
        let cut = Time::lynx(cycle * PAL_TICKS_PER_CYCLE);
        let mut recovery = system.slot();
        assert!(matches!(
            system.run_until(&mut Play, cut, &mut recovery),
            RunOutcome::Reached(at) if at == cut
        ));
        assert_eq!(system.cut(), cut);
    };

    // Uninterrupted PAL run past one full 312-line frame (19,968 cycles).
    let end = 21_000;
    let mut whole = power_pal();
    run_pal_to(&mut whole, end);
    let expected = hash(&mut whole);
    assert_eq!(whole.machine().board().ram().read_scratch(0x50), 2);

    // Cut inside VBLANK, during active BUSRQ, and past NTSC's 14,934-cycle frame.
    for cut in [200_u64, 7_470, 17_000, 19_968] {
        let mut system = power_pal();
        run_pal_to(&mut system, cut);
        let at_cut = hash(&mut system);
        let mut slot = system.slot();
        system.save(&mut slot).unwrap();
        let file = save_file(&system);

        run_pal_to(&mut system, end);
        assert_eq!(hash(&mut system), expected, "PAL stopped at {cut}");

        system.load(&mut slot).unwrap();
        assert_eq!(hash(&mut system), at_cut);
        run_pal_to(&mut system, end);
        assert_eq!(hash(&mut system), expected, "PAL slot at {cut}");

        let mut fresh = power_pal();
        load_file(&mut fresh, &file).unwrap();
        assert_eq!(fresh.cut(), Time::lynx(cut * PAL_TICKS_PER_CYCLE));
        assert_eq!(hash(&mut fresh), at_cut);
        run_pal_to(&mut fresh, end);
        assert_eq!(hash(&mut fresh), expected, "PAL file at {cut}");
    }

    // Atomic mismatch refusal: PAL state refused by NTSC and NTSC state refused by PAL.
    let mut pal_sys = power_pal();
    run_pal_to(&mut pal_sys, 17_000);
    let pal_file = save_file(&pal_sys);
    let pal_before = hash(&mut pal_sys);

    let mut ntsc_sys = power_on(ram_cartridge());
    run_to(&mut ntsc_sys, 1_000);
    let ntsc_file = save_file(&ntsc_sys);
    let ntsc_before = hash(&mut ntsc_sys);

    assert!(load_file(&mut ntsc_sys, &pal_file).is_err());
    assert_eq!(ntsc_sys.cut(), Time::md(1_000 * NTSC_TICKS_PER_CYCLE));
    assert_eq!(hash(&mut ntsc_sys), ntsc_before);

    assert!(load_file(&mut pal_sys, &ntsc_file).is_err());
    assert_eq!(pal_sys.cut(), Time::lynx(17_000 * PAL_TICKS_PER_CYCLE));
    assert_eq!(hash(&mut pal_sys), pal_before);

    // Power-cycle preserves PAL profile on DomainId::Lynx.
    let mut cycled = Intellivision::power_cycle(&pal_sys, NonZeroU64::MIN).unwrap();
    assert_eq!(cycled.cut(), Time::lynx(0));
    assert_eq!(cycled.machine().board().profile(), pal);
    assert_eq!(hash(&mut cycled), hash(&mut power_pal()));
}

#[test]
fn pal_intellivoice_samples_every_100_machine_cycles() {
    let mut speech_rom = vec![0u8; 0x800];
    speech_rom[0] = 0xe1;
    speech_rom[1] = 0x00;

    let code: &[u16] = &[
        0x02b8, 0x00f1, // MVII #$00F1, R0 (SILENCE 1)
        0x0240, 0x0081, // MVO R0, $0081
        0x02b8, 0x0000, // MVII #$0000, R0 (RTS)
        0x0240, 0x0081, // MVO R0, $0081
        0x0240, 0x0080, // MVO R0, $0080 (ALD = 0 -> JMP $1800)
        0x0281, 0x0080, // loop: MVI $0080, R1
        0x0220, 0x0003, // B loop
    ];
    let mut executive = vec![0u16; 4096];
    executive[..code.len()].copy_from_slice(code);
    let fw = Firmware {
        executive: executive.into_boxed_slice(),
        grom: vec![0; 2048].into_boxed_slice(),
        extension: None,
        ecs_rom: None,
    };
    let pal_voice = BoardProfile {
        video: VideoStandard::Pal,
        voice: true,
        ..PROFILE
    };
    let make = || {
        Intellivision::power_on_with_units(
            pal_voice,
            fw.clone(),
            Units {
                cartridge: None,
                speech_rom: Some(speech_rom.clone().into_boxed_slice()),
            },
            NonZeroU64::MIN,
        )
        .unwrap()
    };
    let run_pal_to = |system: &mut System<Intellivision>, cycle: u64| {
        let cut = Time::lynx(cycle * PAL_TICKS_PER_CYCLE);
        let mut recovery = system.slot();
        assert!(matches!(
            system.run_until(&mut Play, cut, &mut recovery),
            RunOutcome::Reached(at) if at == cut
        ));
    };

    // On PAL (16 MHz grid), 10 kHz speech samples fall every 1,600 ticks = 100 machine cycles.
    let mut whole = make();
    run_pal_to(&mut whole, 99);
    assert_eq!(whole.machine().board().peek(0x0080), 0x8000);
    run_pal_to(&mut whole, 100);
    assert_eq!(whole.machine().board().peek(0x0080), 0x0000);
    assert!(
        whole
            .machine()
            .board()
            .voice()
            .unwrap()
            .board()
            .reading_fifo()
    );

    let end = 6_800;
    run_pal_to(&mut whole, end);
    assert!(whole.machine().board().voice().unwrap().speech().standby());
    let expected = hash(&mut whole);

    for cut in [65_u64, 99, 100, 101, 1_500] {
        let mut system = make();
        run_pal_to(&mut system, cut);
        let file = save_file(&system);
        let mut fresh = make();
        load_file(&mut fresh, &file).unwrap();
        run_pal_to(&mut fresh, end);
        assert_eq!(hash(&mut fresh), expected, "PAL voice cut at {cut}");
    }
}

#[test]
fn a_box_of_words_is_not_copied_into_the_state() {
    // The image is launch media: only the RAM of the cartridge is saved.
    let plain: Box<[u16]> = vec![0; 0x2000].into_boxed_slice();
    let cartridge = Cartridge::new(MapDescription::standard(0x2000), plain).unwrap();
    assert!(cartridge.ram().is_none());
    assert_eq!(ram_cartridge().ram().unwrap().len(), 0x200);
}

#[test]
fn intellivoice_speaks_and_continues_identically_across_cuts() {
    // Minimal speech ROM: entry 0 ($1000) jumps to the SPB640 FIFO ($1800).
    let mut speech_rom = vec![0u8; 0x800];
    speech_rom[0] = 0xe1;
    speech_rom[1] = 0x00;

    // Minimal Executive: push a silence(1) + RTS sequence into the FIFO at
    // $0081, load command 0 at $0080, then loop polling $0080 into R1.
    let code: &[u16] = &[
        0x02b8, 0x00f1, // MVII #$00F1, R0 (SILENCE 1 in low byte)
        0x0240, 0x0081, // MVO R0, $0081
        0x02b8, 0x0000, // MVII #$0000, R0 (RTS)
        0x0240, 0x0081, // MVO R0, $0081
        0x0240, 0x0080, // MVO R0, $0080 (ALD = 0 -> JMP $1800)
        0x0281, 0x0080, // loop: MVI $0080, R1
        0x0220, 0x0003, // B loop
    ];
    let mut executive = vec![0u16; 4096];
    executive[..code.len()].copy_from_slice(code);
    let fw = Firmware {
        executive: executive.into_boxed_slice(),
        grom: vec![0; 2048].into_boxed_slice(),
        extension: None,
        ecs_rom: None,
    };
    let profile = BoardProfile {
        voice: true,
        ..PROFILE
    };
    let make = || {
        Intellivision::power_on_with_units(
            profile,
            fw.clone(),
            Units {
                cartridge: None,
                speech_rom: Some(speech_rom.clone().into_boxed_slice()),
            },
            NonZeroU64::MIN,
        )
        .unwrap()
    };

    let end = 6_200;
    let mut whole = make();
    // Right after ALD write (cycle 65) the speech chip is still waiting for its
    // first 10 kHz sample (cycle 90), so $0080 reads busy ($8000).
    run_to(&mut whole, 65);
    assert_eq!(whole.machine().board().peek(0x0080), 0x8000);
    // After the first sample fires (cycle 90), ALD is consumed and the chip
    // has jumped into the FIFO and is active (not standby).
    run_to(&mut whole, 120);
    assert_eq!(whole.machine().board().peek(0x0080), 0x0000);
    let voice = whole.machine().board().voice().unwrap();
    assert!(voice.board().reading_fifo());
    assert!(!voice.speech().standby());

    run_to(&mut whole, end);
    assert!(whole.machine().board().voice().unwrap().speech().standby());
    let expected = hash(&mut whole);

    // Verify cut-invariance across the first speech sample boundary (cycles
    // 88..=92) and mid-phrase.
    for cut in [65, 88, 89, 90, 91, 120, 1_500] {
        let mut system = make();
        run_to(&mut system, cut);
        let at_cut = hash(&mut system);
        let mut slot = system.slot();
        system.save(&mut slot).unwrap();
        let file = save_file(&system);
        run_to(&mut system, end);
        assert_eq!(hash(&mut system), expected, "stopped at {cut}");

        system.load(&mut slot).unwrap();
        assert_eq!(hash(&mut system), at_cut);
        run_to(&mut system, end);
        assert_eq!(hash(&mut system), expected, "slot at {cut}");

        let mut fresh = make();
        load_file(&mut fresh, &file).unwrap();
        assert_eq!(fresh.cut(), Time::md(cut * NTSC_TICKS_PER_CYCLE));
        run_to(&mut fresh, end);
        assert_eq!(hash(&mut fresh), expected, "file at {cut}");
    }

    // Power-cycle preserves the attached Intellivoice unit and its ROM.
    let mut cycled = Intellivision::power_cycle(&whole, NonZeroU64::MIN).unwrap();
    assert!(cycled.machine().board().voice().is_some());
    assert_eq!(hash(&mut cycled), hash(&mut make()));
}

#[test]
fn ecs_keyboard_contacts_restore_at_a_positional_cut() {
    use top_state::Form;

    let mut system = power_on(ram_cartridge());
    assert!(system.intv_connect_ecs(EcsInput::Computer).is_err());
    assert!(system.intv_set_ecs_keys(0).is_err());
    let mut fw = firmware();
    fw.ecs_rom = Some(vec![0; crate::ECS_ROM_WORDS].into());
    let profile = BoardProfile {
        ecs: true,
        ..PROFILE
    };
    let mut fitted = Intellivision::power_on(profile, fw, None, NonZeroU64::MIN).unwrap();
    assert!(fitted.intv_set_ecs_keys(1).is_err());
    fitted.intv_connect_ecs(EcsInput::Computer).unwrap();
    assert!(fitted.intv_set_controller(2, Contacts::RELEASED).is_err());
    let keys = (1 << 55) | (1 << 4);
    fitted.intv_set_ecs_keys(keys).unwrap();
    let before = hash(&mut fitted);
    assert!(fitted.intv_set_ecs_keys(1 << 7).is_err());
    assert_eq!(hash(&mut fitted), before);

    let mut wire = vec![0; top_state::size_bound(fitted.state())];
    let mut scratch = fitted.state_scratch();
    top_state::encode(fitted.state(), Form::Positional, &mut wire, &mut scratch).unwrap();
    fitted.intv_connect_ecs(EcsInput::Music).unwrap();
    assert!(fitted.intv_set_ecs_keys(keys).is_err());
    fitted
        .access(&owner::KEY)
        .replace_state(|state| top_state::decode(state, Form::Positional, &wire, &mut scratch))
        .unwrap();
    assert_eq!(
        fitted.machine().board().ecs_input(),
        Some((EcsInput::Computer, keys))
    );
    assert_eq!(hash(&mut fitted), before);
}

#[test]
fn ecs_ram_pages_and_psg_survive_both_codecs_alongside_speech() {
    use top_state::Form;

    let boot = |rom_word| {
        let mut fw = firmware();
        let program = [
            0x0001, 0x02b9, 0xff, 0x2f, // SDBD / MVII #$2FFF, R1
            0x0001, 0x02b8, 0x51, 0x2a,   // SDBD / MVII #$2A51, R0
            0x0248, // MVO@ R0, R1
            0x02b8, 7, 0x0240, 0x00f0, // period 7
            0x02b8, 0x3e, 0x0240, 0x00f8, // tone A
            0x02b8, 15, 0x0240, 0x00fb, // maximum level
            0x0220, 1, // B to itself
        ];
        fw.executive[..program.len()].copy_from_slice(&program);
        fw.ecs_rom = Some(vec![rom_word; crate::ECS_ROM_WORDS].into());
        let profile = BoardProfile {
            ecs: true,
            voice: true,
            ..PROFILE
        };
        let units = Units {
            cartridge: Some(ram_cartridge()),
            speech_rom: Some(vec![0; 2048].into()),
        };
        Intellivision::power_on_with_units(profile, fw, units, NonZeroU64::MIN).unwrap()
    };
    let mut system = boot(0x221);
    let mut held = Contacts::RELEASED;
    held.set_key(Key::One, true);
    system.intv_set_controller(3, held).unwrap();
    assert!(system.intv_set_controller(4, held).is_err());
    system
        .intv_write_ram(&[(0x47ff, 0x1234), (0x9000, 7)])
        .unwrap();
    run_to(&mut system, 1003);
    let board = system.machine().board();
    assert_eq!(board.peek(0x2000), 0x221);
    assert_eq!(board.peek(0x00fe), 0x7e);
    assert_eq!(board.peek(0x00f0), 7);
    assert_eq!(board.peek(0x47ff), 0x34);
    assert!(system.intv_write_ram(&[(0x47ff, 1), (0x2000, 2)]).is_err());
    assert_eq!(system.machine().board().peek(0x47ff), 0x34);

    let at_cut = hash(&mut system);
    let file = save_file(&system);
    let mut wire = vec![0; top_state::size_bound(system.state())];
    let mut scratch = system.state_scratch();
    top_state::encode(system.state(), Form::Positional, &mut wire, &mut scratch).unwrap();
    run_to(&mut system, 4000);
    let end = hash(&mut system);
    let mut restored = boot(0x221);
    load_file(&mut restored, &file).unwrap();
    assert_eq!(hash(&mut restored), at_cut);
    run_to(&mut restored, 4000);
    assert_eq!(hash(&mut restored), end);
    restored
        .access(&owner::KEY)
        .replace_state(|state| top_state::decode(state, Form::Positional, &wire, &mut scratch))
        .unwrap();
    assert_eq!(hash(&mut restored), at_cut);
    run_to(&mut restored, 4000);
    assert_eq!(hash(&mut restored), end);

    let mut foreign = boot(0x222);
    let cold = hash(&mut foreign);
    assert!(load_file(&mut foreign, &file).is_err());
    assert_eq!(hash(&mut foreign), cold);
    let mut cycled = Intellivision::power_cycle(&system, NonZeroU64::MIN).unwrap();
    assert_eq!(hash(&mut cycled), hash(&mut boot(0x221)));
}
