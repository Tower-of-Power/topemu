// SPDX-License-Identifier: MPL-2.0
//! Common instruction words, constants, and short programs run by the
//! executor on a small RAM. `tests/encodings.rs` covers every mnemonic.

use core::fmt::Write;

use crate::bus::{Access, Bus, BusFault, Size};
use crate::decode::{Insn, Op, decode, rotate_mask};
use crate::disasm::disassemble;
use crate::exception::Exception;
use crate::exec::{Cpu, Step};
use crate::reg::{RESET_PC, cr, msr, xer};

const RAM_BYTES: usize = 64;

/// 64 bytes mirrored through the whole address space. The reset address
/// is a multiple of 64, so a program starts at byte 0.
struct Ram {
    bytes: [u8; RAM_BYTES],
}

impl Ram {
    fn with_program(words: &[u32]) -> Self {
        let mut bytes = [0; RAM_BYTES];
        for (slot, word) in bytes.chunks_exact_mut(4).zip(words) {
            slot.copy_from_slice(&word.to_be_bytes());
        }
        Self { bytes }
    }
}

impl Bus for Ram {
    fn read(&mut self, address: u32, size: Size, _access: Access) -> Result<u64, BusFault> {
        let start = address as usize % RAM_BYTES;
        let len = size.bytes() as usize;
        let mut value = 0;
        for offset in 0..len {
            value = (value << 8) | u64::from(self.bytes[(start + offset) % RAM_BYTES]);
        }
        Ok(value)
    }

    fn write(&mut self, address: u32, size: Size, value: u64) -> Result<(), BusFault> {
        let start = address as usize % RAM_BYTES;
        let len = size.bytes() as usize;
        for offset in 0..len {
            self.bytes[(start + offset) % RAM_BYTES] = (value >> (8 * (len - 1 - offset))) as u8;
        }
        Ok(())
    }
}

/// A fixed text buffer for the disassembler.
struct Text {
    bytes: [u8; 48],
    len: usize,
}

impl Text {
    fn of(word: u32, pc: u32) -> Self {
        let mut text = Self {
            bytes: [0; 48],
            len: 0,
        };
        assert!(disassemble(word, pc, &mut text).is_ok());
        text
    }

    fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl Write for Text {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let end = self.len + s.len();
        let slot = self.bytes.get_mut(self.len..end).ok_or(core::fmt::Error)?;
        slot.copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

fn run(program: &[u32], steps: usize) -> (Cpu, Ram) {
    let mut ram = Ram::with_program(program);
    let mut cpu = Cpu::new(0);
    for _ in 0..steps {
        assert!(matches!(cpu.run_instruction(&mut ram), Step::Executed(_)));
    }
    (cpu, ram)
}

#[test]
fn common_encodings_decode_to_their_mnemonics() {
    let cases = [
        (0x6000_0000, Op::Ori),   // nop
        (0x3860_0005, Op::Addi),  // li r3,5
        (0x3C60_0000, Op::Addis), // lis r3,0
        (0x9421_FFF0, Op::Stwu),  // stwu r1,-16(r1)
        (0x8001_0014, Op::Lwz),   // lwz r0,20(r1)
        (0x4800_0001, Op::B),     // bl .
        (0x4182_0008, Op::Bc),    // beq .+8
        (0x4E80_0020, Op::Bclr),  // blr
        (0x4E80_0420, Op::Bcctr), // bctr
        (0x4400_0002, Op::Sc),    // sc
        (0x4C00_0064, Op::Rfi),   // rfi
        (0x4C00_012C, Op::Isync), // isync
        (0x7C00_04AC, Op::Sync),  // sync
        (0x7C08_02A6, Op::Mfspr), // mflr r0
        (0x7C08_03A6, Op::Mtspr), // mtlr r0
        (0x7C00_00A6, Op::Mfmsr), // mfmsr r0
        (0x7C00_0124, Op::Mtmsr), // mtmsr r0
        (0x7C00_0278, Op::Xor),   // xor r0,r0,r0
        (0x7C00_07EC, Op::Dcbz),  // dcbz 0,0
        (0x7C00_07AC, Op::Icbi),  // icbi 0,0
        (0xFC00_0090, Op::Fmr),   // fmr f0,f0
        (0xFC00_002A, Op::Fadd),  // fadd f0,f0,f0
        (0xEC00_002A, Op::Fadds), // fadds f0,f0,f0
        (0x0000_0000, Op::Illegal),
    ];
    for (word, op) in cases {
        assert_eq!(decode(word), op, "word {word:#010x}");
    }
}

#[test]
fn instruction_fields_are_extracted() {
    let stwu = Insn(0x9421_FFF0);
    assert_eq!((stwu.d(), stwu.a(), stwu.simm()), (1, 1, (-16_i32) as u32));
    assert_eq!(Insn(0x7C08_02A6).spr(), 8);
    assert_eq!(Insn(0x7C09_03A6).spr(), 9);
    assert_eq!(Insn(0x4BFF_FFFC).li(), (-4_i32) as u32);
    assert_eq!(Insn(0x4182_0008).bd(), 8);
    let blr = Insn(0x4E80_0020);
    assert_eq!((blr.d(), blr.a()), (20, 0));
}

#[test]
fn rotate_masks_follow_the_manual_numbering() {
    assert_eq!(rotate_mask(0, 31), 0xFFFF_FFFF);
    assert_eq!(rotate_mask(24, 31), 0x0000_00FF);
    assert_eq!(rotate_mask(0, 7), 0xFF00_0000);
    assert_eq!(rotate_mask(30, 1), 0xC000_0003);
}

#[test]
fn immediate_arithmetic_and_carry() {
    // li r3,5 ; addi r3,r3,-2 ; subfic r4,r3,3
    let (cpu, _) = run(&[0x3860_0005, 0x3863_FFFE, 0x2083_0003], 3);
    assert_eq!(cpu.reg.gpr[3], 3);
    assert_eq!(cpu.reg.gpr[4], 0);
    assert_ne!(cpu.reg.xer & xer::CA, 0);
    assert_eq!(cpu.reg.pc, RESET_PC + 12);
}

#[test]
fn compare_then_conditional_branch() {
    // li r3,1 ; cmpwi r3,1 ; beq .+8
    let (cpu, _) = run(&[0x3860_0001, 0x2C03_0001, 0x4182_0008], 3);
    assert_eq!(cpu.reg.cr >> 28, cr::EQ);
    assert_eq!(cpu.reg.pc, RESET_PC + 16);
}

#[test]
fn byte_store_then_load() {
    // li r3,0x55 ; stb r3,32(0) ; lbz r4,32(0)
    let (cpu, ram) = run(&[0x3860_0055, 0x9860_0020, 0x8880_0020], 3);
    assert_eq!(ram.bytes[32], 0x55);
    assert_eq!(cpu.reg.gpr[4], 0x55);
}

#[test]
fn system_call_enters_its_vector() {
    let mut ram = Ram::with_program(&[0x4400_0002]);
    let mut cpu = Cpu::new(0);
    assert_eq!(
        cpu.run_instruction(&mut ram),
        Step::Exception(Exception::SystemCall)
    );
    assert_eq!(cpu.reg.pc, 0xFFF0_0C00);
    assert_eq!(cpu.reg.srr0, RESET_PC + 4);
    assert_eq!(cpu.reg.msr, msr::IP);
}

#[test]
fn base_mnemonics_are_printed() {
    assert_eq!(Text::of(0x3860_0005, 0).as_bytes(), b"addi r3,r0,5");
    assert_eq!(Text::of(0x9421_FFF0, 0).as_bytes(), b"stwu r1,-16(r1)");
    assert_eq!(Text::of(0x4E80_0020, 0).as_bytes(), b"bclr 20,0");
    assert_eq!(Text::of(0x4800_0001, 0x100).as_bytes(), b"bl 0x00000100");
    assert_eq!(Text::of(0x0000_0000, 0).as_bytes(), b".long 0x00000000");
}

/// Register numbers and `MSR` bit positions compared with GNU binutils
/// (opcodes/ppc-opc.c) and the Linux headers (arch/powerpc/include/asm/reg.h),
/// which write the bits as shift counts from the least significant end.
#[test]
fn register_numbers_and_msr_bits_match_public_headers() {
    use crate::reg::spr;
    let shifts = [
        (msr::POW, 18),
        (msr::TGPR, 17),
        (msr::ILE, 16),
        (msr::EE, 15),
        (msr::PR, 14),
        (msr::FP, 13),
        (msr::ME, 12),
        (msr::FE0, 11),
        (msr::SE, 10),
        (msr::BE, 9),
        (msr::FE1, 8),
        (msr::IP, 6),
        (msr::IR, 5),
        (msr::DR, 4),
        (msr::RI, 1),
        (msr::LE, 0),
    ];
    let mut all = 0;
    for (bit, shift) in shifts {
        assert_eq!(bit, 1 << shift);
        all |= bit;
    }
    assert_eq!(all, msr::IMPLEMENTED);
    let numbers = [
        (spr::XER, 0x001),
        (spr::LR, 0x008),
        (spr::CTR, 0x009),
        (spr::DSISR, 0x012),
        (spr::DAR, 0x013),
        (spr::DEC, 0x016),
        (spr::SDR1, 0x019),
        (spr::SRR0, 0x01A),
        (spr::SRR1, 0x01B),
        (spr::TBL_READ, 0x10C),
        (spr::TBU_READ, 0x10D),
        (spr::SPRG0, 0x110),
        (spr::SPRG3, 0x113),
        (spr::EAR, 0x11A),
        (spr::TBL_WRITE, 0x11C),
        (spr::TBU_WRITE, 0x11D),
        (spr::PVR, 0x11F),
        (spr::IBAT0U, 0x210),
        (spr::DBAT0U, 0x218),
        (spr::DMISS, 0x3D0),
        (spr::DCMP, 0x3D1),
        (spr::HASH1, 0x3D2),
        (spr::HASH2, 0x3D3),
        (spr::IMISS, 0x3D4),
        (spr::ICMP, 0x3D5),
        (spr::RPA, 0x3D6),
        (spr::HID0, 0x3F0),
        (spr::IABR, 0x3F2),
    ];
    for (constant, number) in numbers {
        assert_eq!(constant, number);
    }
}

#[test]
fn xer_cr_and_fpscr_masks_match_the_programming_manual() {
    use crate::reg::fpscr;

    // [2] tables 2-1, 2-4, 2-5 and 2-6. Masks use the host integer layout.
    for (field, mask) in [
        (xer::SO, 0x8000_0000),
        (xer::OV, 0x4000_0000),
        (xer::CA, 0x2000_0000),
        (xer::COUNT, 0x0000_007F),
        (xer::IMPLEMENTED, 0xE000_007F),
        (cr::LT, 0b1000),
        (cr::GT, 0b0100),
        (cr::EQ, 0b0010),
        (cr::SO, 0b0001),
        (fpscr::FX, 0x8000_0000),
        (fpscr::FEX, 0x4000_0000),
        (fpscr::VX, 0x2000_0000),
        (fpscr::OX, 0x1000_0000),
        (fpscr::UX, 0x0800_0000),
        (fpscr::ZX, 0x0400_0000),
        (fpscr::XX, 0x0200_0000),
        (fpscr::VXSNAN, 0x0100_0000),
        (fpscr::VXISI, 0x0080_0000),
        (fpscr::VXIDI, 0x0040_0000),
        (fpscr::VXZDZ, 0x0020_0000),
        (fpscr::VXIMZ, 0x0010_0000),
        (fpscr::VXVC, 0x0008_0000),
        (fpscr::FR, 0x0004_0000),
        (fpscr::FI, 0x0002_0000),
        (fpscr::FPRF, 0x0001_F000),
        (fpscr::FPCC, 0x0000_F000),
        (fpscr::VXSOFT, 0x0000_0400),
        (fpscr::VXSQRT, 0x0000_0200),
        (fpscr::VXCVI, 0x0000_0100),
        (fpscr::VE, 0x0000_0080),
        (fpscr::OE, 0x0000_0040),
        (fpscr::UE, 0x0000_0020),
        (fpscr::ZE, 0x0000_0010),
        (fpscr::XE, 0x0000_0008),
        (fpscr::NI, 0x0000_0004),
        (fpscr::RN, 0x0000_0003),
        (fpscr::ANY_VX, 0x01F8_0700),
        (fpscr::EXCEPTIONS, 0x1FF8_0700),
        (fpscr::ENABLES, 0x0000_00F8),
        (fpscr::IMPLEMENTED, 0x9FFF_F7FF),
    ] {
        assert_eq!(field, mask, "expected mask {mask:#010x}");
    }
}

#[test]
fn hard_reset_restores_the_register_defaults() {
    use crate::reg::Registers;

    // [1] section 4.5.1.1 gives the reset defaults. Where the hardware
    // leaves registers unspecified, pin the emulator's deterministic fill.
    let expected = Registers {
        gpr: [0; 32],
        fpr: [0; 32],
        pc: 0xFFF0_0100,
        cr: 0,
        xer: 0,
        lr: 0,
        ctr: 0,
        msr: 0x0000_0040,
        fpscr: 0,
        srr0: 0,
        srr1: 0,
        sprg: [0; 4],
        dsisr: 0,
        dar: 0,
        sdr1: 0,
        dec: u32::MAX,
        tb: 0,
        ear: 0,
        ibat: [[0; 2]; 4],
        dbat: [[0; 2]; 4],
        sr: [0; 16],
        hid0: 0,
        iabr: 0,
        dmiss: 0,
        dcmp: 0,
        hash1: 0,
        hash2: 0,
        imiss: 0,
        icmp: 0,
        rpa: 0,
        shadow: [0; 4],
        reserve_address: 0,
        reserve_valid: false,
    };
    let mut cpu = Cpu::new(0x1234);
    assert_eq!(cpu.reg, expected);
    cpu.reg.pc = 0x100;
    cpu.reg.set_msr(u32::MAX);
    cpu.reg.gpr[0] = 1;
    cpu.reg.hid0 = u32::MAX;
    cpu.reg.reserve_valid = true;
    cpu.lines.external = true;
    cpu.lines.system_management = true;
    cpu.reg.dec = 0;
    cpu.advance_timebase(1);
    cpu.reset();
    assert_eq!(cpu.reg, expected);
    assert_eq!(cpu, Cpu::new(0x1234));
}

#[test]
fn remaining_register_constants_match_the_manual() {
    use crate::reg::{BUS_CLOCKS_PER_TIMEBASE_TICK, EAR_IMPLEMENTED, PVR_603_VERSION, hid0, iabr};

    for (constant, value) in [
        (msr::SAVED, 0x0000_FF73),
        (msr::RESET, 0x0000_0040),
        (EAR_IMPLEMENTED, 0x8000_000F),
        (hid0::DLOCK, 0x0000_1000),
        (iabr::ADDRESS, 0xFFFF_FFFC),
        (iabr::ENABLE, 0x0000_0002),
        (PVR_603_VERSION, 0x0003_0000),
        (RESET_PC, 0xFFF0_0100),
        (BUS_CLOCKS_PER_TIMEBASE_TICK, 4),
    ] {
        assert_eq!(constant, value, "expected {value:#010x}");
    }
}
