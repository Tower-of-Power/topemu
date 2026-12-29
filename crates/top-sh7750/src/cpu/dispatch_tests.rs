// SPDX-License-Identifier: MPL-2.0
//! Compare the two ways of choosing an instruction handler.
use super::*;

impl Cpu {
    // The dispatch order at 1b9a1d593, before routing by flags. Both
    // versions use the same instruction implementations.
    fn original_dispatch<B: Bus + ?Sized>(
        &mut self,
        bus: &mut B,
        word: u16,
        pc: u32,
        in_slot: bool,
    ) -> Result<Next, Stop> {
        let raise = |exception| Err(Stop::Raise(exception, None));
        let illegal = if in_slot {
            Exception::SlotIllegalInstruction
        } else {
            Exception::IllegalInstruction
        };
        let Some(entry) = decode::lookup(word) else {
            return raise(illegal);
        };
        let has = |bit: u8| entry.flags & bit != 0;
        if (has(flag::PRIVILEGED) && !self.regs.privileged())
            || (in_slot && has(flag::SLOT_ILLEGAL))
        {
            return raise(illegal);
        }
        if has(flag::FPU) && self.regs.sr & sr::FD != 0 {
            return raise(if in_slot {
                Exception::SlotFpuDisable
            } else {
                Exception::FpuDisable
            });
        }
        let double = self.regs.fpscr & fpscr::PR != 0;
        self.clocks += timing::of(entry.op, double).map_or(1, |timing| timing.issue.into());
        if let Some(next) = self.branch(entry.op, word, pc) {
            return Ok(next);
        }
        match entry.op {
            Op::Trapa => {
                // TRA keeps its value when SR.BL turns the trap into a reset.
                if self.regs.sr & sr::BL == 0 {
                    self.tra = exception::tra(decode::imm8(word));
                }
                raise(Exception::Trapa)
            }
            Op::Sleep => Ok(Next::Sleep),
            Op::Ldtlb => {
                bus.load_tlb();
                Ok(Next::Follow)
            }
            Op::Mova => {
                self.regs.r[0] = decode::pc_relative_long(pc, word);
                Ok(Next::Follow)
            }
            op => {
                if execute_register(&mut self.regs, op, word)
                    || execute_memory(&mut self.regs, bus, op, word, pc)?
                    || execute_fpu(&mut self.regs, op, word)?
                {
                    Ok(Next::Follow)
                } else {
                    Err(Stop::Unimplemented(op))
                }
            }
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
enum Access {
    Read(u32, u8),
    Write(u32, u8, u64),
    Prefetch(u32),
    Cache(CacheOp, u32),
    LoadTlb,
}

// One decoded word can make at most two operand accesses.
#[derive(Debug, Default, Eq, PartialEq)]
struct Trace([Option<Access>; 2]);

impl Trace {
    fn record(&mut self, access: Access) {
        let index = usize::from(self.0[0].is_some());
        assert!(self.0[index].replace(access).is_none());
    }
}

impl Bus for Trace {
    fn fetch(&mut self, _: u32) -> Result<u16, Fault> {
        unreachable!("dispatch starts after fetch")
    }
    fn read8(&mut self, address: u32) -> Result<u8, Fault> {
        self.record(Access::Read(address, 1));
        Ok(0x81)
    }
    fn read16(&mut self, address: u32) -> Result<u16, Fault> {
        self.record(Access::Read(address, 2));
        Ok(0x8123)
    }
    fn read32(&mut self, address: u32) -> Result<u32, Fault> {
        self.record(Access::Read(address, 4));
        Ok(address ^ 0x8123_4567)
    }
    fn write8(&mut self, address: u32, value: u8) -> Result<(), Fault> {
        self.record(Access::Write(address, 1, value.into()));
        Ok(())
    }
    fn write16(&mut self, address: u32, value: u16) -> Result<(), Fault> {
        self.record(Access::Write(address, 2, value.into()));
        Ok(())
    }
    fn write32(&mut self, address: u32, value: u32) -> Result<(), Fault> {
        self.record(Access::Write(address, 4, value.into()));
        Ok(())
    }
    fn prefetch(&mut self, address: u32) -> Result<(), Fault> {
        self.record(Access::Prefetch(address));
        Ok(())
    }
    fn cache_block(&mut self, op: CacheOp, address: u32) -> Result<(), Fault> {
        self.record(Access::Cache(op, address));
        Ok(())
    }
    fn load_tlb(&mut self) {
        self.record(Access::LoadTlb);
    }
}

/// Run with `top-cargo test --release -p top-sh7750 --lib dispatch_tests -- --ignored`.
#[test]
#[ignore = "all 65536 words in every privilege, FD, PR and SZ combination, alone and in a slot"]
fn all_words_match_the_original_dispatch() {
    const PC: u32 = 0x0C00_0000;
    for status in [0, sr::MD, sr::FD, sr::MD | sr::FD] {
        for mode in [0, fpscr::SZ, fpscr::PR, fpscr::PR | fpscr::SZ] {
            let mut start = Cpu::power_on();
            start.regs.set_sr(status);
            start.regs.set_fpscr(mode);
            start.regs.pc = PC;
            for (i, reg) in (0u32..).zip(&mut start.regs.r) {
                *reg = PC + 0x1000 + i * 0x108;
            }
            for (i, reg) in (0u32..).zip(&mut start.regs.fr) {
                *reg = 0x3F80_0000 + i * 0x0012_3456;
            }
            for slot in [false, true] {
                for word in 0..=u16::MAX {
                    let (mut old, mut new) = (start, start);
                    let (mut a, mut b) = (Trace::default(), Trace::default());
                    let expected = old.original_dispatch(&mut a, word, PC, slot);
                    let actual = new.execute(&mut b, word, PC, slot);
                    assert_eq!(
                        (actual, new, b),
                        (expected, old, a),
                        "{word:04X} SR={status:08X} FPSCR={mode:08X} slot={slot}"
                    );
                }
            }
        }
    }
}
