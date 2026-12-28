// SPDX-License-Identifier: MPL-2.0
//! The instruction step: memory forms, branches with their slots,
//! exceptions and interrupts, run from a small little-endian memory.
//! Expected values are worked out by hand from the instruction descriptions.
use top_sh7750::bus::{Bus, CacheOp, Fault};
use top_sh7750::cpu::{Cpu, Event};
use top_sh7750::decode::{self, Op, flag};
use top_sh7750::exception::{Exception, irl_code};
use top_sh7750::regs::{fpscr, sr};

const CODE: u32 = 0x8C00_0000;
const DATA: u32 = 0x8C00_0800;
const SIZE: usize = 0x1000;

struct Ram {
    bytes: Vec<u8>,
    /// Data accesses to this longword fault with a TLB miss.
    miss: Option<u32>,
    calls: Vec<(CacheOp, u32)>,
    prefetched: Vec<u32>,
    tlb_loads: u32,
}

impl Ram {
    fn new(code: &[u16]) -> Self {
        let mut ram = Self {
            bytes: vec![0; SIZE],
            miss: None,
            calls: Vec::new(),
            prefetched: Vec::new(),
            tlb_loads: 0,
        };
        ram.code(CODE, code);
        ram
    }
    fn code(&mut self, address: u32, words: &[u16]) {
        for (address, word) in (address..).step_by(2).zip(words) {
            self.write(address, &word.to_le_bytes());
        }
    }
    fn range(address: u32, len: usize) -> std::ops::Range<usize> {
        let start = address as usize % SIZE;
        start..start + len
    }
    fn write(&mut self, address: u32, bytes: &[u8]) {
        self.bytes[Self::range(address, bytes.len())].copy_from_slice(bytes);
    }
    fn bytes<const N: usize>(&self, address: u32) -> [u8; N] {
        self.bytes[Self::range(address, N)].try_into().unwrap()
    }
    fn long(&self, address: u32) -> u32 {
        u32::from_le_bytes(self.bytes(address))
    }
    fn set(&mut self, address: u32, value: u32) {
        self.write(address, &value.to_le_bytes());
    }
    fn guard(&self, address: u32, exception: Exception) -> Result<(), Fault> {
        if self.miss == Some(address & !3) {
            return Err(Fault { exception, address });
        }
        Ok(())
    }
}

impl Bus for Ram {
    fn fetch(&mut self, address: u32) -> Result<u16, Fault> {
        Ok(u16::from_le_bytes(self.bytes(address)))
    }
    fn read8(&mut self, address: u32) -> Result<u8, Fault> {
        self.guard(address, Exception::DataTlbMissRead)?;
        Ok(self.bytes::<1>(address)[0])
    }
    fn read16(&mut self, address: u32) -> Result<u16, Fault> {
        self.guard(address, Exception::DataTlbMissRead)?;
        Ok(u16::from_le_bytes(self.bytes(address)))
    }
    fn read32(&mut self, address: u32) -> Result<u32, Fault> {
        self.guard(address, Exception::DataTlbMissRead)?;
        Ok(self.long(address))
    }
    fn write8(&mut self, address: u32, value: u8) -> Result<(), Fault> {
        self.guard(address, Exception::DataTlbMissWrite)?;
        self.write(address, &[value]);
        Ok(())
    }
    fn write16(&mut self, address: u32, value: u16) -> Result<(), Fault> {
        self.guard(address, Exception::DataTlbMissWrite)?;
        self.write(address, &value.to_le_bytes());
        Ok(())
    }
    fn write32(&mut self, address: u32, value: u32) -> Result<(), Fault> {
        self.guard(address, Exception::DataTlbMissWrite)?;
        self.set(address, value);
        Ok(())
    }
    fn prefetch(&mut self, address: u32) -> Result<(), Fault> {
        self.prefetched.push(address);
        Ok(())
    }
    fn cache_block(&mut self, op: CacheOp, address: u32) -> Result<(), Fault> {
        self.calls.push((op, address));
        Ok(())
    }
    fn load_tlb(&mut self) {
        self.tlb_loads += 1;
    }
}

/// Privileged, bank 0, nothing blocked, VBR in the test memory.
fn cpu() -> Cpu {
    let mut cpu = Cpu::power_on();
    cpu.regs.set_sr(sr::MD);
    cpu.regs.pc = CODE;
    cpu.regs.vbr = 0x8C00_0000;
    cpu
}

/// Runs `code` one word per step from a prepared core and memory.
fn run(cpu: &mut Cpu, ram: &mut Ram, code: &[u16]) {
    ram.code(CODE, code);
    cpu.regs.pc = CODE;
    for word in code {
        assert_eq!(cpu.step(ram), Event::Executed, "{word:04X}");
    }
}

#[test]
fn loads_extend_the_sign_and_stores_truncate() {
    let (mut cpu, mut ram) = (cpu(), Ram::new(&[]));
    ram.set(DATA, 0x1280_F4FE);
    cpu.regs.r[1] = DATA;
    // MOV.B/W/L @R1,Rn.
    run(&mut cpu, &mut ram, &[0x6210, 0x6311, 0x6412]);
    assert_eq!(cpu.regs.r[2..5], [0xFFFF_FFFE, 0xFFFF_F4FE, 0x1280_F4FE]);
    // MOV.L R4,@(4,R1); MOV.W R4,@(R0,R1); MOV.B R0,@(3,R1).
    cpu.regs.r[0] = 8;
    run(&mut cpu, &mut ram, &[0x1141, 0x0145, 0x8013]);
    assert_eq!(ram.long(DATA + 4), 0x1280_F4FE);
    assert_eq!(ram.long(DATA + 8), 0x0000_F4FE);
    assert_eq!(ram.long(DATA), 0x0880_F4FE);
    // MOV.W @(2,R1),R0 and MOV.B @(2,R1),R0.
    run(&mut cpu, &mut ram, &[0x8511]);
    assert_eq!(cpu.regs.r[0], 0x0000_0880);
    run(&mut cpu, &mut ram, &[0x8412]);
    assert_eq!(cpu.regs.r[0], 0xFFFF_FF80);
}

#[test]
fn gbr_and_pc_relative_forms_scale_the_displacement() {
    let (mut cpu, mut ram) = (cpu(), Ram::new(&[]));
    cpu.regs.gbr = DATA;
    cpu.regs.r[0] = 0x1122_3344;
    // MOV.B/W/L R0,@(3,GBR).
    run(&mut cpu, &mut ram, &[0xC003, 0xC103, 0xC203]);
    assert_eq!(ram.long(DATA), 0x4400_0000);
    assert_eq!(ram.long(DATA + 4), 0x3344_0000);
    assert_eq!(ram.long(DATA + 12), 0x1122_3344);
    // From CODE + 2: MOV.L @(1,PC) reads CODE + 8, MOV.W @(1,PC) reads CODE + 8.
    ram.set(CODE + 8, 0x0000_9ABC);
    run(&mut cpu, &mut ram, &[0x0009, 0xD101]);
    assert_eq!(cpu.regs.r[1], 0x0000_9ABC);
    run(&mut cpu, &mut ram, &[0x0009, 0x9201]);
    assert_eq!(cpu.regs.r[2], 0xFFFF_9ABC);
    // MOVA @(1,PC),R0 from CODE + 2.
    run(&mut cpu, &mut ram, &[0x0009, 0xC701]);
    assert_eq!(cpu.regs.r[0], CODE + 8);
}

#[test]
fn push_and_pop_with_one_register() {
    let (mut cpu, mut ram) = (cpu(), Ram::new(&[]));
    // MOV.L R1,@-R1 stores the value from before the decrement.
    cpu.regs.r[1] = DATA + 4;
    run(&mut cpu, &mut ram, &[0x2116]);
    assert_eq!(ram.long(DATA), DATA + 4);
    assert_eq!(cpu.regs.r[1], DATA);
    // MOV.L @R1+,R1 keeps the loaded value.
    ram.set(DATA, 0x55);
    run(&mut cpu, &mut ram, &[0x6116]);
    assert_eq!(cpu.regs.r[1], 0x55);
    // Byte forms move the register by one, R15 included.
    cpu.regs.r[15] = DATA + 1;
    cpu.regs.r[2] = 0xAB;
    run(&mut cpu, &mut ram, &[0x2F24]);
    assert_eq!((cpu.regs.r[15], ram.long(DATA)), (DATA, 0xAB));
}

#[test]
fn read_modify_write_bytes() {
    let (mut cpu, mut ram) = (cpu(), Ram::new(&[]));
    cpu.regs.gbr = DATA;
    cpu.regs.r[1] = DATA;
    // TAS.B on zero sets T and bit 7; again, it clears T.
    run(&mut cpu, &mut ram, &[0x411B]);
    assert_eq!((ram.long(DATA), cpu.regs.sr & sr::T), (0x80, 1));
    run(&mut cpu, &mut ram, &[0x411B]);
    assert_eq!((ram.long(DATA), cpu.regs.sr & sr::T), (0x80, 0));
    // OR.B #0F, XOR.B #81, AND.B #0C, TST.B #F3.
    run(&mut cpu, &mut ram, &[0xCF0F]);
    assert_eq!(ram.long(DATA), 0x8F);
    run(&mut cpu, &mut ram, &[0xCE81]);
    assert_eq!(ram.long(DATA), 0x0E);
    run(&mut cpu, &mut ram, &[0xCD0C, 0xCCF3]);
    assert_eq!((ram.long(DATA), cpu.regs.sr & sr::T), (0x0C, 1));
}

/// MAC.L @R1+,@R2+ or MAC.W of two operands onto an accumulator.
fn mac(word: u16, s: bool, acc: u64, left: u32, right: u32) -> u64 {
    let (mut cpu, mut ram) = (cpu(), Ram::new(&[]));
    ram.set(DATA, left);
    ram.set(DATA + 16, right);
    cpu.regs.r[2] = DATA;
    cpu.regs.r[1] = DATA + 16;
    cpu.regs.mach = (acc >> 32) as u32;
    cpu.regs.macl = u32::try_from(acc & 0xFFFF_FFFF).unwrap();
    cpu.regs.sr |= if s { sr::S } else { 0 };
    run(&mut cpu, &mut ram, &[word]);
    let size = if word == 0x021F { 4 } else { 2 };
    assert_eq!(cpu.regs.r[1..3], [DATA + 16 + size, DATA + size]);
    (u64::from(cpu.regs.mach) << 32) | u64::from(cpu.regs.macl)
}

#[test]
fn multiply_accumulate() {
    let (long, word) = (0x021F, 0x421F);
    let minus = 0xFFFF_FFFF;
    assert_eq!(mac(long, false, 5, 3, minus), 2);
    assert_eq!(mac(long, false, 0, 3, minus), 0xFFFF_FFFF_FFFF_FFFD);
    assert_eq!(mac(word, false, 5, 0x8000, 0x7FFF), 0xFFFF_FFFF_C000_8005);
    // Without S the 32-bit limit does not matter to MAC.W.
    assert_eq!(mac(word, false, 0x7FFF_FFFF, 1, 1), 0x8000_0000);
    // With S: 48 bits for MAC.L, MACL alone for MAC.W.
    let (max, min) = (0x7FFF_FFFF_FFFF, 0xFFFF_8000_0000_0000);
    assert_eq!(mac(long, true, max - 1, 1, 1), max);
    assert_eq!(mac(long, true, max, 1, 1), max);
    assert_eq!(mac(long, true, min, 1, minus), min);
    assert_eq!(mac(long, true, 0, 0x8000_0000, 0x8000_0000), max);
    assert_eq!(mac(word, true, 0x12_7FFF_FFFF, 1, 1), 0x12_7FFF_FFFF);
    assert_eq!(mac(word, true, 0x12_8000_0000, 1, minus), 0x12_8000_0000);
    assert_eq!(mac(word, true, 0x12_0000_0001, 2, 3), 0x12_0000_0007);
}

#[test]
fn multiply_accumulate_with_one_register_reads_two_operands() {
    let (mut cpu, mut ram) = (cpu(), Ram::new(&[]));
    ram.set(DATA, 6);
    ram.set(DATA + 4, 7);
    cpu.regs.r[1] = DATA;
    run(&mut cpu, &mut ram, &[0x011F]);
    assert_eq!((cpu.regs.macl, cpu.regs.r[1]), (42, DATA + 8));
}

#[test]
fn control_registers_through_memory() {
    let (mut cpu, mut ram) = (cpu(), Ram::new(&[]));
    // LDC.L @R1+,SR selects bank 1; the increment is in bank 0.
    ram.set(DATA, sr::MD | sr::RB | sr::T);
    cpu.regs.r[1] = DATA;
    cpu.regs.r_bank[1] = 0x77;
    run(&mut cpu, &mut ram, &[0x4107]);
    assert_eq!(cpu.regs.sr, sr::MD | sr::RB | sr::T);
    assert_eq!((cpu.regs.r[1], cpu.regs.r_bank[1]), (0x77, DATA + 4));
    // STC.L R1_BANK,@-R15; LDS.L @R15+,PR; STS.L PR,@-R15.
    cpu.regs.r[15] = DATA + 0x20;
    run(&mut cpu, &mut ram, &[0x4F93, 0x4F26, 0x4F22]);
    assert_eq!((cpu.regs.pr, cpu.regs.r[15]), (DATA + 4, DATA + 0x1C));
    assert_eq!(ram.long(DATA + 0x1C), DATA + 4);
    // LDS.L @R15+,FPSCR swaps the FPU banks.
    ram.set(DATA + 0x1C, fpscr::FR);
    cpu.regs.xf[0] = 9;
    run(&mut cpu, &mut ram, &[0x4F66]);
    assert_eq!((cpu.regs.fpscr, cpu.regs.fr[0]), (fpscr::FR, 9));
}

#[test]
fn fpu_transfers() {
    let (mut cpu, mut ram) = (cpu(), Ram::new(&[]));
    ram.set(DATA, 0x1111_1111);
    ram.set(DATA + 4, 0x2222_2222);
    cpu.regs.r[1] = DATA;
    // FMOV.S @R1+,FR3.
    run(&mut cpu, &mut ram, &[0xF319]);
    assert_eq!((cpu.regs.fr[3], cpu.regs.r[1]), (0x1111_1111, DATA + 4));
    // With SZ: the lower address goes to the even register; odd selects XD.
    cpu.regs.fpscr |= fpscr::SZ;
    cpu.regs.r[1] = DATA;
    run(&mut cpu, &mut ram, &[0xF218, 0xF519]);
    assert_eq!(cpu.regs.fr[2..4], [0x1111_1111, 0x2222_2222]);
    assert_eq!(cpu.regs.xf[4..6], [0x1111_1111, 0x2222_2222]);
    assert_eq!(cpu.regs.r[1], DATA + 8);
    // FMOV.D XD4,@-R2.
    cpu.regs.r[2] = DATA + 0x18;
    run(&mut cpu, &mut ram, &[0xF25B]);
    assert_eq!(cpu.regs.r[2], DATA + 0x10);
    assert_eq!(ram.long(DATA + 0x10), 0x1111_1111);
    assert_eq!(ram.long(DATA + 0x14), 0x2222_2222);
}

#[test]
fn cache_and_tlb_forms_reach_the_bus() {
    let (mut cpu, mut ram) = (cpu(), Ram::new(&[]));
    cpu.regs.r[1] = DATA + 3;
    cpu.regs.r[2] = DATA;
    cpu.regs.r[0] = 5;
    run(
        &mut cpu,
        &mut ram,
        &[0x0183, 0x0193, 0x01A3, 0x01B3, 0x02C3, 0x0038],
    );
    assert_eq!(ram.prefetched, [DATA + 3]);
    assert_eq!(
        ram.calls,
        [
            (CacheOp::Invalidate, DATA + 3),
            (CacheOp::Purge, DATA + 3),
            (CacheOp::WriteBack, DATA + 3),
        ]
    );
    assert_eq!((ram.long(DATA), ram.tlb_loads), (5, 1));
}

#[test]
fn memory_dispatch_matches_the_operand_handler() {
    for entry in decode::ENTRIES {
        let mut regs = cpu().regs;
        regs.r = [DATA; 16];
        regs.gbr = DATA;
        let handled = top_sh7750::mem::execute_memory(
            &mut regs,
            &mut Ram::new(&[]),
            entry.op,
            entry.pattern,
            CODE,
        )
        .unwrap();
        assert_eq!(handled, entry.flags & flag::MEMORY != 0, "{:?}", entry.op);
    }
}

#[test]
fn every_defined_word_has_an_implementation() {
    for entry in decode::ENTRIES {
        let (mut cpu, mut ram) = (cpu(), Ram::new(&[entry.pattern]));
        cpu.regs.r = [DATA; 16];
        cpu.regs.r[0] = 0;
        cpu.regs.gbr = DATA;
        // The entry with both register fields zero uses R0 as an address.
        ram.code(CODE + 2, &[0x0009]);
        let event = cpu.step(&mut ram);
        assert!(
            !matches!(event, Event::Unimplemented(_) | Event::Blocked(_)),
            "{:?}",
            entry.op
        );
        assert_eq!(
            matches!(event, Event::ExecutedPair),
            entry.flags & flag::DELAYED != 0 && !matches!(entry.op, Op::Bts),
            "{:?}",
            entry.op
        );
    }
}

#[test]
fn conditional_branches() {
    // BT, BF, BT/S, BF/S with displacement 4: taken goes to CODE + 12.
    for (word, on, delayed) in [
        (0x8904, true, false),
        (0x8B04, false, false),
        (0x8D04, true, true),
        (0x8F04, false, true),
    ] {
        for t in [false, true] {
            let (mut cpu, mut ram) = (cpu(), Ram::new(&[word, 0x7101]));
            cpu.regs.sr |= u32::from(t);
            let event = cpu.step(&mut ram);
            let (pc, count, expected) = match (t == on, delayed) {
                (true, true) => (CODE + 12, 1, Event::ExecutedPair),
                (true, false) => (CODE + 12, 0, Event::Executed),
                (false, _) => (CODE + 2, 0, Event::Executed),
            };
            assert_eq!((cpu.regs.pc, cpu.regs.r[1], event), (pc, count, expected));
        }
    }
}

#[test]
fn calls_and_returns() {
    // The slot runs first and sees the new PR; the target is already read.
    let (mut cpu, mut ram) = (cpu(), Ram::new(&[0x410B, 0x012A])); // JSR @R1; STS PR,R1
    cpu.regs.r[1] = DATA;
    assert_eq!(cpu.step(&mut ram), Event::ExecutedPair);
    assert_eq!(cpu.regs.pc, DATA);
    assert_eq!((cpu.regs.pr, cpu.regs.r[1]), (CODE + 4, CODE + 4));
    // RTS; LDS R2,PR returns to the old PR.
    ram.code(DATA, &[0x000B, 0x422A]);
    cpu.regs.r[2] = 0x1234;
    cpu.step(&mut ram);
    assert_eq!((cpu.regs.pc, cpu.regs.pr), (CODE + 4, 0x1234));
    // Backward BSR, and the register forms relative to PC + 4.
    for (word, target, link) in [
        (0xBFFE, CODE, true),
        (0xAFFE, CODE, false),
        (0x0303, CODE + 4 + 0x100, true),
        (0x0323, CODE + 4 + 0x100, false),
    ] {
        let mut cpu = self::cpu();
        let mut ram = Ram::new(&[word, 0x0009]);
        (cpu.regs.pc, cpu.regs.pr, cpu.regs.r[3]) = (CODE, 0, 0x100);
        cpu.step(&mut ram);
        assert_eq!(cpu.regs.pc, target, "{word:04X}");
        assert_eq!(cpu.regs.pr, if link { CODE + 4 } else { 0 });
    }
}

/// Runs one step that must raise `exception` and checks the saved state.
fn raises(cpu: &mut Cpu, ram: &mut Ram, exception: Exception, saved_pc: u32) {
    let before = *cpu;
    assert_eq!(cpu.step(ram), Event::Exception(exception));
    let vbr = before.regs.vbr;
    assert_eq!(cpu.regs.pc, exception.vector().address(vbr));
    assert_eq!(cpu.expevt, exception.code());
    assert_eq!((cpu.regs.spc, cpu.regs.sgr), (saved_pc, before.regs.r[15]));
    assert_eq!(cpu.regs.sr & sr::BL, sr::BL);
    assert_eq!(cpu.regs.ssr, before.regs.sr);
}

#[test]
fn data_faults_leave_the_registers_alone() {
    // Each word uses R1 (or R1 and R2) with an unaligned address.
    for (word, address, exception) in [
        (0x6315, DATA + 1, Exception::DataAddressErrorRead), // MOV.W @R1+,R3
        (0x6316, DATA + 2, Exception::DataAddressErrorRead), // MOV.L @R1+,R3
        (0x2136, DATA + 2, Exception::DataAddressErrorWrite), // MOV.L R3,@-R1
        (0x4F07, DATA + 2, Exception::DataAddressErrorRead), // LDC.L @R15+,SR
    ] {
        let (mut cpu, mut ram) = (cpu(), Ram::new(&[word]));
        cpu.regs.r[1] = address;
        cpu.regs.r[15] = address;
        let old = cpu.regs;
        raises(&mut cpu, &mut ram, exception, CODE);
        let accessed = if word == 0x2136 { address - 4 } else { address };
        assert_eq!(cpu.tea, accessed);
        cpu.regs.set_sr(old.sr);
        assert_eq!(cpu.regs.r, old.r);
    }
    // A quadword needs eight-byte alignment.
    let (mut cpu, mut ram) = (cpu(), Ram::new(&[0xF218]));
    cpu.regs.fpscr |= fpscr::SZ;
    cpu.regs.r[1] = DATA + 4;
    raises(&mut cpu, &mut ram, Exception::DataAddressErrorRead, CODE);
}

#[test]
fn bus_faults_restart_the_instruction() {
    // MAC.L @R1+,@R2+ with a miss on the second operand.
    let (mut cpu, mut ram) = (cpu(), Ram::new(&[0x021F]));
    ram.set(DATA, 2);
    ram.set(DATA + 16, 3);
    cpu.regs.r[2] = DATA;
    cpu.regs.r[1] = DATA + 16;
    ram.miss = Some(DATA + 16);
    raises(&mut cpu, &mut ram, Exception::DataTlbMissRead, CODE);
    assert_eq!(cpu.regs.pc, 0x8C00_0400);
    assert_eq!(cpu.tea, DATA + 16);
    // The handler returns with RTE; the instruction runs again.
    ram.miss = None;
    ram.code(cpu.regs.pc, &[0x002B, 0x0009]);
    assert_eq!(cpu.step(&mut ram), Event::ExecutedPair);
    assert_eq!((cpu.regs.pc, cpu.regs.sr), (CODE, sr::MD));
    assert_eq!(cpu.regs.r[1..3], [DATA + 16, DATA]);
    assert_eq!(cpu.step(&mut ram), Event::Executed);
    assert_eq!(cpu.regs.macl, 6);
}

#[test]
fn slot_exceptions_save_the_branch() {
    // BRA with a slot that may not be there, or that faults.
    for (slot, exception) in [
        (0x8900, Exception::SlotIllegalInstruction), // BT
        (0xC320, Exception::SlotIllegalInstruction), // TRAPA
        (0xD100, Exception::SlotIllegalInstruction), // MOV.L @(0,PC),R1
        (0xC700, Exception::SlotIllegalInstruction), // MOVA
        (0x410E, Exception::SlotIllegalInstruction), // LDC R1,SR
        (0xFFFD, Exception::SlotIllegalInstruction), // Undefined
        (0x6322, Exception::DataAddressErrorRead),   // MOV.L @R2,R3
    ] {
        let (mut cpu, mut ram) = (cpu(), Ram::new(&[0xA010, slot]));
        cpu.regs.r[2] = DATA + 1;
        raises(&mut cpu, &mut ram, exception, CODE);
    }
}

#[test]
fn illegal_and_disabled_instructions() {
    let (mut cpu, mut ram) = (cpu(), Ram::new(&[0xFFFD]));
    raises(&mut cpu, &mut ram, Exception::IllegalInstruction, CODE);
    // FADD with SR.FD, alone and in a slot.
    let mut cpu = self::cpu();
    cpu.regs.sr |= sr::FD;
    let mut other = cpu;
    raises(
        &mut cpu,
        &mut Ram::new(&[0xF120]),
        Exception::FpuDisable,
        CODE,
    );
    raises(
        &mut other,
        &mut Ram::new(&[0xA010, 0xF120]),
        Exception::SlotFpuDisable,
        CODE,
    );
}

#[test]
fn user_mode_limits() {
    let user = |pc| {
        let mut cpu = cpu();
        cpu.regs.set_sr(0);
        cpu.regs.pc = pc;
        cpu
    };
    let low = CODE & 0x1FFF_FFFF;
    // STC SR,R1 is privileged; STC GBR,R1 is not.
    let mut cpu = user(low);
    raises(
        &mut cpu,
        &mut Ram::new(&[0x0102]),
        Exception::IllegalInstruction,
        low,
    );
    assert_eq!(user(low).step(&mut Ram::new(&[0x0112])), Event::Executed);
    // Code and data from 80000000 up.
    let mut cpu = user(CODE);
    let mut ram = Ram::new(&[0x0009]);
    raises(&mut cpu, &mut ram, Exception::InstructionAddressError, CODE);
    assert_eq!(cpu.tea, CODE);
    let mut cpu = user(low);
    cpu.regs.r[1] = DATA;
    raises(
        &mut cpu,
        &mut Ram::new(&[0x6212]),
        Exception::DataAddressErrorRead,
        low,
    );
    // The store queue area is open.
    let mut cpu = user(low);
    cpu.regs.r[1] = 0xE000_0000;
    assert_eq!(cpu.step(&mut Ram::new(&[0x2122])), Event::Executed);
    // An odd PC faults in either mode.
    let mut cpu = self::cpu();
    cpu.regs.pc = CODE + 1;
    raises(
        &mut cpu,
        &mut ram,
        Exception::InstructionAddressError,
        CODE + 1,
    );
}

#[test]
fn trap_and_return() {
    let (mut cpu, mut ram) = (cpu(), Ram::new(&[0xC3FF]));
    cpu.regs.r[15] = 0x99;
    raises(&mut cpu, &mut ram, Exception::Trapa, CODE + 2);
    assert_eq!((cpu.tra, cpu.expevt), (0x3FC, 0x160));
    // RTE; STC SR,R1: the slot sees the restored SR.
    cpu.regs.ssr = sr::MD | sr::T;
    ram.code(CODE + 0x100, &[0x002B, 0x0102]);
    assert_eq!(cpu.step(&mut ram), Event::ExecutedPair);
    assert_eq!((cpu.regs.pc, cpu.regs.r[1]), (CODE + 2, sr::MD | sr::T));
}

#[test]
fn an_exception_while_blocked_is_reported_and_changes_nothing() {
    for code in [[0xC320, 0x0009], [0xFFFD, 0x0009]] {
        let (mut cpu, mut ram) = (cpu(), Ram::new(&code));
        cpu.regs.sr |= sr::BL;
        let before = cpu;
        assert!(matches!(cpu.step(&mut ram), Event::Blocked(_)));
        // All but the clocks.
        let causes = |cpu: &Cpu| (cpu.tea, cpu.tra, cpu.expevt, cpu.intevt);
        assert_eq!((cpu.regs, causes(&cpu)), (before.regs, causes(&before)));
        cpu.reset(Exception::ManualReset);
        assert_eq!((cpu.regs.pc, cpu.expevt), (0xA000_0000, 0x20));
    }
}

#[test]
fn interrupts_and_sleep() {
    let (mut cpu, mut ram) = (cpu(), Ram::new(&[0x001B]));
    cpu.regs.sr |= 4 << sr::IMASK_SHIFT;
    assert_eq!(cpu.step(&mut ram), Event::Slept);
    assert_eq!(cpu.step(&mut ram), Event::Asleep);
    // Level 4 is masked; level 5 is encoded pin value 10.
    let code = irl_code(10).unwrap();
    assert!(!cpu.interrupt(code, 4));
    assert!(cpu.asleep());
    assert!(cpu.interrupt(code, 5));
    assert!(!cpu.asleep());
    assert_eq!((cpu.intevt, cpu.regs.pc), (0x340, 0x8C00_0600));
    assert_eq!(cpu.regs.spc, CODE + 2);
    assert_eq!(cpu.regs.imask(), 4);
    // Entry blocks everything, the non-maskable interrupt included.
    assert!(!cpu.interrupt(code, 15));
    assert!(!cpu.nmi(false));
    cpu.regs.set_sr(sr::MD | sr::IMASK);
    assert!(cpu.nmi(false));
    assert_eq!(cpu.intevt, 0x1C0);
}

#[test]
fn sleep_ignores_the_block() {
    let (mut cpu, mut ram) = (cpu(), Ram::new(&[0x001B]));
    let status = cpu.regs.sr | sr::BL | (4 << sr::IMASK_SHIFT);
    cpu.regs.set_sr(status);
    assert!(!cpu.interrupt(0x400, 15));
    assert_eq!(cpu.step(&mut ram), Event::Slept);
    // The level mask still holds.
    assert!(!cpu.interrupt(0x400, 4));
    assert!(cpu.interrupt(0x400, 5));
    assert_eq!((cpu.regs.ssr, cpu.regs.spc), (status, CODE + 2));
    assert!(!cpu.asleep());
    // Awake again, only an NMI that goes through the block enters.
    assert!(!cpu.nmi(false));
    assert!(cpu.nmi(true));
}

#[test]
fn fpu_exceptions() {
    // FDIV FR2,FR1 by zero with the trap enabled, alone and in a slot.
    for (code, slot) in [([0xF123, 0x0009], false), ([0xA010, 0xF123], true)] {
        let (mut cpu, mut ram) = (cpu(), Ram::new(&code));
        let enable = fpscr::DIVIDE_BY_ZERO << fpscr::ENABLE_SHIFT;
        cpu.regs.fpscr = enable;
        cpu.regs.fr[1] = 0x3F80_0000;
        raises(&mut cpu, &mut ram, Exception::FpuException, CODE);
        assert_eq!(cpu.regs.fr[1], 0x3F80_0000, "slot {slot}");
        assert_eq!(cpu.expevt, 0x120);
        assert_ne!(cpu.regs.fpscr & fpscr::CAUSE_MASK, 0);
    }
}
