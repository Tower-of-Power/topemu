// SPDX-License-Identifier: MPL-2.0
//! Processor clock, instruction issue, traps and control flow.
use crate::bus::{Port, R4600Bus, Reset, WRITEBACK};
use crate::cache::Cache;
use crate::cp0::{BEV, CU1, ERL, ERROR_EPC, FR, STATUS};
use crate::{Cp0, Fpu, Registers, Tlb};
use top_state::Pod;

pub const RESET_VECTOR: u64 = 0xffff_ffff_bfc0_0000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    Busy,
    Retired,
    Exception(u8),
    Standby,
    Reset,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Fault {
    Wait,
    Code(u8),
    Miss(u8),
    Cop(u8),
}
pub(crate) enum Flow {
    Next,
    Branch(u64),
    Annul,
    Return(u64),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Timing {
    #[id(1)]
    pub hold: u8,
    #[id(2)]
    pub hi: u8,
    #[id(3)]
    pub lo: u8,
    #[id(4)]
    pub multiply: u8,
    #[id(5)]
    fp_ready: [u8; 32],
    #[id(6)]
    pub condition: u8,
    #[id(7)]
    load_reg: u8,
    #[id(8)]
    load_wait: u8,
}
impl Timing {
    const CLEAR: Self = Self {
        hold: 0,
        hi: 0,
        lo: 0,
        multiply: 0,
        fp_ready: [0; 32],
        condition: 0,
        load_reg: 0,
        load_wait: 0,
    };
    pub fn load(&mut self, reg: u32) {
        self.load_reg = reg as u8;
        self.load_wait = 2;
    }
    fn tick(&mut self) {
        for counter in [
            &mut self.hi,
            &mut self.lo,
            &mut self.multiply,
            &mut self.condition,
            &mut self.load_wait,
        ]
        .into_iter()
        .chain(self.fp_ready.iter_mut())
        {
            *counter = counter.saturating_sub(1);
        }
    }
    pub(crate) fn valid(&self) -> bool {
        self.hold <= 3
            && self.load_reg < 32
            && self.load_wait <= 2
            && self.hi <= 74
            && self.lo <= 75
            && self.multiply <= 74
            && self.condition <= 4
            && self.fp_ready.iter().all(|&wait| wait <= 61)
    }
    // A wide operand in paired mode aliases two independently usable singles.
    fn lanes(reg: u32, wide: bool, fr: bool) -> core::ops::RangeInclusive<usize> {
        let n = reg as usize;
        if wide && !fr {
            (n & !1)..=(n | 1)
        } else {
            n..=n
        }
    }
    pub fn fp_write(&mut self, reg: u32, wide: bool, fr: bool, latency: u8) {
        self.fp_ready[Self::lanes(reg, wide, fr)].fill(latency);
    }
    fn blocked(&self, word: u32, fr: bool) -> bool {
        let op = word >> 26;
        let rs = (word >> 21) & 31;
        let rt = (word >> 16) & 31;
        let rd = (word >> 11) & 31;
        let func = word & 63;
        if self.load_wait != 0 && self.load_reg != 0 {
            let dep = u32::from(self.load_reg);
            let reads_base = match op {
                2 | 3 | 15..=19 => false,
                0 => !matches!(func, 0 | 2 | 3 | 16 | 18 | 56 | 58 | 59 | 60 | 62 | 63),
                _ => true,
            };
            let reads_target = matches!(
                op,
                0 | 4 | 5 | 20 | 21 | 26 | 27 | 34 | 38 | 40..=46 | 56 | 60 | 63
            ) || (matches!(op, 16 | 17) && matches!(rs, 4..=6));
            if (reads_base && dep == rs) || (reads_target && dep == rt) {
                return true;
            }
        }
        let fp = |n, wide| Self::lanes(n, wide, fr).any(|i| self.fp_ready[i] != 0);
        match op {
            0 => match func {
                16 | 17 => self.hi != 0,
                18 | 19 => self.lo != 0,
                24..=31 => self.multiply != 0 || self.hi != 0 || self.lo != 0,
                _ => false,
            },
            17 => match rs {
                8 | 2 => self.condition != 0,
                0 | 1 | 4 | 5 => fp(rd, rs & 1 != 0),
                16 | 17 | 20 | 21 => {
                    let wide = rs & 1 != 0;
                    fp(rd, wide)
                        || (!(4..48).contains(&func) && fp(rt, wide))
                        || (func < 48 && fp((word >> 6) & 31, Fpu::wide_result(rs, func)))
                        || (matches!(func, 2..=4) && self.multiply != 0)
                }
                _ => false,
            },
            49 | 53 | 57 | 61 => fp(rt, matches!(op, 53 | 61)),
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Cpu {
    #[id(1)]
    pub regs: Registers,
    #[id(2)]
    pub cp0: Cp0,
    #[id(3)]
    pub fpu: Fpu,
    #[id(4)]
    pub tlb: Tlb,
    #[id(5)]
    pub(crate) icache: Cache,
    #[id(6)]
    pub(crate) dcache: Cache,
    #[id(7)]
    pub(crate) port: Port,
    #[id(8)]
    pub(crate) timing: Timing,
    #[id(9)]
    pub(crate) instruction: Option<u32>,
    #[id(10)]
    pub(crate) redirected: bool,
    #[id(11)]
    pub(crate) waiting: bool,
}

impl Default for Cpu {
    fn default() -> Self {
        Self::new()
    }
}
impl Cpu {
    /// KI reference profile with little-endian lanes and enabled timer.
    #[must_use]
    pub fn new() -> Self {
        Self::with_mode(0)
    }
    /// Low mode bits sampled at reset. Bit 8 selects big endian, bit 11
    /// suppresses timer delivery. The board supplies the clock externally.
    #[must_use]
    pub fn with_mode(mode: u16) -> Self {
        Self {
            regs: Registers::RESET,
            cp0: Cp0::new(mode),
            fpu: Fpu::RESET,
            tlb: Tlb::EMPTY,
            icache: Cache::EMPTY,
            dcache: Cache::EMPTY,
            port: Port::EMPTY,
            timing: Timing::CLEAR,
            instruction: None,
            redirected: true,
            waiting: false,
        }
    }
    /// Cold reset cancels every transaction. On soft reset or NMI the board
    /// must keep the handshake for a pending writeback and drop other requests.
    pub fn reset(&mut self, reset: Reset) {
        if reset == Reset::ColdReset {
            *self = Self::with_mode(self.cp0.mode);
            return;
        }
        self.cp0.r[ERROR_EPC] = self.restart_pc();
        self.cp0.r[STATUS] &= !(1 << 20);
        self.cp0.r[STATUS] |= ERL
            | BEV
            | if reset == Reset::SoftReset {
                1 << 20
            } else {
                0
            };
        self.redirect(RESET_VECTOR);
        self.icache.cancel_fill();
        self.dcache.cancel_fill();
        // The buffer owns the dirty bytes even if the victim has already
        // been invalidated. Keep its beat number and acceptance state too.
        if self.port.req.kind != WRITEBACK {
            self.port = Port::EMPTY;
        }
        self.timing = Timing::CLEAR;
    }
    fn restart_pc(&self) -> u64 {
        let pc = self.regs.pc;
        if self.regs.delay_slot {
            pc.wrapping_sub(4)
        } else if self.regs.nullify_next {
            pc.wrapping_add(4)
        } else {
            pc
        }
    }
    fn redirect(&mut self, target: u64) {
        self.regs.pc = target;
        self.regs.delay_slot = false;
        self.regs.nullify_next = false;
        self.regs.reservation = None;
        self.instruction = None;
        self.waiting = false;
        self.redirected = true;
    }
    fn finish(&mut self, result: Result<Flow, Fault>) -> Step {
        let flow = match result {
            Err(Fault::Wait) => return Step::Busy,
            Err(fault) => {
                let (code, cop) = match fault {
                    Fault::Code(c) | Fault::Miss(c) => (c, 0),
                    Fault::Cop(n) => (11, n),
                    Fault::Wait => unreachable!(),
                };
                let vector = self.cp0.enter(
                    self.regs.pc,
                    self.regs.delay_slot,
                    code,
                    cop,
                    matches!(fault, Fault::Miss(_)),
                );
                self.redirect(vector);
                return Step::Exception(code);
            }
            Ok(flow) => flow,
        };
        self.instruction = None;
        let r = &mut self.regs;
        self.redirected = r.delay_slot;
        r.pc = if r.delay_slot {
            r.branch_target
        } else {
            r.pc.wrapping_add(4)
        };
        r.delay_slot = false;
        match flow {
            Flow::Branch(target) => {
                r.branch_target = target;
                r.delay_slot = true;
            }
            Flow::Annul => r.nullify_next = true,
            Flow::Return(target) => self.redirect(target),
            Flow::Next => {}
        }
        Step::Retired
    }
    /// Advance exactly one core clock. A stalled request retains its
    /// acceptance state, and an issued instruction keeps its original PC.
    pub fn clock(&mut self, bus: &mut impl R4600Bus) -> Step {
        let pins = bus.pins();
        if let Some(reset) = pins.reset {
            self.reset(reset);
            return Step::Reset;
        }
        self.cp0.tick(pins.interrupts);
        self.timing.tick();
        self.service(bus);
        if self.timing.hold != 0 {
            self.timing.hold -= 1;
            return Step::Busy;
        }
        if self.regs.nullify_next {
            self.regs.pc = self.regs.pc.wrapping_add(4);
            self.regs.nullify_next = false;
            return Step::Busy;
        }
        if self.waiting && !self.cp0.pending() {
            return Step::Standby;
        }
        self.waiting = false;
        let word = if let Some(word) = self.instruction {
            word
        } else {
            if self.cp0.pending()
                && self.cp0.r[STATUS] & 7 == 1
                && self.port.result.is_none()
                && self.port.idle()
            {
                return self.finish(Err(Fault::Code(0)));
            }
            match self.fetch() {
                Ok(word) => {
                    self.instruction = Some(word);
                    word
                }
                Err(fault) => return self.finish(Err(fault)),
            }
        };
        if self.timing.blocked(word, self.cp0.r[STATUS] & FR != 0) {
            return Step::Busy;
        }
        let result = self.execute(word);
        self.finish(result)
    }
    /// Run to one retirement, trap, reset or standby. Use clock when a
    /// board must arbitrate between beats or can withhold ready indefinitely.
    pub fn step(&mut self, bus: &mut impl R4600Bus) -> Step {
        loop {
            let result = self.clock(bus);
            if result != Step::Busy {
                return result;
            }
        }
    }
    pub(crate) fn unsupported_cop(&self, n: u8) -> Fault {
        if self.cp0.r[STATUS] & (1 << (28 + n)) == 0 {
            Fault::Cop(n)
        } else {
            Fault::Code(10)
        }
    }
    fn system(&mut self, word: u32, rs: u32, rt: u32, rd: u32) -> Result<Flow, Fault> {
        if self.cp0.privilege() != 0 && self.cp0.r[STATUS] & (1 << 28) == 0 {
            return Err(Fault::Cop(0));
        }
        if matches!(rs, 1 | 5) && !self.cp0.wide() {
            return Err(Fault::Code(10));
        }
        let index = rd as usize;
        match rs {
            0 => self.regs.word(rt, self.cp0.read(index) as u32),
            1 => self.regs.set(rt, self.cp0.read(index)),
            4 | 5 => {
                let value = self.regs.get(rt);
                self.cp0.write(
                    index,
                    if rs == 4 {
                        crate::regs::sign(value as u32)
                    } else {
                        value
                    },
                );
            }
            16..=31 => match word & 63 {
                1 | 2 | 6 | 8 => self.tlb.operation(&mut self.cp0, word & 63),
                24 => return Ok(Flow::Return(self.cp0.eret())),
                32 => {
                    if !self.port.idle() {
                        return Err(Fault::Wait);
                    }
                    self.waiting = true;
                }
                _ => return Err(Fault::Code(10)),
            },
            _ => return Err(Fault::Code(10)),
        }
        if rs < 16 {
            self.timing.hold = 1;
        }
        Ok(Flow::Next)
    }
    fn execute(&mut self, word: u32) -> Result<Flow, Fault> {
        let op = word >> 26;
        let rs = (word >> 21) & 31;
        let rt = (word >> 16) & 31;
        let rd = (word >> 11) & 31;
        let a = self.regs.get(rs);
        let imm = i64::from(word as i16) as u64;
        let addr = a.wrapping_add(imm);
        match op {
            0 => return self.special(word, rs, rt, rd),
            1..=7 | 20..=23 => return self.branch(word, op, rs, rt),
            8 => self.regs.word(
                rt,
                (a as i32).checked_add(imm as i32).ok_or(Fault::Code(12))? as u32,
            ),
            9 => self.regs.word(rt, addr as u32),
            10 => self.regs.set(rt, u64::from((a as i64) < (imm as i64))),
            11 => self.regs.set(rt, u64::from(a < imm)),
            12 => self.regs.set(rt, a & (imm & 65535)),
            13 => self.regs.set(rt, a | (imm & 65535)),
            14 => self.regs.set(rt, a ^ (imm & 65535)),
            15 => self.regs.word(rt, word << 16),
            16 => return self.system(word, rs, rt, rd),
            17 => {
                if self.cp0.r[STATUS] & CU1 == 0 {
                    return Err(Fault::Cop(1));
                }
                return self.cop1(word, rs, rt, rd);
            }
            18 | 19 => return Err(self.unsupported_cop((op - 16) as u8)),
            24 | 25 if self.cp0.wide() => {
                let value = if op == 24 {
                    (a as i64).checked_add(imm as i64).ok_or(Fault::Code(12))? as u64
                } else {
                    addr
                };
                self.regs.set(rt, value);
            }
            47 => {
                if self.cp0.privilege() != 0 && self.cp0.r[STATUS] & (1 << 28) == 0 {
                    return Err(Fault::Cop(0));
                }
                self.cache_op(rt, addr)?;
            }
            26 | 27 | 32..=46 | 48..=63 => self.memory(op, rt, addr)?,
            _ => return Err(Fault::Code(10)),
        }
        Ok(Flow::Next)
    }
}
