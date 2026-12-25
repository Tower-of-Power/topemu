// SPDX-License-Identifier: MPL-2.0
//! Lockout chips and direct boot. Expected values come from runs of the
//! programs in references 15 and 16 of the crate header, over made-up data.

#![allow(
    clippy::cast_possible_truncation,
    reason = "test data is built from small indices"
)]

use top_n64::board::{Board, ProcessorBus};
use top_n64::boot::{ENTRY, Refusal, direct, needs_boot_rom, warm_enter};
use top_n64::cic::{BOOT_CODE_BYTES, BOOT_CODE_OFFSET, CHECKSUMS, checksum};
use top_n64::clock::Standard;
use top_n64::pi::CartridgeBus;
use top_n64::pif::{BOOT_CYCLES, Cic, Phase, RESET_CYCLES};
use top_n64::ram::Ram;
use top_vr4300::{Bus, Cpu, Step};

/// Random bytes that are no program.
fn boot_code() -> [u8; BOOT_CODE_BYTES] {
    let mut state = 0x9e37_79b9_u32;
    let mut code = [0; BOOT_CODE_BYTES];
    for word in code.chunks_exact_mut(4) {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        word.copy_from_slice(&state.to_be_bytes());
    }
    code
}

#[test]
fn checksums() {
    assert_eq!(checksum(&boot_code(), 0x3f), 0xa81c_246c_3b9b);
    assert_eq!(checksum(&boot_code(), 0x91), 0x8370_6395_92c2);
    assert_eq!(Cic::recognise(&boot_code()), None);
    // No two chips accept the same boot code.
    for (index, (_, value)) in CHECKSUMS.iter().enumerate() {
        assert!(CHECKSUMS[..index].iter().all(|(_, other)| other != value));
    }
}

#[test]
fn challenge() {
    let counting = core::array::from_fn(|index| index as u8);
    assert_eq!(
        Cic::Nus6105.answer(counting),
        [
            0xbf, 0x94, 0xe0, 0x4d, 0x3b, 0x5e, 0xc4, 0xe9, 0x91, 0x1e, 0xc8, 0xcd, 0x33, 0x72,
            0xae,
        ]
    );
    let mixed = [
        0x3a, 0x18, 0xf6, 0xd4, 0xb2, 0x90, 0x7e, 0x5c, 0x3a, 0x18, 0xf6, 0xd4, 0xb2, 0x90, 0x7e,
    ];
    assert_eq!(
        Cic::Nus6105.answer(mixed),
        [
            0xaa, 0xdb, 0xa6, 0xfd, 0xa2, 0x71, 0xae, 0xf5, 0x40, 0x91, 0xc4, 0xfd, 0xa2, 0x71,
            0xae,
        ]
    );
    assert_eq!(Cic::Nus6102.answer(mixed), mixed.map(|byte| !byte));
}

/// A cartridge that nothing here reads.
struct Empty;

impl CartridgeBus for Empty {
    fn read(&mut self, _: u32) -> u16 {
        0
    }

    fn write(&mut self, _: u32, _: u16) {}
}

#[test]
fn an_unknown_boot_code_does_not_start() {
    let mut cartridge = [0; BOOT_CODE_OFFSET + BOOT_CODE_BYTES];
    cartridge[BOOT_CODE_OFFSET..].copy_from_slice(&boot_code());
    let mut cpu = Cpu::new(0x0b22);
    let before = cpu;
    let mut board = Board::new(false);
    let result = direct(&mut cpu, &mut board, Standard::Ntsc, &cartridge);
    assert_eq!(result, Err(Refusal::UnknownBootCode));
    assert_eq!(cpu, before);
    assert_eq!(board.pif.phase(), Phase::Off);
}

#[test]
fn only_one_boot_code_needs_the_boot_rom() {
    for (cic, _) in CHECKSUMS {
        assert_eq!(needs_boot_rom(cic), cic == Cic::Nus6105);
    }
}

#[test]
fn the_state_at_the_entry() {
    // One instruction, `li t0, 1`. Unlike `direct`, `enter` takes any code.
    let mut code = [0; BOOT_CODE_BYTES];
    code[..4].copy_from_slice(&0x3408_0001_u32.to_be_bytes());
    let header = [0x80, 0x37, 0x12, 0x40];
    let mut cpu = Cpu::new(0x0b22);
    let mut board = Board::new(false);
    top_n64::boot::enter(
        &mut cpu,
        &mut board,
        Standard::Pal,
        Cic::Nus6103,
        header,
        &code,
    );
    assert_eq!(cpu.registers.gpr[19..24], [0, 0, 0, 0x78, 1]);
    assert_eq!(cpu.registers.gpr[29], 0xffff_ffff_a400_1ff0);
    assert_eq!(cpu.cp0.status, 0x3400_0000);
    assert_eq!(cpu.cp0.config, 0x7006_e463);
    assert_eq!(board.pif.phase(), Phase::Program);
    assert_eq!(board.pif.ram, [0; 64]);

    assert_eq!(cpu.registers.pc, ENTRY);
    let mut cartridge = Empty;
    let mut bus = ProcessorBus::new(&mut board, &mut cartridge, &[]);
    // The timing in the header of a usual cartridge.
    let timing = [0x14, 0x18, 0x1c, 0x20].map(|offset| bus.read(0x0460_0000 + offset, 4));
    assert_eq!(timing, [0x40, 0x12, 7, 3]);
    assert_eq!(bus.read(0x0440_000c, 4), 0x3ff);
    assert_eq!(bus.read(0x0430_0008, 4), 0);
    assert!(matches!(cpu.step(&mut bus), Step::Done(_)));
    assert_eq!(cpu.registers.gpr[8], 1);
}

#[test]
fn warm_enter_sets_reset_type_and_preserves_state() {
    let mut code = [0; BOOT_CODE_BYTES];
    code[..4].copy_from_slice(&0x3408_0001_u32.to_be_bytes());
    let header = [0x80, 0x37, 0x12, 0x40];
    let mut cpu = Cpu::new(0x0b22);
    let mut board = Board::new(false);
    board.ram.boot();
    top_n64::boot::enter(
        &mut cpu,
        &mut board,
        Standard::Ntsc,
        Cic::Nus6102,
        header,
        &code,
    );
    assert_eq!(cpu.registers.gpr[21], 0);

    // Finish boot phase, dirty RDRAM, PIF RAM, DMEM, IMEM, and PI timing.
    board.pif.ram[0x3f] = 0x08;
    board.pif.written();
    board.pif.ram[0x04] = 0x99;
    board.pif.ram[0x24..0x28].copy_from_slice(&[0x11, 0x22, 0x33, 0x44]);
    board.pif.ram[0x32..0x38].copy_from_slice(&[0x55; 6]);
    board.ram.write(0x31c, &0x1234_5678_u32.to_be_bytes());
    board.signal.data[BOOT_CODE_OFFSET..BOOT_CODE_OFFSET + 4].copy_from_slice(&[0xde; 4]);
    board.signal.instructions[..4].copy_from_slice(&[0xca; 4]);
    board.write_device(0x0460_0014, 0xff);
    cpu.cp0.count = 0x4242;
    cpu.cp0.compare = 0x9999;
    cpu.cp0.cause = 0x0400;
    cpu.registers.pc = 0xffff_ffff_8000_1234;

    // Trigger reset button, wait 500 ms, take NMI, then run warm_enter.
    board.pif.press();
    assert!(!board.pif.release());
    assert!(board.pif.pass(RESET_CYCLES));
    cpu.non_maskable_interrupt();
    warm_enter(
        &mut cpu,
        &mut board,
        Standard::Ntsc,
        Cic::Nus6102,
        header,
        &code,
    );

    assert_eq!(cpu.registers.gpr[19..24], [0, 1, 1, 0x3f, 1]);
    assert_eq!(cpu.registers.pc, ENTRY);
    assert_eq!(cpu.cp0.status, 0x3400_0000);
    assert_eq!(cpu.cp0.config, 0x7006_e463);
    assert_eq!(cpu.cp0.error_epc, 0xffff_ffff_8000_1234);
    assert_eq!(cpu.cp0.count, 0x4242);
    assert_eq!(cpu.cp0.compare, 0x9999);
    assert_eq!(cpu.cp0.cause, 0x0400);

    let mut word = [0; 4];
    board.ram.read(0x31c, &mut word);
    assert_eq!(u32::from_be_bytes(word), 0x1234_5678);
    assert_eq!(
        board.signal.data[BOOT_CODE_OFFSET..BOOT_CODE_OFFSET + 4],
        code[..4]
    );
    assert_eq!(board.signal.instructions[..4], [0xca; 4]);
    assert_eq!(board.pif.phase(), Phase::Program);
    assert_eq!(board.pif.next_event(), Some(BOOT_CYCLES));
    assert_eq!(board.pif.ram[0x04], 0x99);
    assert_eq!(board.pif.ram[0x24..0x28], [0x11, 0x22, 0x33, 0x44]);
    assert_eq!(board.pif.ram[0x32..0x38], [0x55; 6]);
    assert_eq!(board.pif.ram[0x3f], 0);

    let mut cartridge = Empty;
    let mut bus = ProcessorBus::new(&mut board, &mut cartridge, &[]);
    let timing = [0x14, 0x18, 0x1c, 0x20].map(|offset| bus.read(0x0460_0000 + offset, 4));
    assert_eq!(timing, [0x40, 0x12, 7, 3]);
}
