// SPDX-License-Identifier: MPL-2.0
//! Control transfers and stack micro-operations (crate notes 4 and 5).

use crate::{AP, CY, FP, IS, OV, Phase, S, SP, State, Z};

fn bank(psw: u32) -> usize {
    if psw & IS != 0 {
        0
    } else {
        1 + ((psw >> 24) & 3) as usize
    }
}

impl State {
    fn install_psw(&mut self, value: u32) {
        let from = bank(self.regs.psw);
        let to = bank(value);
        if from != to {
            self.regs.pr[from] = self.regs.r[SP];
            self.regs.r[SP] = self.regs.pr[to];
        }
        self.regs.psw = value;
    }

    pub(super) fn condition(&self, code: u8) -> bool {
        let flags = self.regs.psw;
        let less = (flags & S != 0) ^ (flags & OV != 0);
        let test = match (code >> 1) & 7 {
            0 => flags & OV != 0,
            1 => flags & CY != 0,
            2 => flags & Z != 0,
            3 => flags & (CY | Z) != 0,
            4 => flags & S != 0,
            5 => true,
            6 => less,
            _ => less || flags & Z != 0,
        };
        test ^ (code & 1 != 0)
    }

    pub(super) fn branch(&mut self, displacement: u32) {
        let op = self.flight.op;
        let target = self.regs.pc.wrapping_add(displacement);
        let take = match op {
            0x48 => return self.link(target),
            0xc6 | 0xc7 => {
                let spec = self.flight.format;
                let code = ((spec >> 5) << 1) | (op & 1);
                let counter = &mut self.regs.r[usize::from(spec & 31)];
                if code == 11 {
                    *counter == 0
                } else {
                    *counter = counter.wrapping_sub(1);
                    *counter != 0 && self.condition(code)
                }
            }
            _ => self.condition(op),
        };
        if take {
            self.flight.next = target;
        }
        self.finish();
    }

    pub(super) fn push(&mut self, phase: Phase, value: u32) {
        self.regs.r[SP] = self.regs.r[SP].wrapping_sub(4);
        self.request(phase, self.regs.r[SP], 4, u64::from(value));
    }

    pub(super) fn pop(&mut self, phase: Phase) {
        self.request(phase, self.regs.r[SP], 4, 0);
    }

    fn link(&mut self, target: u32) {
        let return_pc = self.flight.next;
        self.flight.next = target;
        self.push(Phase::Link, return_pc);
    }

    pub(super) fn enter(&mut self, vector: u16, code: u32, detail: u32) {
        let old = self.regs.psw;
        self.flight.saved = old;
        self.flight.vector = vector;
        self.flight.counter = code;
        let mut psw = (old & !0x2b07_0000) | 0x8000_0000;
        if vector == 2 || vector >= 64 {
            psw |= IS;
        } else if (24..28).contains(&vector) {
            psw |= u32::from(vector - 24) << 24;
        }
        self.install_psw(psw);
        match vector {
            21 | 24..=27 => self.push(Phase::Detail, detail),
            48..=63 => self.push(Phase::Code, code),
            _ => self.push(Phase::SavePsw, old),
        }
    }

    fn multiple(&mut self) {
        let bits = self.flight.counter;
        if bits == 0 {
            self.finish();
        } else if self.flight.op & !1 == 0xec {
            let reg = 31 - bits.leading_zeros();
            let value = if reg == 31 {
                self.regs.psw
            } else {
                self.regs.r[reg as usize]
            };
            self.flight.counter &= !(1 << reg);
            self.push(Phase::PushMask, value);
        } else {
            let width = if bits == 1 << 31 { 2 } else { 4 };
            self.request(Phase::PopMask, self.regs.r[SP], width, 0);
        }
    }

    pub(super) fn single(&mut self) {
        let op = self.flight.op & !1;
        let value = self.flight.args[0].value as u32;
        let width = self.width();
        match op {
            0xd0..=0xd4 | 0xd8..=0xdc => {
                let result = self.arithmetic(value, 1, width, op < 0xd8, false);
                self.write_result(u64::from(result));
            }
            0xd6 => {
                self.flight.next = value;
                self.finish();
            }
            0xde => {
                self.push(Phase::Write, self.regs.r[FP]);
                self.regs.r[FP] = self.regs.r[SP];
                self.regs.r[SP] = self.regs.r[SP].wrapping_sub(value);
            }
            0xe0 => {
                self.arithmetic(value, 255, 1, true, false);
                self.write_result(255);
            }
            0xe2 | 0xea | 0xfa => self.pop(Phase::ReturnPc),
            0xe4 | 0xec => {
                self.flight.counter = value;
                self.multiple();
            }
            0xe6 => self.write_result(u64::from(self.flight.saved)),
            0xe8 => self.link(value),
            0xee => self.push(Phase::Write, value),
            0xf0..=0xf4 => {
                self.flags(value, width, false, false);
                self.finish();
            }
            0xf6 => self.write_result(u64::from(self.regs.psw)),
            0xf8 if self.condition((value >> 4) as u8) => {
                let vector = 48 + (value as u16 & 15);
                self.enter(vector, (u32::from(vector) << 24) | 4, 0);
            }
            0xf8 => self.finish(),
            _ => self.stop(),
        }
    }

    pub(super) fn control_resume(&mut self, phase: Phase, value: u32) {
        if matches!(
            phase,
            Phase::Pop
                | Phase::RestoreFp
                | Phase::ReturnPc
                | Phase::ReturnAp
                | Phase::ReturnPsw
                | Phase::PopMask
        ) {
            self.regs.r[SP] = self.regs.r[SP].wrapping_add(4);
        }
        match phase {
            Phase::Input => self.loaded(u64::from(value)),
            Phase::Output | Phase::Link => self.finish(),
            Phase::Ack => self.enter(64 + value as u16, 0, 0),
            Phase::Detail => self.push(Phase::Code, self.flight.counter),
            Phase::Code => self.push(Phase::SavePsw, self.flight.saved),
            Phase::SavePsw => self.push(Phase::SavePc, self.flight.next),
            Phase::SavePc => {
                let base = self.regs.pr[5] & !0xfff;
                self.request(
                    Phase::Vector,
                    base + 4 * u32::from(self.flight.vector),
                    4,
                    0,
                );
            }
            Phase::Vector => {
                self.flight.next = value;
                self.finish();
            }
            Phase::Call => {
                self.regs.r[AP] = self.flight.args[1].value as u32;
                self.link(self.flight.args[0].value as u32);
            }
            Phase::Pop => {
                self.flight.saved = value;
                self.operand();
            }
            Phase::PushMask => self.multiple(),
            Phase::PopMask => {
                let reg = self.flight.counter.trailing_zeros();
                if reg == 31 {
                    self.regs.psw = (self.regs.psw & !0xffff) | value;
                } else {
                    self.regs.r[reg as usize] = value;
                }
                self.flight.counter &= self.flight.counter - 1;
                self.multiple();
            }
            Phase::RestoreFp => {
                self.regs.r[FP] = value;
                self.finish();
            }
            Phase::ReturnPc => {
                self.flight.next = value;
                match self.flight.op & !1 {
                    0xca => self.finish(),
                    0xe2 => self.pop(Phase::ReturnAp),
                    _ => self.pop(Phase::ReturnPsw),
                }
            }
            Phase::ReturnPsw | Phase::ReturnAp => {
                self.regs.r[SP] = self.regs.r[SP].wrapping_add(self.flight.args[0].value as u32);
                if phase == Phase::ReturnPsw {
                    self.install_psw(value);
                } else {
                    self.regs.r[AP] = value;
                }
                self.finish();
            }
            _ => self.stop(),
        }
    }
}
