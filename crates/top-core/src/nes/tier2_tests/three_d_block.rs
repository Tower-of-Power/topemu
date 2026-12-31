// SPDX-License-Identifier: MPL-2.0
//! Synthetic tests for the 3D-BLOCK board (NES 2.0 mapper 355, issue #2131).
//! The microcontroller programs below are written for these tests.

use alloc::{vec, vec::Vec};

use super::{
    CIRAM, CpuReadResult, Mirroring, Nes, NesBoardTrait, boot, digest,
    round_trip_and_refuse_corruption, tamper, write,
};
use crate::{
    Inspect, Play, RunOutcome, System, TableKind, Time,
    nes::{NesMemory, NesSnapshotScalars, prelude::*, state_tests::Journal},
};
use top_state::StateError;

const PRG: usize = 0x8000;
/// `BTFSS PORTB,6`: CPU A13.
const TEST_A13: u16 = 0x7c6;
/// `BTFSS PORTB,7`: CPU A14.
const TEST_A14: u16 = 0x7e6;
/// Interrupts that the handler at `$8100` counted.
const COUNT: u16 = 0x0010;

/// Pull /IRQ low while the address line under `test` is high.
fn follow(test: u16) -> Vec<u16> {
    vec![
        0x505, // 0: BSF PORTA,0
        0xc0e, // 1: MOVLW $0E
        0x005, // 2: TRIS PORTA
        test,  // 3: BTFSS PORTB,n
        0xa07, // 4: GOTO 7
        0x405, // 5: BCF PORTA,0
        0xa03, // 6: GOTO 3
        0x505, // 7: BSF PORTA,0
        0xa03, // 8: GOTO 3
    ]
}

/// 32 KiB PRG-ROM with `code` at `$8010`, and `mcu` as the miscellaneous ROM.
fn image(code: &[u8], mcu: &[u16]) -> Vec<u8> {
    let mut rom = vec![0; 16 + PRG];
    rom[..16].copy_from_slice(&[
        b'N', b'E', b'S', 0x1a, 2, 0, 0x31, 0x68, 1, 0, 0, 7, 0, 0, 1, 1,
    ]);
    let prg = &mut rom[16..];
    prg.fill(0xea);
    prg[..2].copy_from_slice(&[0x35, 0x53]);
    // Turn off the APU frame interrupt.
    let start = [0xa9, 0x40, 0x8d, 0x17, 0x40, 0x58]; // LDA #$40; STA $4017; CLI
    prg[0x10..0x16].copy_from_slice(&start);
    prg[0x16..0x16 + code.len()].copy_from_slice(code);
    // INC COUNT; LDX #$10; DEX; BNE; RTI
    let handler = [0xe6, 0x10, 0xa2, 0x10, 0xca, 0xd0, 0xfd, 0x40];
    prg[0x100..0x108].copy_from_slice(&handler);
    // The code at $C000 does not leave: JMP $C000.
    prg[0x4000..0x4003].copy_from_slice(&[0x4c, 0x00, 0xc0]);
    prg[0x7ffa..].copy_from_slice(&[0x00, 0x81, 0x10, 0x80, 0x00, 0x81]);
    let mut words = [0xfff_u16; 512];
    words[..mcu.len()].copy_from_slice(mcu);
    words[511] = 0xa00; // reset vector: GOTO 0
    rom.extend(words.iter().flat_map(|word| word.to_le_bytes()));
    rom
}

/// LDX #$40; DEX; BNE; JMP $C000
const MOVE_TO_C000: [u8; 8] = [0xa2, 0x40, 0xca, 0xd0, 0xfd, 0x4c, 0x00, 0xc0];

fn play(sys: &mut System<Nes>, edge: u64) {
    let cut = Time::nes(edge);
    assert_eq!(
        sys.nes_run_until_video(&mut Play, cut, &mut ()),
        RunOutcome::Reached(cut)
    );
}

fn count(sys: &mut System<Nes>) -> u8 {
    sys.nes_debug_view()
        .peek(NesMemory::CpuBus, COUNT.into())
        .unwrap()
}

#[test]
fn memory_map_is_fixed_and_survives_a_file() {
    let rom = image(&[], &follow(TEST_A14));
    let mut sys = boot(&rom);
    tamper(&mut sys, |m| {
        let cart = &mut m.cart;
        assert_eq!(cart.mirroring(), Mirroring::Vertical);
        for addr in [0x4020, 0x6000, 0x8000, 0xffff] {
            write(cart, addr, 0xff);
        }
        assert_eq!(cart.prg_rom_offset(0x7fff), None);
        assert_eq!(cart.prg_rom_offset(0x8000), Some(0));
        assert_eq!(cart.prg_rom_offset(0xffff), Some(0x7fff));
        assert_eq!(cart.peek_cpu(0x8001, 0), CpuReadResult::Driven(0x53));
        assert_eq!(cart.peek_cpu(0x6000, 0x42), CpuReadResult::OpenBus);
        let mut ciram = CIRAM;
        cart.write_ppu(0x1fff, 0x5a, &mut ciram, 0);
        assert_eq!(cart.peek_ppu(0x1fff, &CIRAM), 0x5a);
        assert!(!cart.irq_asserted());
    });
    round_trip_and_refuse_corruption(&mut sys, &rom);
}

#[test]
fn irq_follows_the_watched_address_line() {
    let mut sys = boot(&image(&MOVE_TO_C000, &follow(TEST_A14)));
    // The delay loop takes about 320 CPU cycles at $80xx.
    play(&mut sys, 200 * 24);
    assert_eq!(count(&mut sys), 0);
    play(&mut sys, 4_000 * 24);
    let first = count(&mut sys);
    assert!((5..60).contains(&first), "{first}");

    // Without the program at $C000 the line never goes low for long enough.
    let stay = [0x4c, 0x16, 0x80]; // JMP $8016
    let mut quiet = boot(&image(&stay, &follow(TEST_A14)));
    play(&mut quiet, 4_000 * 24);
    assert_eq!(count(&mut quiet), 0);
}

#[test]
fn oam_dma_addresses_reach_the_microcontroller() {
    // LDA #$60; STA reg; JMP *. A13 is high on $60xx and on $2004.
    let run = |register: u8| {
        let code = [0xa9, 0x60, 0x8d, register, 0x40, 0x4c, 0x1b, 0x80];
        let mut sys = boot(&image(&code, &follow(TEST_A13)));
        play(&mut sys, 2_000 * 24);
        count(&mut sys)
    };
    assert_eq!(run(0x13), 0);
    assert!(run(0x14) >= 1);
}

#[test]
fn the_batch_path_and_the_edge_loop_agree() {
    let rom = image(&MOVE_TO_C000, &follow(TEST_A14));
    let (mut fast, mut exact) = (boot(&rom), boot(&rom));
    let mut slot = exact.slot();
    for step in 1..=24_u64 {
        let edge = step * 1_013 * 7;
        play(&mut fast, edge);
        let mut exec = Inspect::trace(Journal::default(), TableKind::Exact);
        assert_eq!(
            exact.run_until(&mut exec, Time::nes(edge), &mut slot),
            RunOutcome::Reached(Time::nes(edge))
        );
        assert_eq!(digest(&mut fast), digest(&mut exact), "step {step}");
    }
    assert!(count(&mut fast) > 0);
}

#[test]
fn a_file_continues_inside_an_instruction_and_needs_the_same_program() {
    let rom = image(&MOVE_TO_C000, &follow(TEST_A14));
    let mut source = boot(&rom);
    let mut tools = source.nes_file_tools().unwrap();
    // Cuts that are not multiples of four CPU cycles.
    for cycle in [1_001_u64, 1_002, 1_003, 1_004] {
        play(&mut source, cycle * 24);
        let mut file = vec![0; tools.size_bound()];
        let len = source.nes_save_file(&mut file, &mut tools).unwrap();
        file.truncate(len);
        let mut restored = boot(&rom);
        restored.nes_load_file(&file, &mut tools).unwrap();
        assert_eq!(digest(&mut restored), digest(&mut source));
        let mut straight = boot(&rom);
        play(&mut straight, 3_000 * 24);
        play(&mut restored, 3_000 * 24);
        assert_eq!(digest(&mut restored), digest(&mut straight));

        // One unused word of the program differs.
        let mut other = rom.clone();
        other[16 + PRG + 200] ^= 1;
        let mut other = boot(&other);
        let mut other_tools = other.nes_file_tools().unwrap();
        assert!(other.nes_load_file(&file, &mut other_tools).is_err());
    }
}

#[test]
fn console_reset_leaves_the_microcontroller_running() {
    let mut sys = boot(&image(&MOVE_TO_C000, &follow(TEST_A14)));
    play(&mut sys, 1_001 * 24);
    tamper(&mut sys, |m| {
        let before = m.three_d_block.as_ref().unwrap().save_state();
        assert_ne!(before.mcu.pc, 0x1ff);
        m.warm_reset();
        assert_eq!(m.three_d_block.as_ref().unwrap().save_state(), before);
    });
}

#[test]
fn states_without_the_microcontroller_are_refused() {
    use top_state::Stateful;

    let mut sys = boot(&image(&[], &follow(TEST_A14)));
    tamper(&mut sys, |m| {
        let good: NesSnapshotScalars = m.continuation();
        assert_eq!(super::super::NesMachine::validate(&good, &m.config), Ok(()));
        m.three_d_block = None;
        let bad = m.continuation();
        assert_eq!(
            super::super::NesMachine::validate(&bad, &m.config),
            Err(StateError::InvalidScalar)
        );
    });
}
