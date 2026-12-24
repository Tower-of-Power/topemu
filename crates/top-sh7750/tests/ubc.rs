// SPDX-License-Identifier: MPL-2.0
//! User break controller. The expected values come from chapter 20 of the
//! SH7750 hardware manual (crate reference 2): its bit tables, the settings of
//! §20.5 and the masking table of §20.3.9.
use std::collections::HashMap;

use top_sh7750::bus::{Bus, CacheOp, Fault};
use top_sh7750::cpu::{Cpu, Event};
use top_sh7750::exception::Exception;
use top_sh7750::regs::sr;
use top_sh7750::ubc::Ubc;

const BARA: u32 = 0xFF20_0000;
const BAMRA: u32 = 0xFF20_0004;
const BBRA: u32 = 0xFF20_0008;
const BARB: u32 = 0xFF20_000C;
const BAMRB: u32 = 0xFF20_0010;
const BBRB: u32 = 0xFF20_0014;
const BDRB: u32 = 0xFF20_0018;
const BDMRB: u32 = 0xFF20_001C;
const BRCR: u32 = 0xFF20_0020;
const BASRA: u32 = 0xFF00_0014;
const BASRB: u32 = 0xFF00_0018;

const CMFA: u32 = 0x8000;
const CMFB: u32 = 0x4000;
const PCBA: u32 = 0x0400;
const DBEB: u32 = 0x0080;
const SEQ: u32 = 0x0008;
const UBDE: u32 = 0x0001;

const BEFORE: Event = Event::Exception(Exception::UserBreakBefore);
const AFTER: Event = Event::Exception(Exception::UserBreakAfter);

const VBR: u32 = 0x0010_0000;
const CODE: u32 = 0x0000_1000;
const DATA: u32 = 0x0012_3450;

const NOP: u16 = 0x0009;
const RTE: u16 = 0x002B;
const TRAPA: u16 = 0xC300;
/// BRA to the second instruction after the slot.
const BRA: u16 = 0xA001;
/// MOV.B, MOV.W, MOV.L from the address in R1 to R2.
const LOAD: [u16; 3] = [0x6210, 0x6211, 0x6212];
/// MOV.B, MOV.W, MOV.L from R2 to the address in R1.
const STORE: [u16; 3] = [0x2120, 0x2121, 0x2122];
/// MOV.L from R0 and R2 to the address in R1.
const STORE_R0: u16 = 0x2102;
const PREF: u16 = 0x0183;
const OCBI: u16 = 0x0193;
const TAS: u16 = 0x411B;
/// FMOV of a pair from the address in R1, with FPSCR.SZ set.
const LOAD_PAIR: u16 = 0xF018;

/// Code where the test puts it, NOP elsewhere, zero as data.
#[derive(Default)]
struct Memory {
    code: HashMap<u32, u16>,
    data: HashMap<u32, u32>,
    /// Fetches from here miss the TLB.
    miss: Option<u32>,
}

impl Bus for Memory {
    fn fetch(&mut self, address: u32) -> Result<u16, Fault> {
        if self.miss == Some(address) {
            return Err(Fault {
                exception: Exception::InstructionTlbMiss,
                address,
            });
        }
        Ok(self.code.get(&address).copied().unwrap_or(NOP))
    }
    fn read8(&mut self, address: u32) -> Result<u8, Fault> {
        self.read32(address).map(|value| value.to_le_bytes()[0])
    }
    fn read16(&mut self, address: u32) -> Result<u16, Fault> {
        self.read32(address)
            .map(|value| u16::from_le_bytes([value.to_le_bytes()[0], value.to_le_bytes()[1]]))
    }
    fn read32(&mut self, address: u32) -> Result<u32, Fault> {
        Ok(self.data.get(&address).copied().unwrap_or(0))
    }
    fn write8(&mut self, address: u32, value: u8) -> Result<(), Fault> {
        self.write32(address, value.into())
    }
    fn write16(&mut self, address: u32, value: u16) -> Result<(), Fault> {
        self.write32(address, value.into())
    }
    fn write32(&mut self, address: u32, value: u32) -> Result<(), Fault> {
        self.data.insert(address, value);
        Ok(())
    }
    fn prefetch(&mut self, _: u32) -> Result<(), Fault> {
        Ok(())
    }
    fn cache_block(&mut self, _: CacheOp, _: u32) -> Result<(), Fault> {
        Ok(())
    }
    fn load_tlb(&mut self) {}
}

struct Machine {
    cpu: Cpu,
    ubc: Ubc,
    memory: Memory,
    asid: u32,
}

impl Machine {
    /// Code at `pc` and a core about to run it with SR.BL clear.
    fn new(pc: u32, code: &[u16]) -> Self {
        let mut cpu = Cpu::power_on();
        cpu.regs.set_sr(sr::MD);
        cpu.regs.pc = pc;
        cpu.regs.vbr = VBR;
        cpu.regs.dbr = 0x0020_0000;
        cpu.regs.r[1] = DATA;
        cpu.regs.fpscr = 0;
        Self {
            cpu,
            ubc: Ubc::new(),
            memory: Memory {
                code: (pc..).step_by(2).zip(code.iter().copied()).collect(),
                ..Memory::default()
            },
            asid: 0,
        }
    }

    fn set(&mut self, registers: &[(u32, u32)]) {
        for &(register, value) in registers {
            assert!(self.ubc.write(register, value), "{register:X}");
        }
    }

    fn step(&mut self) -> Event {
        self.ubc.step(&mut self.cpu, &mut self.memory, self.asid)
    }

    fn flags(&self) -> u32 {
        self.ubc.read(BRCR).unwrap() & (CMFA | CMFB)
    }

    /// Checks the entry of a break that saved `spc`.
    fn entered(&self, spc: u32) {
        assert_eq!(self.cpu.regs.pc, VBR + 0x100);
        assert_eq!(self.cpu.regs.spc, spc);
        assert_eq!(self.cpu.expevt, 0x1E0);
    }
}

#[test]
fn registers() {
    let mut ubc = Ubc::new();
    for (register, kept) in [
        (BARA, u32::MAX),
        (BASRA, 0xFF),
        (BAMRA, 0x0F),
        (BBRA, 0x7F),
        (BARB, u32::MAX),
        (BASRB, 0xFF),
        (BAMRB, 0x0F),
        (BBRB, 0x7F),
        (BDRB, u32::MAX),
        (BDMRB, u32::MAX),
        (BRCR, 0xC4C9),
    ] {
        assert_eq!(ubc.read(register), Some(0));
        assert!(ubc.write(register, u32::MAX));
        assert_eq!(ubc.read(register), Some(kept), "{register:X}");
    }
    assert_eq!(ubc.read(0xFF20_0024), None);
    assert!(!ubc.write(0xFF20_0024, 0));
}

#[test]
fn fetch_examples_of_the_manual() {
    // Channel A after 00000404 in space 80, channel B before any address from
    // 00008000 to 000083FE in space 70.
    let first = [
        (BASRA, 0x80),
        (BARA, 0x0000_0404),
        (BAMRA, 0x00),
        (BASRB, 0x70),
        (BARB, 0x0000_8010),
        (BAMRB, 0x01),
        (BRCR, 0x0400),
        (BBRA, 0x0014),
        (BBRB, 0x0014),
    ];
    for (pc, asid, event, flags) in [
        (0x404, 0x80, AFTER, CMFA),
        (0x404, 0x70, Event::Executed, 0),
        (0x402, 0x80, Event::Executed, 0),
        (0x8000, 0x70, BEFORE, CMFB),
        (0x83FE, 0x70, BEFORE, CMFB),
        (0x8400, 0x70, Event::Executed, 0),
        (0x7FFE, 0x70, Event::Executed, 0),
        (0x8000, 0x80, Event::Executed, 0),
    ] {
        let mut m = Machine::new(pc, &[]);
        m.set(&first);
        m.asid = asid;
        assert_eq!(m.step(), event, "{pc:X} {asid:X}");
        assert_eq!(m.flags(), flags);
        if event == AFTER {
            m.entered(pc + 2);
        } else if event == BEFORE {
            m.entered(pc);
        }
    }
    // A fetch is no write, and an odd address never matches a fetch.
    for (space, address, bbr) in [(0x80, 0x0002_7128, 0x1A), (0x70, 0x0003_1415, 0x14)] {
        let mut m = Machine::new(address & !1, &[]);
        m.asid = space;
        m.set(&[(BASRB, space), (BARB, address), (BBRB, bbr)]);
        assert_eq!(m.step(), Event::Executed);
        assert_eq!(m.flags(), 0);
    }
}

#[test]
fn sequence_example_of_the_manual() {
    // Channel A before 00037226 in space 80, then channel B before 0003722E in
    // space 70.
    let set = [
        (BASRA, 0x80),
        (BARA, 0x0003_7226),
        (BASRB, 0x70),
        (BARB, 0x0003_722E),
        (BRCR, 0x0008),
        (BBRA, 0x0016),
        (BBRB, 0x0016),
    ];
    let mut m = Machine::new(0x0003_7226, &[]);
    m.set(&set);
    m.asid = 0x80;
    assert_eq!(m.step(), Event::Executed);
    assert_eq!(m.flags(), 0, "channel A sets no flag in a sequence");
    m.asid = 0x70;
    for _ in 0..3 {
        assert_eq!(m.step(), Event::Executed);
    }
    assert_eq!(m.step(), BEFORE);
    m.entered(0x0003_722E);
    assert_eq!(m.flags(), CMFB);
    // The match of channel B ended the sequence.
    m.cpu.regs.set_sr(sr::MD);
    m.cpu.regs.pc = 0x0003_722E;
    assert_eq!(m.step(), Event::Executed);
    // Clearing SEQ ends it too.
    m.asid = 0x80;
    m.cpu.regs.pc = 0x0003_7226;
    m.step();
    m.set(&[(BRCR, 0), (BRCR, SEQ)]);
    m.asid = 0x70;
    m.cpu.regs.pc = 0x0003_722E;
    assert_eq!(m.step(), Event::Executed);
}

#[test]
fn data_examples_of_the_manual() {
    // Channel A: a read at 00123456 in space 80, by the size of the access.
    // Channel B: A512 written as a word to 000AB000 to 000ABFFE in space 70.
    let set = [
        (BASRA, 0x80),
        (BARA, 0x0012_3456),
        (BASRB, 0x70),
        (BARB, 0x000A_BCDE),
        (BAMRB, 0x02),
        (BDRB, 0x0000_A512),
        (BRCR, 0x0080),
        (BBRA, 0x0024),
        (BBRB, 0x002A),
    ];
    for (code, address, asid, value, flags) in [
        (LOAD[2], 0x0012_3454, 0x80, 0, CMFA),
        (LOAD[1], 0x0012_3456, 0x80, 0, CMFA),
        (LOAD[0], 0x0012_3456, 0x80, 0, CMFA),
        (LOAD[1], 0x0012_3454, 0x80, 0, 0),
        (LOAD[0], 0x0012_3457, 0x80, 0, 0),
        (LOAD[1], 0x0012_3456, 0x70, 0, 0),
        (STORE[1], 0x0012_3456, 0x80, 0, 0),
        (STORE[1], 0x000A_B000, 0x70, 0xA512, CMFB),
        (STORE[1], 0x000A_BFFE, 0x70, 0xA512, CMFB),
        (STORE[1], 0x000A_C000, 0x70, 0xA512, 0),
        (STORE[1], 0x000A_B000, 0x70, 0xA513, 0),
        (STORE[2], 0x000A_B000, 0x70, 0xA512, 0),
        (LOAD[1], 0x000A_B000, 0x70, 0, 0),
    ] {
        let mut m = Machine::new(CODE, &[code]);
        m.set(&set);
        m.asid = asid;
        m.cpu.regs.r[1] = address;
        m.cpu.regs.r[2] = value;
        let event = m.step();
        assert_eq!(m.flags(), flags, "{code:X} at {address:X}");
        if flags == 0 {
            assert_eq!(event, Event::Executed);
        } else {
            assert_eq!(event, AFTER);
            m.entered(CODE + 2);
        }
    }
}

#[test]
fn address_masks() {
    // BAMA2, BAMA1, BAMA0 and the lowest address bit that still counts.
    for (mask, bit) in [
        (0x0, Some(1)),
        (0x1, Some(10)),
        (0x2, Some(12)),
        (0x3, None),
        (0x8, Some(16)),
        (0x9, Some(20)),
    ] {
        for flipped in 1..32 {
            let mut m = Machine::new(CODE ^ 1 << flipped, &[]);
            m.set(&[(BARA, CODE), (BAMRA, mask), (BBRA, 0x14)]);
            m.step();
            let matched = bit.is_none_or(|bit| flipped < bit);
            assert_eq!(m.flags() != 0, matched, "mask {mask} bit {flipped}");
        }
    }
    // Bit 2 ignores the address space number.
    let mut m = Machine::new(CODE, &[]);
    m.asid = 5;
    m.set(&[(BARA, CODE), (BAMRA, 4), (BBRA, 0x14)]);
    assert_eq!(m.step(), BEFORE);
}

#[test]
fn sizes_and_directions() {
    let codes = [
        (LOAD[0], 0x25),
        (LOAD[1], 0x26),
        (LOAD[2], 0x27),
        (LOAD_PAIR, 0x64),
        (STORE[0], 0x29),
        (STORE[1], 0x2A),
        (STORE[2], 0x2B),
    ];
    for (code, own) in codes {
        for (_, condition) in codes {
            let mut m = Machine::new(CODE, &[code]);
            m.cpu.regs.fpscr = 1 << 20;
            m.set(&[(BARA, DATA), (BBRA, condition)]);
            assert_eq!(
                m.step() == AFTER,
                own == condition,
                "{code:X} {condition:X}"
            );
        }
    }
    // An access and a fetch selected together; no direction selects nothing.
    let mut m = Machine::new(CODE, &[]);
    m.set(&[(BARA, CODE), (BBRA, 0x3C)]);
    assert_eq!(m.step(), BEFORE);
    let mut m = Machine::new(CODE, &[]);
    m.set(&[(BARA, CODE), (BBRA, 0x30)]);
    assert!(!m.ubc.on());
    assert_eq!(m.step(), Event::Executed);
}

#[test]
fn forms_without_data() {
    // PREF reads a longword and OCBI writes one; with DBEB neither matches.
    for (code, bbr) in [(PREF, 0x27), (OCBI, 0x2B)] {
        for (brcr, event) in [(0, AFTER), (DBEB, Event::Executed)] {
            let mut m = Machine::new(CODE, &[code]);
            m.set(&[(BARB, DATA), (BDMRB, u32::MAX), (BRCR, brcr), (BBRB, bbr)]);
            assert_eq!(m.step(), event, "{code:X} {brcr:X}");
        }
    }
    // TAS.B is one read and one write.
    for bbr in [0x25, 0x29] {
        let mut m = Machine::new(CODE, &[TAS]);
        m.set(&[(BARA, DATA), (BBRA, bbr)]);
        assert_eq!(m.step(), AFTER);
    }
}

#[test]
fn data_condition() {
    // Bytes compare with both low bytes; half a pair is enough.
    let set = [(BARB, DATA), (BRCR, DBEB)];
    for (code, bbr, data, mask, event) in [
        (LOAD[0], 0x25, 0xFFFF_5555, 0, AFTER),
        (LOAD[0], 0x25, 0x0000_0055, 0, Event::Executed),
        (LOAD[1], 0x26, 0xFFFF_4455, 0, AFTER),
        (LOAD[2], 0x27, 0x2233_4455, 0, AFTER),
        (LOAD[2], 0x27, 0x0033_4455, 0, Event::Executed),
        (LOAD[2], 0x27, 0x0033_4455, 0xFF00_0000, AFTER),
        (LOAD_PAIR, 0x64, 0x2233_4455, 0, AFTER),
        (LOAD_PAIR, 0x64, 0x6677_8899, 0, AFTER),
        (LOAD_PAIR, 0x64, 0x2233_8899, 0, Event::Executed),
    ] {
        let mut m = Machine::new(CODE, &[code]);
        m.cpu.regs.fpscr = 1 << 20;
        m.memory.data.insert(DATA, 0x2233_4455);
        m.memory.data.insert(DATA + 4, 0x6677_8899);
        m.set(&set);
        m.set(&[(BDRB, data), (BDMRB, mask), (BBRB, bbr)]);
        assert_eq!(m.step(), event, "{code:X} {data:X}");
    }
}

#[test]
fn delay_slots() {
    // Before the slot: the break saves the branch, which has not run.
    let mut m = Machine::new(CODE, &[BRA, STORE_R0]);
    m.set(&[(BARA, CODE + 2), (BBRA, 0x14)]);
    let before = m.cpu.regs;
    assert_eq!(m.step(), BEFORE);
    m.entered(CODE);
    assert_eq!(m.cpu.regs.ssr, before.sr);
    assert!(m.memory.data.is_empty());
    // After the branch or after its slot: both have run.
    for address in [CODE, CODE + 2] {
        let mut m = Machine::new(CODE, &[BRA, STORE_R0]);
        m.set(&[(BARA, address), (BRCR, PCBA), (BBRA, 0x14)]);
        assert_eq!(m.step(), AFTER);
        m.entered(CODE + 6);
        assert_eq!(m.memory.data.len(), 1);
    }
    // The slot of RTE cannot break before.
    let mut m = Machine::new(CODE, &[RTE, NOP]);
    m.cpu.regs.ssr = sr::MD;
    m.cpu.regs.spc = 0x4000;
    m.set(&[(BARA, CODE + 2), (BBRA, 0x14)]);
    assert_eq!(m.step(), Event::ExecutedPair);
    assert_eq!(m.cpu.regs.pc, 0x4000);
}

#[test]
fn order_with_other_exceptions() {
    // The break before an instruction comes before its fetch miss, also in a
    // slot.
    let mut m = Machine::new(CODE, &[]);
    m.memory.miss = Some(CODE);
    m.set(&[(BARA, CODE), (BBRA, 0x14)]);
    assert_eq!(m.step(), BEFORE);
    let mut m = Machine::new(CODE, &[BRA]);
    m.memory.miss = Some(CODE + 2);
    m.set(&[(BARA, CODE + 2), (BBRA, 0x14)]);
    assert_eq!(m.step(), BEFORE);
    m.entered(CODE);
    // TRAPA wins over the break after it; the flag is set.
    let mut m = Machine::new(CODE, &[TRAPA]);
    m.set(&[(BARA, CODE), (BRCR, PCBA), (BBRA, 0x14)]);
    assert_eq!(m.step(), Event::Exception(Exception::Trapa));
    assert_eq!(m.flags(), CMFA);
    // An instruction that runs again leaves no flag behind.
    let mut m = Machine::new(CODE, &[0xFFFD]);
    m.set(&[(BARA, CODE), (BRCR, PCBA), (BBRA, 0x14)]);
    assert_eq!(m.step(), Event::Exception(Exception::IllegalInstruction));
    assert_eq!(m.flags(), 0);
}

#[test]
fn masking_by_the_block_bit() {
    // Rows of the table: BL before and after, then what happens to a break
    // before the instruction, after it and on its data access.
    let block = |on: bool| sr::MD | if on { sr::BL } else { 0 };
    for (from, to, accepted) in [
        (false, false, [true, true, true]),
        (true, false, [false, false, true]),
        (false, true, [true, false, false]),
        (true, true, [false, false, false]),
    ] {
        for (kind, accepted) in accepted.into_iter().enumerate() {
            // LDC.L @R1+,SR reads the new SR from memory.
            let mut m = Machine::new(CODE, &[0x4107]);
            m.cpu.regs.set_sr(block(from));
            m.memory.data.insert(DATA, block(to));
            m.set(match kind {
                0 => &[(BARA, CODE), (BBRA, 0x14)],
                1 => &[(BARA, CODE), (BRCR, PCBA), (BBRA, 0x14)],
                _ => &[(BARA, DATA), (BBRA, 0x24)],
            });
            let event = m.step();
            let wanted = match (accepted, kind) {
                (false, _) => Event::Executed,
                (true, 0) => BEFORE,
                (true, _) => AFTER,
            };
            assert_eq!(event, wanted, "{from} {to} {kind}");
            assert_eq!(m.flags(), CMFA);
        }
    }
}

#[test]
fn two_channels_at_one_point() {
    // §20.3.9 note 4: after 110 on channel A and before 112 on channel B are
    // one break with both flags.
    let mut m = Machine::new(0x110, &[]);
    m.set(&[
        (BARA, 0x110),
        (BARB, 0x112),
        (BRCR, PCBA),
        (BBRA, 0x14),
        (BBRB, 0x14),
    ]);
    assert_eq!(m.step(), AFTER);
    m.entered(0x112);
    assert_eq!(m.flags(), CMFA | CMFB);
}

#[test]
fn debug_vector() {
    let mut m = Machine::new(CODE, &[]);
    m.cpu.regs.r[15] = 0x1234;
    m.set(&[(BARA, CODE), (BRCR, UBDE), (BBRA, 0x14)]);
    assert_eq!(m.step(), BEFORE);
    assert_eq!(m.cpu.regs.pc, 0x0020_0000);
    assert_eq!(m.cpu.regs.spc, CODE);
    assert_eq!(m.cpu.regs.sgr, 0x1234);
}

#[test]
fn a_watched_step_does_what_a_plain_one_does() {
    // Channels that never match: the same end and the same memory.
    for code in [
        &[NOP][..],
        &[BRA, STORE_R0],
        &[TAS],
        &[LOAD[2]],
        &[STORE[1]],
        &[RTE, NOP],
        &[0xFFFD],
    ] {
        let mut plain = Machine::new(CODE, code);
        let mut watched = Machine::new(CODE, code);
        watched.set(&[(BARA, 2), (BBRA, 0x3C), (BARB, 2), (BBRB, 0x3C)]);
        assert_eq!(plain.step(), watched.step());
        assert_eq!(plain.cpu, watched.cpu);
        assert_eq!(plain.memory.data, watched.memory.data);
    }
}
