// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: runs, faults, saved states and host access.

use alloc::vec;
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
    // P2 is an output and selects the keys; the loop copies P0 to 90h.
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
