// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel, checked against its plain run loop and across
//! cuts, with a small program of our own.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use top_cart::vb::Pak;
use top_core::{Play, RunOutcome, System};
use top_state::{StateHash, file::Directory};
use top_time::Time;
use top_v810::{Event, Width};

use crate::{
    CLOCK, LaunchError, VirtualBoy, VirtualBoyExt, bus::PAK_RAM, button, machine::Machine,
};

const ROM_BYTES: usize = 0x400;
/// Register the timer handler counts in.
const INTERRUPTS: usize = 10;

/// The display and drawing are on and the timer interrupts every 2,000
/// clocks. The main loop counts in a word of work RAM, reads the pad, copies
/// the pad byte to pak RAM, multiplies, and writes register 29.
fn busy_rom(bytes: usize) -> Box<[u8]> {
    let main: &[u16] = &[
        0xbc20, 0x0500, // MOVHI 0x0500, r0, r1: work RAM
        0xbc40, 0x0600, // MOVHI 0x0600, r0, r2: pak RAM
        0xbc60, 0x0200, // MOVHI 0x0200, r0, r3: board registers
        0xbc80, 0x0006, // MOVHI 0x0006, r0, r4: video registers
        0xa0a0, 0x0202, // MOVEA 0x0202, r0, r5
        0xd4a4, 0xf822, // ST.H r5, DPCTRL
        0xa0a0, 0x0040, // MOVEA 0x0040, r0, r5
        0xd4a4, 0xf824, // ST.H r5, BRTA
        0xa0a0, 0x0002, // MOVEA 2, r0, r5
        0xd4a4, 0xf842, // ST.H r5, XPCTRL
        0xa0a0, 0x0005, // MOVEA 5, r0, r5
        0xd0a3, 0x0018, // ST.B r5, TLR
        0xd003, 0x001c, // ST.B r0, THR
        0xa0a0, 0x0019, // MOVEA 0x19, r0, r5
        0xd0a3, 0x0020, // ST.B r5, TCR: on, 20 us, interrupt
        0xa100, 0x0003, // MOVEA 3, r0, r8
        0xa0a0, 0x0004, // MOVEA 4, r0, r5
        0x7005, // LDSR r0, PSW: interrupts on
        // Loop, 28 bytes.
        0xccc1, 0x0000, // LD.W 0[r1], r6
        0x44c1, // ADD 1, r6
        0xdcc1, 0x0000, // ST.W r6, 0[r1]
        0xd0a3, 0x0028, // ST.B r5, SCR: read the pad
        0xc0e3, 0x0010, // LD.B SDLR, r7
        0xd0e2, 0x0008, // ST.B r7, 8[r2]
        0xf906, 0x3000, // MPYHW r6, r8
        0x70dd, // LDSR r6, 29
        0x8be4, // BR loop
    ];
    let timer: &[u16] = &[
        0xa120, 0x001d, // MOVEA 0x1d, r0, r9
        0xd123, 0x0020, // ST.B r9, TCR: release the interrupt
        0x4541, // ADD 1, r10
        0x6400, // RETI
    ];
    place(bytes, &[(0, main), (bytes - 0x1f0, timer)])
}

/// The instruction cache writes its image to work RAM and the processor
/// halts. Both halves of every word it writes have clocks before them.
fn dump_rom() -> Box<[u8]> {
    let main: &[u16] = &[
        0xbc20, 0x0500, // MOVHI 0x0500, r0, r1: work RAM
        0xa021, 0x0010, // MOVEA 0x10, r1, r1: dump
        0x7038, // LDSR r1, CHCW
        0x6800, // HALT
    ];
    place(ROM_BYTES, &[(0, main)])
}

/// A pak image with code at these offsets, started by the reset vector.
fn place(bytes: usize, code: &[(usize, &[u16])]) -> Box<[u8]> {
    let reset: (usize, &[u16]) = (bytes - 0x10, &[0xbfe0, 0x0700, 0x181f]); // MOVHI; JMP
    let mut rom = vec![0; bytes].into_boxed_slice();
    for &(at, code) in code.iter().chain([&reset]) {
        for (pair, word) in rom[at..].chunks_exact_mut(2).zip(code) {
            pair.copy_from_slice(&word.to_le_bytes());
        }
    }
    rom
}

pub(crate) fn power_on() -> System<VirtualBoy> {
    insert(busy_rom(ROM_BYTES))
}

fn insert(rom: Box<[u8]>) -> System<VirtualBoy> {
    VirtualBoy::power_on(rom, None, NonZeroU64::MIN).unwrap()
}

/// Runs to the first clock at or after a tick and returns that clock.
fn run_to_tick(system: &mut System<VirtualBoy>, tick: u64) -> u64 {
    let clock = tick.div_ceil(CLOCK);
    let mut recovery = system.slot();
    assert!(matches!(
        system.run_until(&mut Play, Time::pcfx(tick), &mut recovery),
        RunOutcome::Reached(at) if at == Time::pcfx(clock * CLOCK)
    ));
    assert_eq!(system.machine().clock(), clock);
    clock
}

pub(crate) fn run_to(system: &mut System<VirtualBoy>, clock: u64) {
    run_to_tick(system, clock * CLOCK);
}

pub(crate) fn hash(system: &mut System<VirtualBoy>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

fn save_file(system: &System<VirtualBoy>) -> (Vec<u8>, usize) {
    let mut scratch = system.state_scratch();
    let (bytes, entries) = system.vb_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = system.vb_save_file(&mut file, &mut scratch).unwrap();
    file.truncate(length);
    (file, entries)
}

#[test]
fn the_kernel_run_equals_the_plain_loop_wherever_it_stops() {
    let pak = Pak::new(busy_rom(ROM_BYTES), None, PAK_RAM).unwrap();
    let mut plain = Machine::new(pak);
    let mut system = power_on();
    let mut tick = 0;
    // One display frame and the left window of the next, in steps that share
    // no factor with a clock.
    while plain.clock() < 480_000 {
        tick += 9_999_991;
        let clock = run_to_tick(&mut system, tick);
        while plain.clock() < clock {
            plain.step(&mut ());
        }
        let machine = system.machine();
        assert_eq!(machine.scalars(), plain.scalars());
        assert_eq!(
            machine.parts().board.ram().bytes(),
            plain.parts().board.ram().bytes()
        );
        assert_eq!(
            machine.parts().vip.memory().bytes(),
            plain.parts().vip.memory().bytes()
        );
        assert_eq!(
            machine.parts().pak.ram().unwrap().bytes(),
            plain.parts().pak.ram().unwrap().bytes()
        );
    }
    // The program did what it is for.
    let machine = system.machine();
    assert!(machine.cpu().registers()[INTERRUPTS] > 100);
    let count = machine.parts().read_half(0x0500_0000);
    assert!(count > 100);
    let written = u16::try_from(machine.cpu().system_register(29)).unwrap();
    assert!(count.abs_diff(written) <= 1);
    assert_ne!(machine.parts().read_byte(0x0600_0008), 0);
    assert!(machine.parts().vip.state().displaying);
}

/// Saves at a cut, by slot and by file, and compares both continuations with
/// the run that never stopped.
fn check_cuts(rom: &[u8], cuts: &[u64], end: u64) {
    let mut whole = insert(rom.into());
    run_to(&mut whole, end);
    let expected = hash(&mut whole);
    let mut system = insert(rom.into());
    for &cut in cuts {
        run_to(&mut system, cut);
        let at_cut = hash(&mut system);
        let mut slot = system.slot();
        system.save(&mut slot).unwrap();
        let (file, entries) = save_file(&system);
        run_to(&mut system, end);
        assert_eq!(hash(&mut system), expected, "stopped at {cut}");

        let mut fresh = insert(rom.into());
        let mut scratch = fresh.state_scratch();
        fresh
            .vb_load_file(&file, &mut scratch, &mut Directory::new(entries))
            .unwrap();
        assert_eq!(fresh.cut(), Time::pcfx(cut * CLOCK));
        assert_eq!(hash(&mut fresh), at_cut);
        run_to(&mut fresh, end);
        assert_eq!(hash(&mut fresh), expected, "file at {cut}");

        // The next cut goes on from here.
        system.load(&mut slot).unwrap();
        assert_eq!(hash(&mut system), at_cut);
    }
}

/// The clocks up to `end` where a cut falls between the two halves of a word.
fn cuts_between_halves(rom: Box<[u8]>, end: u64) -> Vec<u64> {
    let mut machine = Machine::new(Pak::new(rom, None, PAK_RAM).unwrap());
    let (mut cuts, mut low) = (Vec::new(), 0);
    while machine.clock() < end {
        let clock = machine.clock();
        let Event::Request(beat) = machine.step(&mut ()) else {
            continue;
        };
        if beat.logical_width != Width::Word {
            continue;
        }
        if beat.address == beat.logical_address {
            low = clock;
        } else {
            cuts.extend(low + 1..=clock);
        }
    }
    cuts
}

#[test]
fn every_clock_around_an_interrupt_restores_identically() {
    let mut probe = power_on();
    let mut clock = 3_000;
    run_to(&mut probe, clock);
    let before = probe.machine().cpu().registers()[INTERRUPTS];
    while probe.machine().cpu().registers()[INTERRUPTS] == before {
        clock += 1;
        run_to(&mut probe, clock);
    }
    let start = clock - 100;
    let cuts: Vec<u64> = (start..start + 200).collect();

    // The halves of a load or a store move at one clock.
    assert!(cuts_between_halves(busy_rom(ROM_BYTES), start + 200).is_empty());
    // The window has a cut inside a pad read and one inside the handler.
    let mut probe = power_on();
    let (mut pad, mut handler) = (0, 0);
    for &cut in &cuts {
        run_to(&mut probe, cut);
        let machine = probe.machine();
        pad += u32::from(machine.parts().board.pad.clocks_to_end().is_some());
        handler += u32::from(machine.cpu().system_register(5) & top_v810::psw::EP != 0);
    }
    assert!(pad > 0 && handler > 0, "{pad} {handler}");
    check_cuts(&busy_rom(ROM_BYTES), &cuts, start + 400);
}

#[test]
fn cuts_between_the_halves_of_a_word_restore_identically() {
    let between = cuts_between_halves(dump_rom(), 3_000);
    assert!(between.len() > 100);
    let start = between[0] - 10;
    let cuts: Vec<u64> = (start..start + 60).collect();
    check_cuts(&dump_rom(), &cuts, start + 200);
}

#[test]
fn cuts_inside_drawing_and_the_eye_window_restore_identically() {
    let mut probe = power_on();
    // The second frame draws and shows. Its left window opens at 460,000.
    let cuts = [
        400_000, 400_001, 404_479, 404_480, 460_000, 460_001, 460_777,
    ];
    let (mut drawing, mut showing) = (0, 0);
    for cut in cuts {
        run_to(&mut probe, cut);
        let video = probe.machine().parts().vip.state();
        drawing += u32::from(video.drawing_busy);
        showing += u32::from(video.column > 0 && video.column < top_vip::WIDTH);
    }
    assert!(drawing > 1 && showing > 1);
    check_cuts(&busy_rom(ROM_BYTES), &cuts, 461_500);
}

#[test]
fn input_and_reset_act_at_the_cut() {
    let mut system = power_on();
    run_to(&mut system, 5_000);
    let idle = hash(&mut system);
    // The pad drives the signature bit itself.
    system.vb_set_buttons(button::SIGNATURE).unwrap();
    assert_eq!(hash(&mut system), idle);
    system.vb_set_buttons(button::A).unwrap();
    assert_ne!(hash(&mut system), idle);
    run_to(&mut system, 40_000);
    let machine = system.machine();
    assert_eq!(
        u16::from(machine.parts().read_byte(0x0600_0008)),
        button::A | button::SIGNATURE
    );

    system.vb_reset().unwrap();
    let after = hash(&mut system);
    // A state saved right after the reset restores.
    let (file, entries) = save_file(&system);
    let mut fresh = power_on();
    let mut scratch = fresh.state_scratch();
    fresh
        .vb_load_file(&file, &mut scratch, &mut Directory::new(entries))
        .unwrap();
    assert_eq!(hash(&mut fresh), after);
    run_to(&mut system, 40_010);
    assert!(system.machine().cpu().system_register(5) & top_v810::psw::NP != 0);
}

#[test]
fn a_state_of_another_pak_is_refused() {
    let mut system = power_on();
    run_to(&mut system, 1_000);
    let (file, entries) = save_file(&system);
    let others = [
        (2 * ROM_BYTES, None),
        (ROM_BYTES, Some(0)),
        (ROM_BYTES, Some(0x4000)),
    ];
    for (rom_bytes, ram_bytes) in others {
        let rom = busy_rom(rom_bytes);
        let mut other = VirtualBoy::power_on(rom, ram_bytes, NonZeroU64::MIN).unwrap();
        let before = hash(&mut other);
        let mut scratch = other.state_scratch();
        assert!(
            other
                .vb_load_file(&file, &mut scratch, &mut Directory::new(entries))
                .is_err()
        );
        assert_eq!(hash(&mut other), before);
    }
}

#[test]
fn what_cannot_run_is_refused() {
    let odd = VirtualBoy::power_on(vec![0; 0x401].into(), None, NonZeroU64::MIN);
    assert!(matches!(odd, Err(LaunchError::Pak(_))));
    let mut system = power_on();
    let mut recovery = system.slot();
    for target in [Time::md(CLOCK), Time::pcfx(u64::MAX)] {
        assert!(matches!(
            system.run_until(&mut Play, target, &mut recovery),
            RunOutcome::InvalidTarget
        ));
    }
}

#[test]
fn halted_cpu_with_vip_timer_and_vsu_matches_plain_step() {
    let main: &[u16] = &[
        0xbc60, 0x0200, // MOVHI 0x0200, r0, r3: board registers
        0xbc80, 0x0006, // MOVHI 0x0006, r0, r4: video registers
        0xbcc0, 0x0100, // MOVHI 0x0100, r0, r6: VSU registers
        // VSU wave 0 step 0..3 and channel 0 enabled
        0xa0a0, 0x0020, // MOVEA 0x20, r0, r5
        0xd0a6, 0x0000, // ST.B r5, wave0[0]
        0xa0a0, 0x00ee, // MOVEA 0xee, r0, r5
        0xd0a6, 0x0404, // ST.B r5, S1LRV
        0xa0a0, 0x0005, // MOVEA 5, r0, r5
        0xd0a6, 0x040c, // ST.B r5, S1FQH
        0xa0a0, 0x00f0, // MOVEA 0xf0, r0, r5
        0xd0a6, 0x0410, // ST.B r5, S1EV0
        0xa0a0, 0x0080, // MOVEA 0x80, r0, r5
        0xd0a6, 0x0400, // ST.B r5, S1INT (enable)
        // VIP display, drawing, and interrupts (FRAMESTART | LFBEND | XPEND)
        0xa0a0, 0x0202, // MOVEA 0x0202, r0, r5
        0xd4a4, 0xf822, // ST.H r5, DPCTRL
        0xa0a0, 0x0002, // MOVEA 2, r0, r5
        0xd4a4, 0xf842, // ST.H r5, XPCTRL
        0xa0a0, 0x4012, // MOVEA 0x4012, r0, r5
        0xd4a4, 0xf802, // ST.H r5, INTENB
        // Timer every 100 us * 10 = 1 ms
        0xa0a0, 0x000a, // MOVEA 10, r0, r5
        0xd0a3, 0x0018, // ST.B r5, TLR
        0xd003, 0x001c, // ST.B r0, THR
        0xa0a0, 0x0009, // MOVEA 0x09, r0, r5: enable + irq, 100 us
        0xd0a3, 0x0020, // ST.B r5, TCR
        0x7005, // LDSR r0, PSW: enable interrupts
        // Halt loop
        0x6800, // HALT
        0x8bfe, // BR -2
    ];
    let timer_irq: &[u16] = &[
        0xa120, 0x000d, // MOVEA 0x0d, r0, r9: clear Z-Stat
        0xd123, 0x0020, // ST.B r9, TCR
        0x4541, // ADD 1, r10
        0x6400, // RETI
    ];
    let vip_irq: &[u16] = &[
        0xa120, 0x4012, // MOVEA 0x4012, r0, r9
        0xd524, 0xf804, // ST.H r9, INTCLR
        0x4561, // ADD 1, r11
        0x6400, // RETI
    ];
    // Timer = level 1 (0xFFFF_FE10 -> ROM_BYTES - 0x1f0), VIP = level 4 (0xFFFF_FE40 -> ROM_BYTES - 0x1c0).
    let rom = place(
        ROM_BYTES,
        &[
            (0, main),
            (ROM_BYTES - 0x1f0, timer_irq),
            (ROM_BYTES - 0x1c0, vip_irq),
        ],
    );
    let pak = Pak::new(rom.clone(), None, PAK_RAM).unwrap();
    let mut plain = Machine::new(pak);
    let mut system = insert(rom);
    let mut tick = 0;
    while plain.clock() < 480_000 {
        tick += 13_333_337;
        let clock = run_to_tick(&mut system, tick);
        while plain.clock() < clock {
            plain.step(&mut ());
        }
        assert_eq!(system.machine().scalars(), plain.scalars());
        assert_eq!(
            system.machine().parts().vip.memory().bytes(),
            plain.parts().vip.memory().bytes()
        );
    }
    assert!(system.machine().cpu().registers()[10] > 10);
    assert!(system.machine().cpu().registers()[11] >= 3);
}
