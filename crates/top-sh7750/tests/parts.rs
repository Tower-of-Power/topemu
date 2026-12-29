// SPDX-License-Identifier: MPL-2.0
//! The step run in parts against the same step run at once, for every word,
//! alone and in a delay slot, with a save and a restore between all parts.
use top_sh7750::bus::{Bus, CacheOp, Fault};
use top_sh7750::cpu::{Cpu, Event};
use top_sh7750::exception::Exception;
use top_sh7750::regs::{fpscr, sr};
use top_state::{Pod, Put, StateError};

/// Below `0x80000000`, so user mode can run it too.
const CODE: u32 = 0x0C00_0000;
/// INTEVT code of the highest external request.
const IRL_15: u32 = 0x200;
const NOP: u16 = 0x0009;
/// BRA to the following instruction, so the next word is its slot.
const BRA: u16 = 0xA000;
const TAS_R1: u16 = 0x411B;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Access {
    Fetch(u32),
    Read(u32, u32),
    Write(u32, u32, u64),
    Prefetch(u32),
    Cache(CacheOp, u32),
    LoadTlb,
}

/// Two words of code and no memory: a read returns bits of its address.
struct Script {
    code: [u16; 2],
    /// Number of the data access that faults.
    fault: Option<usize>,
    data: usize,
    log: Vec<Access>,
    privilege: Vec<bool>,
}

impl Script {
    fn new(code: [u16; 2], fault: Option<usize>) -> Self {
        Self {
            code,
            fault,
            data: 0,
            log: Vec::new(),
            privilege: Vec::new(),
        }
    }
    fn note(&mut self, address: u32, access: Access) -> Result<u32, Fault> {
        self.log.push(access);
        self.data += 1;
        if self.fault == Some(self.data - 1) {
            return Err(Fault {
                exception: Exception::DataTlbMissRead,
                address,
            });
        }
        Ok(address.wrapping_mul(0x9E37_79B1))
    }
    /// Parts these accesses take: LDTLB is not a bus access.
    fn parts(&self) -> usize {
        self.log.iter().filter(|a| **a != Access::LoadTlb).count()
    }
}

impl Bus for Script {
    fn fetch(&mut self, address: u32) -> Result<u16, Fault> {
        self.log.push(Access::Fetch(address));
        Ok(self.code[((address - CODE) / 2) as usize])
    }
    fn read8(&mut self, address: u32) -> Result<u8, Fault> {
        self.note(address, Access::Read(address, 1))
            .map(|value| value.to_be_bytes()[0])
    }
    fn read16(&mut self, address: u32) -> Result<u16, Fault> {
        self.note(address, Access::Read(address, 2))
            .map(|value| u16::from_be_bytes([value.to_be_bytes()[0], value.to_be_bytes()[1]]))
    }
    fn read32(&mut self, address: u32) -> Result<u32, Fault> {
        self.note(address, Access::Read(address, 4))
    }
    fn write8(&mut self, address: u32, value: u8) -> Result<(), Fault> {
        self.note(address, Access::Write(address, 1, value.into()))
            .map(drop)
    }
    fn write16(&mut self, address: u32, value: u16) -> Result<(), Fault> {
        self.note(address, Access::Write(address, 2, value.into()))
            .map(drop)
    }
    fn write32(&mut self, address: u32, value: u32) -> Result<(), Fault> {
        self.note(address, Access::Write(address, 4, value.into()))
            .map(drop)
    }
    fn read64(&mut self, address: u32) -> Result<u64, Fault> {
        self.note(address, Access::Read(address, 8))
            .map(|value| (u64::from(value) << 17) | 5)
    }
    fn write64(&mut self, address: u32, value: u64) -> Result<(), Fault> {
        self.note(address, Access::Write(address, 8, value))
            .map(drop)
    }
    fn prefetch(&mut self, address: u32) -> Result<(), Fault> {
        self.note(address, Access::Prefetch(address)).map(drop)
    }
    fn cache_block(&mut self, op: CacheOp, address: u32) -> Result<(), Fault> {
        self.note(address, Access::Cache(op, address)).map(drop)
    }
    fn set_privileged(&mut self, value: bool) {
        self.privilege.push(value);
    }
    fn load_tlb(&mut self) {
        self.log.push(Access::LoadTlb);
    }
}

struct Bytes(Vec<u8>);
impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

/// The core after a save and a restore into another core.
fn restored(cpu: &Cpu) -> Cpu {
    let mut saved = Bytes(Vec::new());
    cpu.put(&mut saved);
    let mut other = Cpu::power_on();
    let result: Result<(), StateError> = other.get(&mut saved.0.as_slice());
    assert_eq!(result, Ok(()));
    other
}

fn core(status: u32, fpu: u32, align: u32) -> Cpu {
    let mut cpu = Cpu::power_on();
    cpu.regs.set_sr(status);
    cpu.regs.set_fpscr(fpu);
    cpu.regs.pc = CODE;
    cpu.regs.vbr = 0x8C01_0000;
    cpu.regs.ssr = sr::MD | sr::RB;
    for (i, register) in (0u32..).zip(&mut cpu.regs.r) {
        *register = 0x0C10_0000 + i * 0x108 + align;
    }
    for (i, register) in (0u32..).zip(&mut cpu.regs.fr) {
        *register = 0x3F80_0000 + i * 0x0012_3456;
    }
    cpu
}

/// Runs the step at once and in parts, and returns the number of parts.
fn compare(start: &Cpu, code: [u16; 2], fault: Option<usize>) -> usize {
    let (mut whole, mut whole_bus) = (*start, Script::new(code, fault));
    let expected = whole.step(&mut whole_bus);

    let (mut cpu, mut bus) = (*start, Script::new(code, fault));
    let mut parts = 1;
    let event = loop {
        let before = bus.parts();
        let event = cpu.part(&mut bus);
        assert!(bus.parts() <= before + 1, "{code:04X?}");
        cpu = restored(&cpu);
        if let Some(event) = event {
            break event;
        }
        assert!(cpu.mid_step());
        // A quadword must finish the step. The replay slots only store words.
        assert!(!matches!(bus.log.last(), Some(Access::Read(_, 8))));
        // What a program can see is still the state before the step.
        assert_eq!(cpu.regs, start.regs, "{code:04X?}");
        assert_eq!(cpu.clocks(), start.clocks(), "{code:04X?}");
        assert_eq!((cpu.expevt, cpu.tea), (start.expevt, start.tea));
        parts += 1;
    };
    assert!(!cpu.mid_step() && !cpu.holds_bus());
    assert_eq!((event, cpu), (expected, whole), "{code:04X?} {fault:?}");
    assert_eq!(bus.log, whole_bus.log, "{code:04X?} {fault:?}");
    assert_eq!(parts, bus.parts().max(1), "{code:04X?} {fault:?}");
    parts
}

#[test]
fn every_word_gives_the_same_step_in_parts() {
    let cores = [
        core(sr::MD, 0, 0),
        core(sr::MD | sr::S, fpscr::SZ, 0),
        core(0, fpscr::PR, 0),
        core(sr::MD, 0, 1),
    ];
    let mut longest = 0;
    for word in 0..=u16::MAX {
        for start in &cores {
            longest = longest.max(compare(start, [word, NOP], None));
            longest = longest.max(compare(start, [BRA, word], None));
        }
    }
    assert_eq!(longest, 4);
}

#[test]
fn a_fault_in_either_data_access_ends_the_step() {
    for word in 0..=u16::MAX {
        for fault in [0, 1] {
            compare(&core(sr::MD, 0, 0), [word, NOP], Some(fault));
            compare(&core(sr::MD, 0, 0), [BRA, word], Some(fault));
        }
    }
}

#[test]
fn number_of_parts() {
    let plain = core(sr::MD, 0, 0);
    // NOP; MOV.L @R2,R1; MAC.L @R2+,@R1+; TAS.B @R1; AND.B #1,@(R0,GBR).
    for (word, parts) in [(NOP, 1), (0x6122, 2), (0x012F, 3), (TAS_R1, 3), (0xCD01, 3)] {
        assert_eq!(compare(&plain, [word, NOP], None), parts, "{word:04X}");
        assert_eq!(compare(&plain, [BRA, word], None), parts + 1, "{word:04X}");
    }
    // FMOV @R2,DR2 moves its two longwords in one access.
    let wide = core(sr::MD, fpscr::SZ, 0);
    assert_eq!(compare(&wide, [0xF228, NOP], None), 2);
}

#[test]
fn suspended_calls_and_returns_keep_the_old_link_and_register_bank() {
    let mut start = core(sr::MD, 0, 0);
    // Give the preceding instruction nonzero clocks, and RTE a new bank.
    assert_eq!(
        start.step(&mut Script::new([NOP, NOP], None)),
        Event::Executed
    );
    start.regs.pc = CODE;
    // Even reserved bits of a loaded SR survive a suspended bank change.
    start.regs.sr |= 1 << 31;
    start.regs.pr = 0x1234;
    start.regs.r_bank[1] = 0x1000;
    start.regs.spc = 0x2000;
    // BSR, BSRF, JSR, RTE.
    for branch in [0xB000, 0x0003, 0x400B, 0x002B] {
        for fault in [None, Some(0), Some(1)] {
            // Suspend at the slot fetch and between the read and write.
            compare(&start, [branch, TAS_R1], fault);
        }
    }
}

#[test]
fn only_tas_keeps_the_bus() {
    let held = |code: [u16; 2]| {
        let (mut cpu, mut bus) = (core(sr::MD, 0, 0), Script::new(code, None));
        let mut held = Vec::new();
        while cpu.part(&mut bus).is_none() {
            held.push(cpu.holds_bus());
        }
        held
    };
    assert_eq!(held([TAS_R1, NOP]), [false, true]);
    assert_eq!(held([BRA, TAS_R1]), [false, false, true]);
    assert_eq!(held([0xCD01, NOP]), [false, false]);
}

#[test]
fn nothing_interrupts_a_started_step() {
    let mut cpu = core(sr::MD, 0, 0);
    let mut bus = Script::new([0x6122, NOP], None);
    assert_eq!(cpu.part(&mut bus), None);
    let pending = cpu;
    assert!(!cpu.interrupt(IRL_15, 15) && !cpu.nmi(true));
    assert_eq!(cpu, pending);
    // `step` finishes what `part` began.
    assert_eq!(cpu.step(&mut bus), Event::Executed);
    assert_eq!(bus.log.len(), 2);
    assert!(cpu.interrupt(IRL_15, 15));

    // A reset drops the rest of the step.
    let mut cpu = pending;
    cpu.reset(Exception::ManualReset);
    assert!(!cpu.mid_step());
}

#[test]
fn rte_repeats_the_slot_privilege_and_keeps_both_fetches() {
    let mut cpu = core(sr::MD, 0, 0);
    cpu.regs.ssr = 0;
    cpu.regs.spc = CODE + 8;
    let before = cpu;
    let mut bus = Script::new([0x002B, TAS_R1], None);
    assert_eq!(cpu.part(&mut bus), None);
    assert!(bus.privilege.is_empty());
    bus.code[0] = NOP;
    assert_eq!(cpu.part(&mut bus), None);
    assert_eq!(bus.privilege, [false]);
    bus.code[1] = NOP;
    assert_eq!(cpu.part(&mut bus), None);
    assert_eq!(bus.privilege, [false, false]);
    assert_eq!(cpu.regs, before.regs);
    assert_eq!((cpu.expevt, cpu.tea), (before.expevt, before.tea));
    assert_eq!(cpu.part(&mut bus), Some(Event::ExecutedPair));
    assert_eq!(bus.privilege, [false, false, false]);
    assert_eq!(cpu.regs.pc, before.regs.spc);
    assert!(!cpu.regs.privileged());
    assert!(matches!(
        bus.log.as_slice(),
        [
            Access::Fetch(_),
            Access::Fetch(_),
            Access::Read(_, 1),
            Access::Write(_, 1, _)
        ]
    ));
}
