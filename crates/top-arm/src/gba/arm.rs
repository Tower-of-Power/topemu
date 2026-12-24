// SPDX-License-Identifier: MPL-2.0
//! ARM dispatch and execution phases for the GBA profile (GBA-1 through GBA-6).

use top_bus::{Bus, Size};

use super::{Body, Continuation, GbaCpu, Phase, Writeback};
use crate::alu::{gba_multiply_carry, multiply_cycles};
use crate::arm::{Block, Class, dp_result, gba_class_of, shift_imm, shift_reg};
use crate::cpu::{Exception, FLAG_C, FLAG_N, FLAG_V, FLAG_Z};

impl GbaCpu {
    pub(super) fn execute_arm<B: Bus>(&mut self, bus: &mut B, edge: u64) {
        let op = self.s.opcode;
        let class = gba_class_of(op);
        if self.arch().condition(op >> 28) {
            match class {
                Class::DpReg | Class::DpImm => {
                    if class == Class::DpReg && op & 0x10 != 0 {
                        self.s.cont.result = self.reg(reg(op, 8)) & 0xff;
                        self.internal(1, Body::ArmShift);
                    } else {
                        self.arm_dp(class == Class::DpImm, None);
                    }
                }
                Class::Mrs => {
                    let value = if op & (1 << 22) == 0 {
                        self.s.regs.cpsr
                    } else {
                        self.spsr().unwrap_or(self.s.regs.cpsr)
                    };
                    let rd = reg(op, 12);
                    if rd == 15 {
                        self.s.next_fetch = value.wrapping_add(4);
                    } else {
                        self.reg_write(rd, value);
                    }
                }
                Class::MsrReg => self.arm_msr(self.reg(reg(op, 0))),
                Class::MsrImm => self.arm_msr((op & 0xff).rotate_right(((op >> 8) & 15) * 2)),
                Class::Bx => self.bx(self.reg(reg(op, 0))),
                Class::Mul | Class::MulLong => self.arm_multiply(class == Class::MulLong),
                Class::Swp => self.data(Continuation {
                    body: Body::SwapRead,
                    size: if op & (1 << 22) != 0 {
                        Size::Byte
                    } else {
                        Size::Long
                    },
                    address: self.late_reg(reg(op, 16)),
                    rd: reg(op, 12),
                    result: self.late_reg(reg(op, 0)),
                    ..Continuation::IDLE
                }),
                Class::Half | Class::Single => self.arm_transfer(class == Class::Half),
                Class::Block => self.start_block(
                    Block {
                        pre: op & (1 << 24) != 0,
                        up: op & (1 << 23) != 0,
                        psr: op & (1 << 22) != 0,
                        writeback: op & (1 << 21) != 0,
                        load: op & (1 << 20) != 0,
                    },
                    reg(op, 16),
                    op as u16,
                    false,
                ),
                Class::Branch => {
                    let pc = self.reg(15);
                    let offset = (((op & 0x00ff_ffff) << 8) as i32) >> 6;
                    let target = pc.wrapping_add_signed(offset);
                    if op & (1 << 24) != 0 {
                        let return_pc = pc.wrapping_sub(4);
                        self.observe_call(bus, edge, target, return_pc);
                        self.reg_write(14, return_pc);
                    }
                    self.branch(target);
                }
                Class::Swi => self.exception(bus, Exception::Swi, edge),
                // Classes of later levels are not in this decoder's table.
                _ => self.exception(bus, Exception::Undefined, edge),
            }
        }
        if self.s.phase == Phase::Lead {
            self.retire(bus, edge);
        }
    }

    pub(super) fn arm_dp(&mut self, immediate: bool, register_shift: Option<u32>) {
        let op = self.s.opcode;
        let carry = self.s.regs.cpsr & FLAG_C != 0;
        let overflow = self.s.regs.cpsr & FLAG_V != 0;
        let read = |r| {
            if register_shift.is_some() {
                self.late_reg(r)
            } else {
                self.reg(r)
            }
        };
        let (b, shifter_c) = if immediate {
            let rotate = ((op >> 8) & 15) * 2;
            let value = (op & 0xff).rotate_right(rotate);
            (value, if rotate == 0 { carry } else { value >> 31 != 0 })
        } else if let Some(amount) = register_shift {
            shift_reg(op >> 5, read(reg(op, 0)), amount, carry)
        } else {
            shift_imm(op >> 5, read(reg(op, 0)), (op >> 7) & 31, carry)
        };
        let code = (op >> 21) & 15;
        let rd = reg(op, 12);
        let (value, c, v) = dp_result(code, read(reg(op, 16)), b, carry, shifter_c, overflow);
        if op & (1 << 20) != 0 && !(rd == 15 && self.restore_cpsr()) {
            self.set_flags(nzcv(value >> 31 != 0, value == 0, c, v));
        }
        if !(8..=11).contains(&code) {
            self.result(rd, value);
        }
    }

    fn arm_msr(&mut self, value: u32) {
        let op = self.s.opcode;
        let mut mask = 0;
        for byte in 0..4 {
            if op & (1 << (16 + byte)) != 0 {
                mask |= 0xff << (8 * byte);
            }
        }
        if op & (1 << 22) != 0 {
            if let Some(old) = self.spsr() {
                self.set_spsr((old & !mask) | (value & mask));
            }
        } else {
            if !self.privileged() {
                mask &= 0xff00_0000;
            }
            self.set_cpsr((self.s.regs.cpsr & !mask) | (value & mask));
        }
    }

    fn late_reg(&self, n: u8) -> u32 {
        self.reg(n).wrapping_add(if n == 15 { 4 } else { 0 })
    }

    fn arm_transfer(&mut self, half: bool) {
        let op = self.s.opcode;
        let load = op & (1 << 20) != 0;
        let wb = op & (1 << 21) != 0;
        let pre = op & (1 << 24) != 0;
        let rn = reg(op, 16);
        let rd = reg(op, 12);
        let base = self.reg(rn);
        let signed = half && op & 0x40 != 0;
        let offset = if half {
            if op & (1 << 22) != 0 {
                ((op >> 4) & 0xf0) | (op & 15)
            } else {
                self.reg(reg(op, 0))
            }
        } else if op & (1 << 25) == 0 {
            op & 0xfff
        } else {
            shift_imm(
                op >> 5,
                self.reg(reg(op, 0)),
                (op >> 7) & 31,
                self.s.regs.cpsr & FLAG_C != 0,
            )
            .0
        };
        let updated = if op & (1 << 23) != 0 {
            base.wrapping_add(offset)
        } else {
            base.wrapping_sub(offset)
        };
        let address = if pre { updated } else { base };
        let writeback = (!pre || wb).then_some(Writeback {
            reg: rn,
            value: updated,
        });
        if signed && !load {
            self.s.cont.writeback = writeback;
            self.internal(1, Body::SignedStore);
            return;
        }
        let size = if half {
            if signed && (op & 0x20 == 0 || address & 1 != 0) {
                Size::Byte
            } else {
                Size::Word
            }
        } else if op & (1 << 22) != 0 {
            Size::Byte
        } else {
            Size::Long
        };
        self.data(Continuation {
            body: if load { Body::Load } else { Body::Store },
            address,
            size,
            rd,
            signed,
            result: self.late_reg(rd),
            writeback,
            unprivileged: !half && !pre && wb,
            ..Continuation::IDLE
        });
    }

    fn arm_multiply(&mut self, long: bool) {
        let op = self.s.opcode;
        let rm = self.late_reg(reg(op, 0));
        let rs = self.late_reg(reg(op, 8));
        let rd_hi = reg(op, 16);
        let rd_lo = reg(op, 12);
        let signed = !long || op & (1 << 22) != 0;
        let accumulate = op & (1 << 21) != 0;
        let accumulator = if accumulate {
            let low = u64::from(self.late_reg(rd_lo));
            if long {
                low | (u64::from(self.late_reg(rd_hi)) << 32)
            } else {
                low
            }
        } else {
            0
        };
        let product = if signed {
            (i64::from(rm as i32) * i64::from(rs as i32)) as u64
        } else {
            u64::from(rm) * u64::from(rs)
        };
        let result = product.wrapping_add(accumulator);
        let iterations = multiply_cycles(rs, signed);
        let flags = (op & (1 << 20) != 0).then(|| {
            let value = if long {
                result
            } else {
                u64::from(result as u32)
            };
            nzcv(
                value >> if long { 63 } else { 31 } != 0,
                value == 0,
                gba_multiply_carry(rm, rs, accumulator, signed, long, iterations),
                self.s.regs.cpsr & FLAG_V != 0,
            )
        });
        self.s.cont = Continuation {
            rd: if long { rd_lo } else { rd_hi },
            result: result as u32,
            flags,
            rd_hi,
            second_result: (result >> 32) as u32,
            ..Continuation::IDLE
        };
        self.internal(
            (iterations + u32::from(long) + u32::from(accumulate)) as u16,
            if long {
                Body::MultiplyLong
            } else {
                Body::Result
            },
        );
    }

    pub(super) fn set_flags(&mut self, flags: u32) {
        self.s.regs.cpsr = (self.s.regs.cpsr & !0xf000_0000) | flags;
    }
}

#[expect(
    clippy::fn_params_excessive_bools,
    reason = "the four independent ARM status flags"
)]
pub(super) fn nzcv(n: bool, z: bool, c: bool, v: bool) -> u32 {
    (u32::from(n) * FLAG_N)
        | (u32::from(z) * FLAG_Z)
        | (u32::from(c) * FLAG_C)
        | (u32::from(v) * FLAG_V)
}

const fn reg(op: u32, shift: u32) -> u8 {
    ((op >> shift) & 15) as u8
}
