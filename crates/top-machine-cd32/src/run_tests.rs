// SPDX-License-Identifier: MPL-2.0

use alloc::vec;
use alloc::vec::Vec;

use top_aga::lisa::{BPAGEM, BPL32, SPAGEM, SPR32};
use top_aga::regs::Reg;
use top_aga::slot::{BLTEN, BPLEN, COPEN, DMAEN, SPREN};
use top_core::{Play, RunOutcome};
use top_m68020::ea::Size;
use top_state::Stateful;
use top_time::Cd32Timebase;

use super::*;
use crate::slot;
use crate::testing::{
    STACK, START, console, launch, open_read, open_write, program, store, write_register,
};
use crate::{Buttons, Standard};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

fn system(standard: Standard) -> System<Cd32> {
    Cd32::power_on(launch(standard), INSTANCE).unwrap()
}

fn run(system: &mut System<Cd32>, target: Time) {
    let mut recovery = system.slot();
    assert_eq!(
        system.run_until(&mut Play, target, &mut recovery),
        RunOutcome::Reached(target)
    );
}

fn hashes(machine: &Machine) -> Vec<u64> {
    let mut hashes = Vec::new();
    Machine::scalar_instances(&machine.scalars(), |_, _, hash| hashes.push(hash));
    hashes.push(xxh64(0, machine.chip_ram()));
    hashes.push(xxh64(0, machine.save_bytes()));
    hashes
}

/// Cut after the first three bytes of an unaligned Chip RAM long,
/// then compare execution from a fresh machine loaded from the file.
fn resume_split_long(standard: Standard, code: &[u16], write: bool) -> System<Cd32> {
    let boot = || {
        let mut image = launch(standard);
        program(&mut image, 0x100, code);
        Cd32::power_on(image, INSTANCE).unwrap()
    };
    let mut first = boot();
    let clock = first.machine().time().colour_clock();
    let mut recovery = first.slot();
    for step in 1..=128 {
        let target = Time::cd32(step * clock);
        assert_eq!(
            first.run_until(&mut Play, target, &mut recovery),
            RunOutcome::Reached(target)
        );
        if first.machine().cpu().bus.transfer.is_some_and(|t| {
            t.size == 4 && t.write == write && t.address == 0x0010_0104 && t.bytes_left == 1
        }) {
            break;
        }
    }
    let transfer = first.machine().cpu().bus.transfer.unwrap();
    assert_eq!(transfer.size, 4);
    assert_eq!((transfer.address, transfer.bytes_left), (0x0010_0104, 1));
    assert_eq!(transfer.write, write);
    assert_eq!(
        &first.machine().chip_ram()[0x10_0101..0x10_0104],
        &[0x89, 0xAB, 0xCD]
    );

    let mut scratch = first.state_scratch();
    let (bytes, entries) = first.cd32_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = first.cd32_save_file(&mut file, &mut scratch).unwrap();
    let mut second = boot();
    second
        .cd32_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
        .unwrap();
    assert_eq!(second.machine().cpu(), first.machine().cpu());
    let end = Time::cd32(256 * clock);
    run(&mut first, end);
    run(&mut second, end);
    assert_eq!(hashes(first.machine()), hashes(second.machine()));
    assert!(second.machine().cpu().registers.stopped);
    second
}

#[test]
fn a_split_movem_resumes_in_chip_ram_across_a_state_file() {
    let code = [
        0x207C, 0x0010, 0x0101, // MOVEA.L #$100101,A0
        0x203C, 0x89AB, 0xCDEF, // MOVE.L #$89ABCDEF,D0
        0x72FE, // MOVEQ #-2,D1
        0x48D0, 3, // MOVEM.L D0-D1,(A0)
        0x4CD8, 12, // MOVEM.L (A0)+,D2-D3
        0x4E72, 0x2700, // STOP #$2700
    ];
    for standard in [Standard::Pal, Standard::Ntsc] {
        let second = resume_split_long(standard, &code, true);
        let regs = &second.machine().cpu().registers;
        assert_eq!(regs.a[0], 0x0010_0109);
        assert_eq!(regs.d[2..4], [0x89AB_CDEF, 0xFFFF_FFFE]);
    }
}

#[test]
fn arithmetic_resumes_a_split_read_and_propagates_the_carry_in_chip_ram() {
    let code = [
        0x207C, 0x0010, 0x0101, // MOVEA.L #$100101,A0
        0x20BC, 0x89AB, 0xCDEF, // MOVE.L #$89ABCDEF,(A0)
        0x0698, 0x7654, 0x3211, // ADDI.L #$76543211,(A0)+
        0x42C1, // MOVE CCR,D1
        0x9783, // SUBX.L D3,D3
        0x4E72, 0x2700, // STOP #$2700
    ];
    for standard in [Standard::Pal, Standard::Ntsc] {
        let second = resume_split_long(standard, &code, false);
        let regs = &second.machine().cpu().registers;
        assert_eq!(regs.a[0], 0x0010_0105);
        assert_eq!(regs.d[1], 0x15); // X, Z and C
        assert_eq!(regs.d[3], u32::MAX);
        assert_eq!(&second.machine().chip_ram()[0x10_0101..0x10_0105], &[0; 4]);
    }
}

#[test]
fn logical_write_resumes_in_chip_ram_and_rotates_through_extend() {
    let code = [
        0x207C, 0x0010, 0x0101, // MOVEA.L #$100101,A0
        0x30BC, 0x7654, // MOVE.W #$7654,(A0)
        0x317C, 0x3210, 2, // MOVE.W #$3210,2(A0)
        0x0A98, 0xFFFF, 0xFFFF, // EORI.L #$FFFFFFFF,(A0)+
        0xE5E0, // ROXL.W -(A0)
        0x42C1, // MOVE CCR,D1
        0xE290, // ROXR.L #1,D2
        0x4E72, 0x2700, // STOP #$2700
    ];
    for standard in [Standard::Pal, Standard::Ntsc] {
        let second = resume_split_long(standard, &code, true);
        let regs = &second.machine().cpu().registers;
        assert_eq!(regs.a[0], 0x0010_0103);
        assert_eq!(regs.d[1], 0x19); // X, N and C
        assert_eq!(regs.d[2], 0x8000_0000);
        assert_eq!(
            &second.machine().chip_ram()[0x10_0101..0x10_0105],
            &[0x89, 0xAB, 0x9B, 0xDE]
        );
    }
}

/// The test program enables interrupts, sleeps, then marks its return in D0.
/// The handler records its mask in D1 and clears VERTB with a byte write
/// (both lanes see $20, crate notes 3 and 4). No host-injected bus cycles.
fn vertical_blank_system(standard: Standard) -> System<Cd32> {
    let mut image = launch(standard);
    program(
        &mut image,
        0x100,
        &[
            0x50F9, 0x00DF, 0xF09A, // ST INTENA
            0x4E72, 0x2000, // STOP #$2000
            0x50C0, // ST D0
            0x4E72, 0x2700, // STOP #$2700
        ],
    );
    program(&mut image, 27 * 4, &[0x00F8, 0x0200]);
    program(
        &mut image,
        0x200,
        &[
            0x40C1, // MOVE SR,D1
            0x08F9, 5, 0x00DF, 0xF09C, // BSET #5,INTREQ
            0x4E73, // RTE
        ],
    );
    Cd32::power_on(image, INSTANCE).unwrap()
}

/// ADR-0057 §4. The first line-zero strobe wakes STOP. Cut with one
/// clock of the acknowledge left, before the first stack write.
#[test]
fn vertical_blank_autovectors_and_returns_across_a_saved_acknowledge() {
    for (standard, preceding) in [
        (Standard::Pal, 311 * 227),
        (Standard::Ntsc, 130 * 455 + 227),
    ] {
        let mut first = vertical_blank_system(standard);
        let clock = first.machine().time().colour_clock();
        let at = |step: u64| Time::cd32(step * clock);
        run(&mut first, at(preceding + 1));
        let cpu = first.machine().cpu();
        assert!(cpu.registers.stopped);
        assert_eq!(cpu.registers.pc, START + 10);
        assert_eq!(first.machine().interrupt_level(), 0);

        run(&mut first, at(preceding + 2));
        let machine = first.machine();
        let cpu = machine.cpu();
        assert_eq!(machine.interrupt_level(), 3);
        assert!(!cpu.registers.stopped);
        assert_eq!(cpu.registers.a[7], STACK);
        let ack = cpu.bus.transfer.unwrap();
        assert_eq!(ack.function_code, top_m68020::bus::FC_CPU);
        assert_eq!(ack.driven_address(), 0x00FF_FFF7);
        assert_eq!(ack.clocks_left, 1);
        assert!(!machine.alice().access.open);

        let mut scratch = first.state_scratch();
        let (bytes, entries) = first.cd32_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let length = first.cd32_save_file(&mut file, &mut scratch).unwrap();
        let mut second = vertical_blank_system(standard);
        second
            .cd32_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
            .unwrap();
        assert_eq!(second.machine().cpu().bus.transfer, Some(ack));
        run(&mut first, at(preceding + 3));
        assert_eq!(first.machine().interrupt_level(), 3);
        assert_eq!(first.machine().cpu().pending.vector, 27);
        run(&mut first, at(preceding + 128));
        run(&mut second, at(preceding + 128));
        assert_eq!(hashes(first.machine()), hashes(second.machine()));
        let machine = second.machine();
        assert_eq!(machine.interrupt_level(), 0);
        let regs = &machine.cpu().registers;
        assert_eq!((regs.d[0], regs.d[1]), (0xFF, 0x2300));
        assert_eq!((regs.pc, regs.a[7]), (START + 16, STACK));
        assert!(regs.stopped);
        let sp = STACK as usize;
        assert_eq!(
            &machine.chip_ram()[sp - 8..sp],
            &[0x20, 0, 0, 0xF8, 1, 0x0A, 0, 0x6C]
        );
    }
}

/// Copies the saved form into a new console.
fn restored(machine: &Machine, standard: Standard) -> Machine {
    let scalars = machine.scalars();
    assert_eq!(Machine::validate(&scalars, &machine.params), Ok(()));
    let mut other = Machine::new(launch(standard)).unwrap();
    other.load_scalars(&scalars);
    let mut blocks = Vec::new();
    machine.blocks(|block| blocks.push(block.bytes().to_vec()));
    let mut blocks = blocks.into_iter();
    other.blocks_mut(|block| assert!(block.write(0, &blocks.next().unwrap())));
    other
}

/// At the line boundary Paula has surrendered its audio request to Alice.
/// A restore must keep both the request and its pointer reload until grant.
#[test]
fn latched_dma_requests_resume_once_in_their_original_slots() {
    use top_aga::slot::{AUD0EN, DSKEN, Owner};
    use top_paula::{ADK_FAST, INT_DSKBLK, SET_CLR};

    let mut machine = console(Standard::Pal);
    for (reg, value) in [
        (Reg::AUD0LCL, 0x4000),
        (Reg::AUD0LEN, 2),
        (Reg::DSKPTL, 0x5000),
        (Reg::ADKCON, SET_CLR | ADK_FAST),
        (Reg::DMACON, SET_CLR | DMAEN | DSKEN | AUD0EN),
        (Reg::DSKLEN, 0x8002),
        (Reg::DSKLEN, 0x8002),
    ] {
        write_register(&mut machine, reg, value);
    }
    for _ in 0..227 {
        slot::step(&mut machine);
        if machine.alice.counter.clock == 0 {
            break;
        }
    }
    assert_eq!(machine.alice.dma.audio_restarts, 1);
    assert!(!machine.paula.audio[0].request);
    assert_eq!(machine.alice.dma.disk_slots, 0b110);
    let mut copy = restored(&machine, Standard::Pal);
    let mut grants = Vec::new();
    for clock in 1..=20 {
        let owner = slot::step(&mut machine);
        assert_eq!(slot::step(&mut copy), owner);
        if matches!(owner, Owner::Disk | Owner::Audio(_)) {
            grants.push((clock, owner));
        }
    }
    assert_eq!(
        grants,
        [(12, Owner::Disk), (14, Owner::Disk), (16, Owner::Audio(0))]
    );
    assert_eq!(copy.alice.dma.audio_pointer[0], 0x4000);
    assert_eq!(copy.alice.dma.disk_pointer, 0x5004);
    assert_ne!(copy.paula.intreq & INT_DSKBLK, 0);
    assert_eq!(hashes(&machine), hashes(&copy));
}

/// Transfers of the processor to every kind of unit, over a Copper list that
/// waits and a blit. The next one opens in the step after the end of the last.
fn drive(machine: &mut Machine, index: &mut usize) {
    if machine.cpu.bus.transfer.is_none() {
        match *index % 8 {
            0 => open_write(machine, 0x0010_0003, Size::Long, 0x1234_5678),
            1 => open_read(machine, 0x00BF_ED01, Size::Byte),
            2 => open_read(machine, 0x0010_0001, Size::Long),
            3 => open_write(machine, 0x00DF_F180, Size::Long, 0x0123_0456),
            4 => open_read(machine, 0x00F8_0101, Size::Long),
            5 => open_write(machine, 0x00BF_D400, Size::Word, 0x5500),
            6 => open_read(machine, 0x00B8_0030, Size::Long),
            _ => open_write(machine, 0x00DF_F058, Size::Word, 0x0044),
        }
        *index += 1;
    }
    slot::step(machine);
}

/// ADR-0057, acceptance tests: a cut inside a transfer, between its parts,
/// while it waits for a slot or for the E clock, inside a blit and at a wait of
/// the Copper.
#[test]
fn a_run_goes_on_from_any_cut() {
    const STEPS: usize = 400;
    for standard in [Standard::Pal, Standard::Ntsc] {
        let mut machine = console(standard);
        store(
            &mut machine,
            0x1000,
            &[0x0180, 0x0ABC, 0x0201, 0xFFFE, 0x0182, 7],
        );
        for (reg, value) in [
            (Reg::COP1LCL, 0x1000),
            (Reg::BLTCON0, 0x09F0),
            (Reg::BLTAPTL, 0x4000),
            (Reg::BLTDPTL, 0x5000),
            (Reg::DMACON, 0x8000 | DMAEN | COPEN | BLTEN),
            (Reg::COPJMP1, 0),
        ] {
            write_register(&mut machine, reg, value);
        }
        let start = restored(&machine, standard);
        let mut expected = Vec::new();
        let mut opened = 0;
        for _ in 0..STEPS {
            drive(&mut machine, &mut opened);
            expected.push(hashes(&machine));
        }
        assert!(opened > 16);
        // Every step starts from a saved copy of the step before it.
        let mut machine = start;
        let mut opened = 0;
        for hash in &expected {
            machine = restored(&machine, standard);
            drive(&mut machine, &mut opened);
            assert_eq!(hashes(&machine), *hash);
        }
    }
}

#[test]
fn a_state_file_restores_the_run() {
    let mut first = system(Standard::Pal);
    let port = DevicePath::port(0);
    first.cd32_plug(port, Some(Device::Pad)).unwrap();
    let held = Held {
        directions: crate::direction::UP,
        buttons: Buttons(Buttons::RED),
    };
    first.cd32_set_held(port, held).unwrap();
    first.cd32_set_save(&[0x5A; 1024]).unwrap();
    // Between two steps, and inside the first transfer.
    run(&mut first, Time::cd32(113_144 + 17));
    let mut scratch = first.state_scratch();
    let (bytes, entries) = first.cd32_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = first.cd32_save_file(&mut file, &mut scratch).unwrap();

    let mut second = system(Standard::Pal);
    let mut directory = Directory::new(entries);
    second
        .cd32_load_file(&file[..length], &mut scratch, &mut directory)
        .unwrap();
    assert_eq!(second.cut(), first.cut());
    let end = Time::cd32(113_144 * 500);
    run(&mut first, end);
    run(&mut second, end);
    assert_eq!(hashes(first.machine()), hashes(second.machine()));
    assert_eq!(second.machine().save_bytes(), [0x5A; 1024]);
    assert_eq!(second.machine().device(port), Some(Device::Pad));

    // The other standard is another console.
    let mut other = system(Standard::Ntsc);
    assert!(
        other
            .cd32_load_file(&file[..length], &mut scratch, &mut directory)
            .is_err()
    );
}

#[test]
fn the_host_gets_an_error_for_what_is_not_there() {
    let mut system = system(Standard::Pal);
    let port = DevicePath::port(0);
    assert_eq!(
        system.cd32_set_held(port, Held::NOTHING),
        Err(HostError::Path)
    );
    system.cd32_plug(port, Some(Device::Mouse)).unwrap();
    assert_eq!(system.cd32_move_mouse(port, [3, -3]), Ok(()));
    system.cd32_plug(port, Some(Device::Pad)).unwrap();
    assert_eq!(system.cd32_move_mouse(port, [3, -3]), Err(HostError::Path));
    assert_eq!(
        system.cd32_plug(DevicePath::port(2), None),
        Err(HostError::Path)
    );
    assert_eq!(system.cd32_set_save(&[0; 100]), Err(HostError::Size));
    run(&mut system, Time::cd32(1_000_000));
    assert_eq!(system.cd32_reset(), Ok(()));
    run(&mut system, Time::cd32(3_000_000));
}

#[test]
fn a_run_does_not_cross_the_horizon() {
    let mut system = system(Standard::Pal);
    let mut recovery = system.slot();
    for target in [
        Time::cd32(Cd32Timebase::HORIZON),
        Time::cd32(u64::MAX),
        Time::md(5),
    ] {
        assert_eq!(
            system.run_until(&mut Play, target, &mut recovery),
            RunOutcome::InvalidTarget
        );
    }
    assert_eq!(system.cut(), Time::cd32(0));
}

/// Wide bit-plane and sprite DMA cut in the middle of an active 64-bit fetch
/// line resumes deterministically after savestate round-trip on PAL and NTSC.
#[test]
fn wide_fmode_dma_restores_deterministically_across_a_state_file() {
    use top_paula::SET_CLR;

    for standard in [Standard::Pal, Standard::Ntsc] {
        let mut machine = console(standard);
        store(
            &mut machine,
            0x2000,
            &[
                0x8140, 0x1111, 0x2222, 0x3333, // POS + pad
                0x8200, 0x4444, 0x5555, 0x6666, // CTL + pad
                0x0123, 0x4567, 0x89AB, 0xCDEF, // line $81 DATA
                0xFEDC, 0xBA98, 0x7654, 0x3210, // line $81 DATB
                0x0000, 0x0000, 0x0000, 0x0000, // line $82 terminator POS
                0x0000, 0x0000, 0x0000, 0x0000, // line $82 terminator CTL
            ],
        );
        store(
            &mut machine,
            0x3000,
            &[
                0xAAAA, 0xBBBB, 0xCCCC, 0xDDDD, 0x1111, 0x2222, 0x3333, 0x4444,
            ],
        );
        for (reg, value) in [
            (Reg::DIWSTRT, 0x8181),
            (Reg::DIWSTOP, 0x82C1),
            (Reg::DDFSTRT, 0x38),
            (Reg::DDFSTOP, 0x58),
            (Reg::BPLCON0, 0x1000),
            (Reg::FMODE, BPL32 | BPAGEM | SPR32 | SPAGEM),
            (Reg::bitplane_pointer_high(0), 0),
            (Reg::bitplane_pointer_low(0), 0x3006),
            (Reg::BPL1MOD, 2),
            (Reg::sprite_pointer_high(0), 0),
            (Reg::sprite_pointer_low(0), 0x2000),
            (Reg::DMACON, SET_CLR | DMAEN | BPLEN | SPREN),
        ] {
            write_register(&mut machine, reg, value);
        }

        // Advance into the middle of active 64-bit bit-plane fetch on line $81
        // (after sprite 0's image slots and plane 0's first fetch at $3F,
        // before plane 0's final modulo fetch at $5F).
        for _ in 0..313 * 228 {
            slot::step(&mut machine);
            if (machine.alice.counter.line, machine.alice.counter.clock) == (0x81, 0x45) {
                break;
            }
        }
        assert_eq!(
            (machine.alice.counter.line, machine.alice.counter.clock),
            (0x81, 0x45)
        );
        assert_eq!(machine.lisa.sprites.data_a[0], 0x0123_4567_89AB_CDEF);
        assert_eq!(machine.lisa.sprites.data_b[0], 0xFEDC_BA98_7654_3210);
        assert_eq!(machine.lisa.shifters.data[0], 0xDDDD_DDDD_DDDD_DDDD);
        assert_eq!(machine.alice.planes.pointer[0], 0x300E);

        let mut copy = restored(&machine, standard);
        for _ in 0..300 {
            let first = slot::step(&mut machine);
            let second = slot::step(&mut copy);
            assert_eq!(first, second);
        }
        assert_eq!(hashes(&machine), hashes(&copy));
        assert_eq!(copy.lisa.shifters.data[0], 0x4444_4444_4444_4444);
        assert_eq!(copy.alice.planes.pointer[0], 0x3010);
        assert_eq!(copy.alice.sprites.pointer[0], 0x2030);
    }
}

/// Cutting a run while Lisa has in-flight colour and control writes in its
/// pipeline restores both the exact pixel transition and subsequent machine
/// state deterministically on PAL and NTSC.
#[test]
fn midline_lisa_pipeline_restores_deterministically_across_state_file() {
    use top_aga::lisa::{BPLCON3_RESET, KILLEHB, LOCT};
    use top_paula::SET_CLR;

    for standard in [Standard::Pal, Standard::Ntsc] {
        let mut machine = console(standard);
        let (end_hi, end_lo) = top_aga::copper::Instruction::END;
        store(
            &mut machine,
            0x1000,
            &[
                0x4041,
                0xFFFE,
                Reg::color(0).offset(),
                0x0A50,
                Reg::BPLCON3.offset(),
                BPLCON3_RESET | LOCT,
                Reg::color(0).offset(),
                0x0123,
                Reg::BPLCON4.offset(),
                0x8032,
                Reg::BPLCON2.offset(),
                KILLEHB,
                end_hi,
                end_lo,
            ],
        );
        for (reg, value) in [
            (Reg::COP1LCH, 0),
            (Reg::COP1LCL, 0x1000),
            (Reg::BPLCON0, 0x6000),
            (Reg::DMACON, SET_CLR | DMAEN | COPEN),
            (Reg::COPJMP1, 0),
        ] {
            write_register(&mut machine, reg, value);
        }

        // Stop on the first step in line $40 that leaves an in-flight COLOR00
        // write inside Lisa's pipeline.
        for _ in 0..313 * 228 {
            slot::step(&mut machine);
            if machine.alice.counter.line == 0x40
                && !machine.lisa.pipeline.is_empty()
                && machine.lisa.palette.rgb(0) == 0x00AA_5500
            {
                break;
            }
        }
        assert!(!machine.lisa.pipeline.is_empty());
        assert_eq!(machine.lisa.visible_rgb(0), 0);

        let mut copy = restored(&machine, standard);
        let mut pixels_first = Vec::new();
        let mut pixels_second = Vec::new();
        for _ in 0..32 {
            let (o1, p1) = slot::step_with_pixels(&mut machine);
            let (o2, p2) = slot::step_with_pixels(&mut copy);
            assert_eq!(o1, o2);
            assert_eq!(p1, p2);
            pixels_first.extend_from_slice(&p1);
            pixels_second.extend_from_slice(&p2);
        }
        assert_eq!(pixels_first, pixels_second);
        assert!(pixels_first.contains(&0x00AA_5500));
        assert!(pixels_first.contains(&0x00A1_5203));
        assert_eq!(copy.lisa.control[4], 0x8032);
        assert!(!copy.lisa.ehb());
        assert_eq!(hashes(&machine), hashes(&copy));
    }
}

/// Full `cd32_save_file` / `cd32_load_file` round-trip while Lisa holds an
/// in-flight `COLOR00` write in its pipeline, driven by a real 68EC020 program.
#[test]
fn in_flight_lisa_pipeline_round_trips_through_state_file() {
    let make_image = |standard| {
        let mut image = launch(standard);
        program(
            &mut image,
            0x100,
            &[
                0x50F9, 0x00DF, 0xF180, // ST COLOR00 -> 0xFFFF (0x00FF_FFFF)
                0x50F9, 0x00DF, 0xF10C, // ST BPLCON4 -> 0xFFFF
                0x4E72, 0x2700, // STOP #$2700
            ],
        );
        image
    };
    for standard in [Standard::Pal, Standard::Ntsc] {
        let mut first = Cd32::power_on(make_image(standard), INSTANCE).unwrap();
        let clock = first.machine().time().colour_clock();
        let mut cut_step = 0_u64;
        for step_index in 1..=120_u64 {
            run(&mut first, Time::cd32(step_index * clock));
            if !first.machine().lisa().pipeline.is_empty()
                && first.machine().lisa().palette.rgb(0) == 0x00FF_FFFF
            {
                cut_step = step_index;
                break;
            }
        }
        assert_ne!(cut_step, 0);
        assert_eq!(first.machine().lisa().visible_rgb(0), 0);

        let mut scratch = first.state_scratch();
        let (bytes, entries) = first.cd32_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let length = first.cd32_save_file(&mut file, &mut scratch).unwrap();

        let mut second = Cd32::power_on(make_image(standard), INSTANCE).unwrap();
        second
            .cd32_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
            .unwrap();
        assert_eq!(
            second.machine().lisa().pipeline,
            first.machine().lisa().pipeline
        );
        assert_eq!(second.machine().lisa().visible_rgb(0), 0);

        let end = Time::cd32((cut_step + 40) * clock);
        run(&mut first, end);
        run(&mut second, end);
        assert_eq!(hashes(first.machine()), hashes(second.machine()));
        assert_eq!(second.machine().lisa().visible_rgb(0), 0x00FF_FFFF);
        assert_eq!(second.machine().lisa().control[4], 0xFFFF);
        assert!(second.machine().cpu().registers.stopped);
    }
}

/// Short programmed lines (`HTOTAL` 0 to 3) produce overlapping closing line
/// strobes within Lisa's 32-SHRES-pixel reset delay; every counter reset and
/// `Window::begin_line` fires and survives savestate restoration.
#[test]
fn short_programmed_lines_preserve_overlapping_lisa_resets_across_restore() {
    use top_aga::beam::VARBEAMEN;
    use top_aga::counter::PAL;

    for htotal in 0_u16..=3 {
        let period = usize::from(htotal) + 1;
        let mut machine = console(Standard::Pal);
        write_register(&mut machine, Reg::HTOTAL, htotal);
        write_register(&mut machine, Reg::BEAMCON0, VARBEAMEN | PAL);
        // Run past the 8-bit horizontal wrap and several short lines so the
        // line-reset shift mask reaches steady state.
        for _ in 0..300 {
            slot::step(&mut machine);
        }
        assert!(u16::from(machine.alice.counter.clock) <= htotal);
        assert_ne!(machine.lisa.line_reset, 0);
        if htotal < 3 {
            assert!(
                machine.lisa.line_reset.count_ones() >= 2,
                "htotal {htotal} mask {:#x}",
                machine.lisa.line_reset
            );
        }

        let mut copy = restored(&machine, Standard::Pal);
        let mut resets = 0_usize;
        let span = 4 * period;
        for _ in 0..span {
            machine.lisa.window.planes = true;
            copy.lisa.window.planes = true;
            slot::step(&mut machine);
            slot::step(&mut copy);
            assert_eq!(machine.lisa.counter, copy.lisa.counter);
            assert_eq!(machine.lisa.line_reset, copy.lisa.line_reset);
            assert_eq!(machine.lisa.window.planes, copy.lisa.window.planes);
            assert!(
                usize::from(machine.lisa.counter) <= period * 8,
                "htotal {htotal} counter {}",
                machine.lisa.counter
            );
            if !machine.lisa.window.planes {
                assert_eq!(machine.lisa.counter, 8);
                resets += 1;
            }
        }
        assert_eq!(resets, 4, "htotal {htotal}");
        assert_eq!(hashes(&machine), hashes(&copy));
    }
}
