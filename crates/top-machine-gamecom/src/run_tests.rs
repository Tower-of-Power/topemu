// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: runs, faults, saved states and host access.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::{Play, RunOutcome, System};
use top_state::{Slot, StateHash, file::Directory};
use top_time::Time;

use super::{
    tests::{LINE, Log, PICTURE, WAIT, WARM_UP, media, sample_player, set},
    *,
};

fn power_on(media: Media) -> System<Gamecom> {
    Gamecom::power_on(Model::Original, media, NonZeroU64::MIN).unwrap()
}

fn run_to(system: &mut System<Gamecom>, tick: u64) -> Log {
    let mut recovery = system.slot();
    let mut log = Log::default();
    let at = Time::gamecom(tick);
    assert_eq!(
        system.run_gamecom_with_output(&mut Play, at, &mut recovery, &mut log),
        RunOutcome::Reached(at)
    );
    log
}

fn hash(system: &mut System<Gamecom>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

#[test]
fn gamecom_run_paths_share_cut_bounds_and_reject_without_output() {
    let mut system = power_on(media(&WAIT, &[]));
    let mut slot = system.slot();
    let odd = Time::gamecom(675);
    assert_eq!(
        system.run_until(&mut Play, odd, &mut slot),
        RunOutcome::Reached(odd)
    );
    assert_eq!(system.machine().now(), Time::gamecom(676));
    let before = hash(&mut system);
    let history = system.history_stamp();
    let mut log = Log::default();
    for target in [
        Time::odyssey2(675),
        Time::psx(676),
        Time::gamecom(674),
        Time::gamecom(GamecomTimebase::HORIZON),
        Time::gamecom(u64::MAX),
    ] {
        assert_eq!(
            system.run_until(&mut Play, target, &mut slot),
            RunOutcome::InvalidTarget
        );
        assert_eq!(
            system.run_gamecom_with_output(&mut Play, target, &mut slot, &mut log),
            RunOutcome::InvalidTarget
        );
        assert_eq!(system.cut(), odd);
        assert_eq!(hash(&mut system), before);
        assert!(system.history_stamp() == history);
        assert_eq!(log, Log::default());
    }
    assert_eq!(
        system.run_gamecom_with_output(&mut Play, odd, &mut slot, &mut log),
        RunOutcome::Reached(odd)
    );
    assert_eq!(log, Log::default());
}

/// A picture, wave 0 and the clock timer, with the core in HALT.
fn wave_player() -> Media {
    let program = [
        set(0x31, 0x07).as_slice(),
        &set(0x32, 0x27),
        &set(0x30, 0x80),
        &set(0x60, 0x10),
        &set(0x61, 0x32),
        &set(0x47, 200),
        &set(0x42, 31),
        &set(0x40, 0x81),
        &set(0x54, 0x80),
        &set(0x10, 0x01),
        &WAIT,
    ]
    .concat();
    media(&program, &[])
}

/// The kernel run gives what the plain run loop gives, with or without a
/// receiver.
#[test]
fn kernel_run_matches_the_plain_loop() {
    let end = WARM_UP + PICTURE + 1_001;
    for images in [sample_player(), wave_player()] {
        let mut plain = Machine::new(Model::Original, images.clone()).unwrap();
        let mut expected = Log::default();
        plain.run_until(end, &mut expected).unwrap();
        assert!(!expected.sounds.is_empty());

        let mut system = power_on(images.clone());
        assert_eq!(run_to(&mut system, end), expected);
        assert_eq!(system.machine().now(), plain.now());

        let mut silent = power_on(images);
        let mut recovery = silent.slot();
        let at = Time::gamecom(end);
        assert_eq!(
            silent.run_until(&mut Play, at, &mut recovery),
            RunOutcome::Reached(at)
        );
        assert_eq!(hash(&mut silent), hash(&mut system));
    }
}

/// Note 13. Encode the contradiction with intact checksums and the right
/// launch identity so that each reader must reach scalar validation.
#[test]
fn pending_prefetch_with_internal_rom_is_rejected_before_restore() {
    use top_state::{StateError, file};

    let mut system = power_on(media(&WAIT, &[]));
    let set_prefetch = |system: &mut System<Gamecom>, pending| {
        system
            .access(&run::owner::KEY)
            .edit(|machine| {
                machine.board.memory.registers.mmu.boot_prefetch = pending;
                Ok::<_, StateError>(((), true))
            })
            .unwrap();
    };
    set_prefetch(&mut system, true);
    let mut slot = system.slot();
    system.save(&mut slot).unwrap();
    let mut scratch = system.state_scratch();
    let (bytes, entries) = system.gamecom_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let len = system
        .gamecom_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let mut image = vec![0; system.gamecom_positional_len()];
    system.gamecom_encode(&mut image, &mut scratch).unwrap();

    set_prefetch(&mut system, false);
    run_to(&mut system, WARM_UP + 1_000);
    let before = hash(&mut system);
    let history = system.history_stamp();
    let invalid = StateError::InvalidScalar;
    assert_eq!(system.load(&mut slot), Err(invalid));
    assert_eq!(hash(&mut system), before);
    assert_eq!(system.gamecom_decode(&image, &mut scratch), Err(invalid));
    assert_eq!(hash(&mut system), before);
    assert_eq!(
        system.gamecom_load_file(&file[..len], &mut scratch, &mut Directory::new(entries)),
        Err(file::Error::Scalar(invalid))
    );
    assert_eq!(hash(&mut system), before);
    assert!(system.history_stamp() == history);
}

/// Saves at a cut, by slot and by file, then compares both continuations
/// with the run that never stopped.
fn check_cut(images: &Media, cut: u64, end: u64, expected: StateHash) {
    let mut system = power_on(images.clone());
    run_to(&mut system, cut);
    let at_cut = hash(&mut system);
    let mut slot: Slot<Machine> = system.slot();
    system.save(&mut slot).unwrap();
    let mut scratch = system.state_scratch();
    let (bytes, entries) = system.gamecom_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = system
        .gamecom_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let rest = run_to(&mut system, end);
    assert_eq!(hash(&mut system), expected, "stopped at {cut}");

    system.load(&mut slot).unwrap();
    assert_eq!(system.cut(), Time::gamecom(cut));
    assert_eq!(hash(&mut system), at_cut);
    assert_eq!(run_to(&mut system, end), rest);
    assert_eq!(hash(&mut system), expected, "slot at {cut}");

    let mut fresh = power_on(images.clone());
    let mut directory = Directory::new(entries);
    fresh
        .gamecom_load_file(&file[..length], &mut scratch, &mut directory)
        .unwrap();
    assert_eq!(fresh.cut(), Time::gamecom(cut));
    assert_eq!(run_to(&mut fresh, end), rest);
    assert_eq!(hash(&mut fresh), expected, "file at {cut}");

    system.load(&mut slot).unwrap();
    let mut image = vec![0; system.gamecom_positional_len()];
    system.gamecom_encode(&mut image, &mut scratch).unwrap();
    let mut fresh = power_on(images.clone());
    assert_eq!(fresh.gamecom_fingerprint(), system.gamecom_fingerprint());
    fresh.gamecom_decode(&image, &mut scratch).unwrap();
    assert_eq!(run_to(&mut fresh, end), rest);
    assert_eq!(hash(&mut fresh), expected, "image at {cut}");
}

/// ADR-0052, acceptance tests: the cuts fall in the warm-up, inside
/// instructions, in HALT, inside a pass of a wave and between two edges of
/// the sub oscillator.
#[test]
fn a_restored_run_is_the_same_run() {
    let end = WARM_UP + 150_000;
    for images in [sample_player(), wave_player()] {
        let mut whole = power_on(images.clone());
        run_to(&mut whole, end);
        let expected = hash(&mut whole);
        let cuts = [1, 1_000, WARM_UP - 1, WARM_UP, WARM_UP + 1, WARM_UP + 777];
        let later = (1..8).map(|step| WARM_UP + step * 17_389);
        for cut in cuts.into_iter().chain(later) {
            check_cut(&images, cut, end, expected);
        }
    }
}

/// Note 10. MOVW takes nine cycles at main/32. Four reloads fall
/// inside the write, and the fifth still starts on the old schedule.
#[test]
fn wave_reloads_keep_the_old_period_through_movw() {
    let program = [
        set(0x60, 0x21).as_slice(),
        &set(0x61, 0x43),
        &set(0x62, 0x65),
        &set(0x63, 0x07),
        &set(0x42, 1),
        &[0x4b, 0x46, 0, 65], // MOVW SG0T, #65
        &set(0x40, 0x81),
        &[0x4b, 0x46, 1, 1], // MOVW SG0T, #257
        &WAIT,
    ]
    .concat();
    let images = media(&program, &[]);
    let start = WARM_UP + (6 * 6 + 9) * 64;
    let end = start + 1_728;
    let expected = [
        (start, 257),
        (start + 128, 258),
        (start + 256, 259),
        (start + 384, 260),
        (start + 512, 261),
        (start + 640, 262),
        (start + 1_152, 263),
        (start + 1_664, 256),
    ];
    let mut whole = power_on(images.clone());
    assert_eq!(run_to(&mut whole, end).sounds, expected);
    let cut = start + 1;
    let mut split = power_on(images.clone());
    assert_eq!(run_to(&mut split, cut).sounds, expected[..5]);
    assert_eq!(split.machine().now().edge, start + 9 * 64);
    assert_eq!(run_to(&mut split, end).sounds, expected[5..]);
    let final_hash = hash(&mut whole);
    assert_eq!(hash(&mut split), final_hash);
    check_cut(&images, cut, end, final_hash);
}

/// Put one dark pixel in the second page. On each LCD interrupt,
/// increment the DAC, flip the page and return to the HALT loop.
fn lcd_player(vertical: u8) -> Media {
    let program = [
        set(0x31, 0x07).as_slice(),
        &set(0x32, vertical),
        &[0xc1, 0xc0, 0x39, 0x88, 0xc0, 0x00], // MOV R1, #C0h then MOV @C000h, R1
        &set(0x30, 0x80),
        &set(0x40, 0x88),
        &set(0x1d, 0xf0),
        &set(0x10, 1),
        &set(0x1f, 1),
        &WAIT,
    ]
    .concat();
    let handler = [0x08, 0x4e, 0x57, 0x40, 0x30, 0xf9];
    media(&program, &[(0x100e, &[0x10, 0x80]), (0x1080, &handler)])
}

/// Note 11. The reset scan has 100 lines of 160 ticks. The first
/// instruction lengthens the current line without restarting the beam.
#[test]
fn lcd_blank_wakes_halt_and_times_the_dac_and_next_page() {
    let line = WARM_UP / 160 % 100;
    let first = WARM_UP - WARM_UP % 160 + (200 - line) * LINE;
    for model in [Model::Original, Model::PocketPro] {
        let mut system = Gamecom::power_on(model, lcd_player(0x27), NonZeroU64::MIN).unwrap();
        run_to(&mut system, WARM_UP);
        let initial = run_to(&mut system, first);
        assert_eq!(initial.pictures, [first]);
        assert!(initial.sounds.is_empty());
        for (frame, (level, pixel)) in [(2, 4), (4, 0), (6, 4)].into_iter().enumerate() {
            let blank = first + frame as u64 * PICTURE;
            assert_eq!(system.machine().board().memory.registers.peek(0x12) & 1, 1);
            let handler = run_to(&mut system, blank + 1);
            assert_eq!(handler.sounds, [(blank + 4 * 64, level)]);
            assert!(handler.columns.is_empty());
            assert_eq!(system.machine().board().memory.registers.peek(0x12) & 1, 0);
            let next = run_to(&mut system, blank + PICTURE);
            assert!(next.sounds.is_empty());
            assert_eq!(next.pictures, [blank + PICTURE]);
            assert_eq!(next.columns.len(), 200);
            for (x, &(tick, column, top)) in next.columns.iter().enumerate() {
                assert_eq!(tick, blank + (7 + x as u64) * LINE);
                assert_eq!(column, x);
                assert_eq!(top, if x == 0 { pixel } else { 0 });
            }
        }
    }
}

/// Note 11. With zero blank lines, line zero starts a new picture
/// without requesting an interrupt, even with IE0 and PS1 enabled.
#[test]
fn pictures_without_blank_leave_the_lcd_handler_asleep() {
    let mut system = power_on(lcd_player(0x20));
    run_to(&mut system, WARM_UP);
    let log = run_to(&mut system, WARM_UP + 2 * 200 * LINE);
    assert_eq!(log.pictures.len(), 2);
    assert_eq!(log.pictures[1] - log.pictures[0], 200 * LINE);
    assert!(log.sounds.is_empty());
    assert_eq!(
        system.machine().board().cpu.standby(),
        top_sm85::Standby::Halted
    );
    assert_eq!(system.machine().board().memory.registers.peek(0x12) & 1, 0);
}

/// The clock timer keeps the time of the sub oscillator while the program
/// changes the system clock.
#[test]
fn clock_timer_across_a_clock_change() {
    let program = [
        set(0x54, 0x80).as_slice(),
        // Main / 2, then main / 16.
        &set(0x1a, 0xa0),
        &[0xf0],
        &set(0x90, 1),
        &set(0x1a, 0x88),
        &[0xf0],
        &WAIT,
    ]
    .concat();
    let mut system = power_on(media(&program, &[]));
    let end = WARM_UP + 3 * TICKS_PER_SECOND;
    run_to(&mut system, end);
    let registers = system.machine().board().memory.registers;
    // The stopped timer dropped six rounds of 128 periods in the warm-up.
    assert_eq!(registers.clock_timer.read(), 0x83);
    let now = system.machine().now().edge;
    let counted = 3 * 32_768 + u64::from(registers.clock_timer.phase());
    assert_eq!(counted, now / 675 - 6 * 128);
    assert_eq!(u64::from(registers.sub_phase), now % 675);
}

/// Note 6: the run stops where the instruction would start, and nothing of
/// it is in the state.
#[test]
fn unknown_instruction_is_unknown_hardware() {
    let program = [set(0x90, 1).as_slice(), &[0x2d]].concat();
    let mut system = power_on(media(&program, &[]));
    let mut recovery = system.slot();
    let mut cuts = [0; 3];
    for (round, cut) in cuts.iter_mut().enumerate() {
        let at = Time::gamecom(WARM_UP + 10 * LINE);
        let outcome = if round == 1 {
            system.run_until(&mut Play, at, &mut recovery)
        } else {
            system.run_gamecom_with_output(&mut Play, at, &mut recovery, &mut ())
        };
        let RunOutcome::UnknownHardware { cut: stop, .. } = outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(system.cut(), stop);
        assert_eq!(system.machine().now(), stop);
        *cut = stop.edge;
    }
    assert!((WARM_UP + 1..WARM_UP + LINE).contains(&cuts[0]));
    assert_eq!(cuts, [cuts[0]; 3]);
    assert_eq!(system.machine().board().memory.ram.bytes()[0x90], 1);
    assert_eq!(system.machine().board().cpu.registers().pc, 0x1023);
}

#[test]
fn inputs_and_reset_at_a_cut() {
    // P2 is an output and selects the keys before HALT.
    let program = [set(0x22, 0xaa), set(0x16, 0x7f), WAIT].concat();
    let mut system = power_on(media(&program, &[]));
    run_to(&mut system, WARM_UP + 20_000);
    let inputs = Inputs {
        keys: Key::Left.mask(),
        ..Inputs::NONE
    };
    system.gamecom_set_inputs(inputs).unwrap();
    assert_eq!(system.machine().board().memory.inputs, inputs);
    system.gamecom_reset().unwrap();
    run_to(&mut system, 2 * WARM_UP);
    // The keys stay held through the reset, and the warm-up runs again.
    let machine = system.machine();
    assert_eq!(machine.board().memory.inputs, inputs);
    assert_eq!(machine.board().cpu.registers().pc, 0x1020);
}

/// Board input notes 1–3. Each MOV samples the pins at its own step.
/// A change inside the first read affects the next read, even without
/// another select write. Restore both the held inputs and the port latches.
#[test]
fn input_scan_resumes_between_port_reads_on_both_models() {
    let program = [
        set(0x21, 0xa8), // P12..P17 outputs, P10/P11 inputs.
        set(0x22, 0xaa),
        set(0x15, 0xfb), // Column zero.
        set(0x16, 0xff),
        [0x48, 0x14, 0x90], // MOV 90h, P0
        [0x48, 0x15, 0x91], // MOV 91h, P1
        [0x48, 0x14, 0x92],
        set(0x15, 0xff),
        set(0x16, 0x7f), // Main keys.
        [0x48, 0x14, 0x93],
        [0x48, 0x15, 0x94],
        set(0x16, 0xff), // Idle keys.
        [0x48, 0x14, 0x95],
        WAIT,
    ]
    .concat();
    let held = |y| Inputs {
        keys: Key::A.mask() | Key::B.mask() | Key::D.mask(),
        pointer: Pointer {
            x: 0,
            y,
            buttons: STYLUS_DOWN,
            offscreen: false,
        },
    };
    let cut = WARM_UP + 4 * 6 * 64 + 1;
    let end = WARM_UP + 10_000;
    for model in [Model::Original, Model::PocketPro] {
        let mut system = Gamecom::power_on(model, media(&program, &[]), NonZeroU64::MIN).unwrap();
        system.gamecom_set_inputs(held(0)).unwrap();
        run_to(&mut system, cut);
        assert_eq!(system.machine().board().cpu.registers().pc, 0x102f);
        system.gamecom_set_inputs(held(159)).unwrap();
        let mut slot = system.slot();
        system.save(&mut slot).unwrap();

        let finish = |system: &mut System<Gamecom>| {
            run_to(system, end);
            let ram = system.machine().board().memory.ram.bytes();
            assert_eq!(&ram[0x90..=0x95], &[0xfe, 0xf9, 0xff, 0x7f, 0xfe, 0xfd]);
            hash(system)
        };
        let expected = finish(&mut system);
        system.gamecom_set_inputs(Inputs::NONE).unwrap();
        system.gamecom_reset().unwrap();
        system.load(&mut slot).unwrap();
        assert_eq!(finish(&mut system), expected);
    }
}

/// Note 9: a six-cycle MOV spans three whole bits at main/32 with
/// timer 0 matching every two periods. The start bit and all three
/// transitions belong to that same step, even across a kernel cut.
#[test]
fn serial_transmit_keeps_every_edge_inside_the_instruction() {
    let program = [
        set(0x2e, 0x1c), // Transmit and receive, no parity.
        set(0x51, 1),
        set(0x50, 0x80),
        set(0x2b, 0x55),
        WAIT,
    ]
    .concat();
    let images = media(&program, &[]);
    let start = WARM_UP + 3 * 6 * 64;
    let bit = 32 * 2 * TICKS_PER_PERIOD;
    let end = start + 12 * bit;
    let expected: Vec<_> = (0..10).map(|i| (start + i * bit, i % 2 == 1)).collect();
    let mut system = power_on(images.clone());
    assert_eq!(run_to(&mut system, end).serial, expected);
    // Nothing loops back from the output to the idle receiver.
    assert_eq!(system.machine().board().memory.registers.peek(0x2d), 0x02);
    let final_hash = hash(&mut system);
    let cut = start + 1;
    check_cut(&images, cut, end, final_hash);

    let mut split = power_on(images);
    assert_eq!(run_to(&mut split, cut).serial, expected[..4]);
    assert_eq!(run_to(&mut split, end).serial, expected[4..]);
    assert_eq!(hash(&mut split), final_hash);
}

#[test]
fn gamecom_link_rejects_inconsistent_flags_before_loading_the_machine() {
    let program = [set(0x2e, 0x14), set(0x2b, 0x55), WAIT].concat();
    let mut link = LinkedGamecom::new(power_on(media(&program, &[]))).unwrap();
    link.advance(Time::gamecom(WARM_UP + 6 * 64 + 1), &mut Vec::new())
        .unwrap();
    assert!(!link.machine().serial_pins().tx);
    let sending = link.checkpoint().unwrap();
    link.reset().unwrap();
    let reset = link.checkpoint().unwrap();

    // The last pair claims a reset release while the transmitter is low.
    for flags in [[2, 0], [0, 2], [1, 1], [0, 1]] {
        let mut bad = sending.clone();
        let (body, sum) = bad.split_at_mut(sending.len() - 8);
        body[8..10].copy_from_slice(&flags);
        sum.copy_from_slice(&top_state::xxh64(0, body).to_be_bytes());
        assert_eq!(
            link.restore(&bad),
            Err(top_state::StateError::InvalidScalar)
        );
        assert_eq!(link.checkpoint().unwrap(), reset);
    }
}

/// Note 9: drive 52h, least significant bit first. Save halfway through
/// the low start bit, then repeat the same input after a reset and load.
#[test]
fn serial_receive_wakes_halt_and_resumes_mid_frame_on_both_models() {
    let program = [
        set(0x1d, 0xf0),
        set(0x51, 16),
        set(0x50, 0x80),
        set(0x2e, 0x0c), // Receive, no parity.
        set(0x10, 0x08), // UART interrupt only.
        set(0x1f, 1),
        WAIT,
    ]
    .concat();
    // UART vector to MOV R1, URTR and IRET.
    let images = media(
        &program,
        &[(0x1008, &[0x10, 0x80]), (0x1080, &[0xb1, 0x2c, 0xf9])],
    );
    let start = WARM_UP + 4_096;
    let bit = 32 * 16 * 2 * TICKS_PER_PERIOD;
    for model in [Model::Original, Model::PocketPro] {
        let mut system = Gamecom::power_on(model, images.clone(), NonZeroU64::MIN).unwrap();
        run_to(&mut system, start);
        assert_eq!(system.machine().now(), Time::gamecom(start));
        system.gamecom_set_serial_rx(Some(false)).unwrap();
        run_to(&mut system, start + bit / 2);
        let mut slot = system.slot();
        system.save(&mut slot).unwrap();

        let finish = |system: &mut System<Gamecom>| {
            assert!(!system.machine().serial_pins().rx);
            // Data bit 0 is also low, leaving the saved drive in place.
            for i in 1..8 {
                run_to(system, start + (i + 1) * bit);
                system
                    .gamecom_set_serial_rx(Some(0x52 & (1 << i) != 0))
                    .unwrap();
            }
            let stop = start + 9 * bit;
            run_to(system, stop);
            system.gamecom_set_serial_rx(None).unwrap();
            assert_eq!(system.machine().board().memory.registers.peek(0x12) & 8, 0);
            run_to(system, stop + bit / 2);
            let registers = &system.machine().board().memory.registers;
            assert_eq!(registers.peek(0x12) & 8, 8);
            assert_eq!(registers.peek(0x2d), 0x03);
            assert_eq!(registers.peek(0x2c), 0x52);
            run_to(system, stop + 2 * bit);
            let memory = &system.machine().board().memory;
            assert_eq!(memory.ram.bytes()[1], 0x52);
            assert_eq!(memory.registers.peek(0x2d), 0x02);
            assert_eq!(memory.registers.peek(0x12) & 8, 0);
            hash(system)
        };
        let expected = finish(&mut system);
        system.gamecom_reset().unwrap();
        system.load(&mut slot).unwrap();
        assert_eq!(finish(&mut system), expected);
    }
}

/// Saving between the MMU0 write and the following one-byte instruction
/// preserves the pending internal-ROM prefetch across slot, file and
/// positional reloads (issue #4345).
#[test]
fn mmu0_prefetch_survives_savestate_round_trip() {
    // Internal 1020h: MOV 24h, #7; SETC; HALT.
    let program = [set(0x24, 7).as_slice(), &[0xfc, 0xf1]].concat();
    let mut images = media(&program, &[]);
    let mut system_rom = vec![0u8; 0x4_0000];
    // External page 7 at 1023h: CLRC; at 1024h: MOV R1, #55h; HALT.
    system_rom[7 * 0x2000 + 0x1023..][..4].copy_from_slice(&[0xfa, 0xc1, 0x55, 0xf1]);
    images.system_rom = system_rom.into();

    let cut = WARM_UP + 1;
    let end = WARM_UP + 10_000;

    let mut whole = power_on(images.clone());
    run_to(&mut whole, end);
    let expected = hash(&mut whole);
    assert!(!whole.machine().board().memory.registers.mmu.boot_prefetch);
    assert_ne!(
        whole.machine().board().cpu.registers().ps1 & top_sm85::flag::C,
        0
    );
    assert_eq!(whole.machine().board().memory.ram.bytes()[1], 0x55);

    let mut system = power_on(images.clone());
    run_to(&mut system, cut);
    assert!(system.machine().board().memory.registers.mmu.external_boot);
    assert!(system.machine().board().memory.registers.mmu.boot_prefetch);
    assert_eq!(system.machine().board().cpu.registers().pc, 0x1023);

    let mut slot: Slot<Machine> = system.slot();
    system.save(&mut slot).unwrap();
    let mut scratch = system.state_scratch();
    let (bytes, entries) = system.gamecom_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = system
        .gamecom_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let mut image = vec![0; system.gamecom_positional_len()];
    system.gamecom_encode(&mut image, &mut scratch).unwrap();

    // Slot reload.
    system.load(&mut slot).unwrap();
    assert!(system.machine().board().memory.registers.mmu.boot_prefetch);
    run_to(&mut system, end);
    assert_eq!(hash(&mut system), expected);

    // File reload (exercises GCMC v2 and schemas/gamecom.lock).
    let mut from_file = power_on(images.clone());
    let mut directory = Directory::new(entries);
    from_file
        .gamecom_load_file(&file[..length], &mut scratch, &mut directory)
        .unwrap();
    assert!(
        from_file
            .machine()
            .board()
            .memory
            .registers
            .mmu
            .boot_prefetch
    );
    run_to(&mut from_file, end);
    assert_eq!(hash(&mut from_file), expected);

    // Positional image reload.
    let mut from_image = power_on(images);
    from_image.gamecom_decode(&image, &mut scratch).unwrap();
    assert!(
        from_image
            .machine()
            .board()
            .memory
            .registers
            .mmu
            .boot_prefetch
    );
    run_to(&mut from_image, end);
    assert_eq!(hash(&mut from_image), expected);
}
