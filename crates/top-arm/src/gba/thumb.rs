// SPDX-License-Identifier: MPL-2.0
//! Thumb instruction dispatch and GBA-1 through GBA-6 continuations.

use top_bus::{Bus, Size};

use super::arm::nzcv;
use super::{Body, Continuation, GbaCpu, Phase};
use crate::alu::{add_with_carry, gba_multiply_carry, multiply_cycles};
use crate::arm::{Block, shift_imm};
use crate::cpu::{Exception, FLAG_C, FLAG_V};
use crate::thumb::{thumb_alu_result, thumb_alu_writes};

#[derive(Clone, Copy)]
enum Class {
    Shift,
    AddSub,
    Immediate,
    Alu,
    High,
    Literal,
    Register,
    ImmediateMem,
    Half,
    StackMem,
    Address,
    StackAdjust,
    PushPop,
    Block,
    Conditional,
    Swi,
    Branch,
    LinkPrefix,
    LinkSuffix,
    Reserved,
}

const fn thumb_table() -> [Class; 256] {
    let mut table = [Class::Reserved; 256];
    let mut hi = 0;
    while hi < table.len() {
        table[hi] = match hi {
            0x00..=0x17 => Class::Shift,
            0x18..=0x1f => Class::AddSub,
            0x20..=0x3f => Class::Immediate,
            0x40..=0x43 => Class::Alu,
            0x44..=0x47 => Class::High,
            0x48..=0x4f => Class::Literal,
            0x50..=0x5f => Class::Register,
            0x60..=0x7f => Class::ImmediateMem,
            0x80..=0x8f => Class::Half,
            0x90..=0x9f => Class::StackMem,
            0xa0..=0xaf => Class::Address,
            0xb0 => Class::StackAdjust,
            0xb4..=0xb5 | 0xbc..=0xbd => Class::PushPop,
            0xc0..=0xcf => Class::Block,
            0xd0..=0xde => Class::Conditional,
            0xdf => Class::Swi,
            0xe0..=0xe7 => Class::Branch,
            0xf0..=0xf7 => Class::LinkPrefix,
            0xf8..=0xff => Class::LinkSuffix,
            _ => Class::Reserved,
        };
        hi += 1;
    }
    table
}
static TABLE: [Class; 256] = thumb_table();

impl GbaCpu {
    pub(super) fn execute_thumb<B: Bus>(&mut self, bus: &mut B, edge: u64) {
        let op = self.s.opcode & 0xffff;
        let pc = self.reg(15);
        let rd = low(op, 0);
        let rs = low(op, 3);
        match TABLE[(op >> 8) as usize] {
            Class::Shift => {
                let (value, c) = shift_imm(op >> 11, self.reg(rs), (op >> 6) & 31, self.carry());
                self.thumb_flags(value, c, self.overflow());
                self.reg_write(rd, value);
            }
            Class::AddSub => {
                let a = self.reg(rs);
                let b = if op & 0x400 != 0 {
                    (op >> 6) & 7
                } else {
                    self.reg(low(op, 6))
                };
                let sub = op & 0x200 != 0;
                let value = self.thumb_add(a, b, sub);
                self.reg_write(rd, value);
            }
            Class::Immediate => self.thumb_immediate(op),
            Class::Alu => self.thumb_alu(op),
            Class::High => self.thumb_high(op),
            Class::Literal => self.thumb_mem(
                true,
                low(op, 8),
                (pc & !3).wrapping_add((op & 0xff) << 2),
                Size::Long,
                false,
            ),
            Class::Register => self.thumb_reg_mem(op),
            Class::ImmediateMem | Class::Half => {
                let size = if op & 0x8000 != 0 {
                    Size::Word
                } else if op & 0x1000 != 0 {
                    Size::Byte
                } else {
                    Size::Long
                };
                let address = self.reg(rs).wrapping_add(((op >> 6) & 31) * size as u32);
                self.thumb_mem(op & 0x800 != 0, rd, address, size, false);
            }
            Class::StackMem => {
                let address = self.reg(13).wrapping_add((op & 0xff) << 2);
                self.thumb_mem(op & 0x800 != 0, low(op, 8), address, Size::Long, false);
            }
            Class::Address => {
                let base = if op & 0x800 != 0 {
                    self.reg(13)
                } else {
                    pc & !3
                };
                self.reg_write(low(op, 8), base.wrapping_add((op & 0xff) << 2));
            }
            Class::StackAdjust => {
                let offset = (op & 0x7f) << 2;
                let sp = self.reg(13);
                self.reg_write(
                    13,
                    if op & 0x80 != 0 {
                        sp.wrapping_sub(offset)
                    } else {
                        sp.wrapping_add(offset)
                    },
                );
            }
            Class::PushPop | Class::Block => self.thumb_block(op),
            Class::Conditional => {
                if self.arch().condition((op >> 8) & 15) {
                    self.branch(pc.wrapping_add_signed(i32::from(op as i8) << 1));
                }
            }
            Class::Swi => self.exception(bus, Exception::Swi, edge),
            Class::Branch => self.branch(pc.wrapping_add_signed(((op << 21) as i32) >> 20)),
            Class::LinkPrefix => {
                self.reg_write(14, pc.wrapping_add_signed(((op << 21) as i32) >> 9));
            }
            Class::LinkSuffix => {
                let target = self.reg(14).wrapping_add((op & 0x7ff) << 1);
                let return_pc = pc.wrapping_sub(2);
                self.observe_call(bus, edge, target, return_pc);
                self.reg_write(14, return_pc | 1);
                self.branch(target);
            }
            Class::Reserved => self.thumb_reserved(),
        }
        if self.s.phase == Phase::Lead {
            self.retire(bus, edge);
        }
    }

    fn thumb_reserved(&mut self) {
        // Leading fetch shifted the queue, but reserved GBA-6 does not
        // increment the internal PC.
        self.s.next_fetch = self.s.regs.r[15];
    }

    fn carry(&self) -> bool {
        self.s.regs.cpsr & FLAG_C != 0
    }

    fn overflow(&self) -> bool {
        self.s.regs.cpsr & FLAG_V != 0
    }

    fn thumb_flags(&mut self, value: u32, carry: bool, overflow: bool) {
        self.set_flags(nzcv(value >> 31 != 0, value == 0, carry, overflow));
    }

    fn thumb_add(&mut self, a: u32, b: u32, sub: bool) -> u32 {
        let (value, c, v) = add_with_carry(a, if sub { !b } else { b }, sub);
        self.thumb_flags(value, c, v);
        value
    }

    fn thumb_immediate(&mut self, op: u32) {
        let rd = low(op, 8);
        let imm = op & 0xff;
        let kind = (op >> 11) & 3;
        let value = if kind == 0 {
            self.thumb_flags(imm, self.carry(), self.overflow());
            imm
        } else {
            self.thumb_add(self.reg(rd), imm, kind != 2)
        };
        if kind != 1 {
            self.reg_write(rd, value);
        }
    }

    fn thumb_alu(&mut self, op: u32) {
        let code = (op >> 6) & 15;
        let rd = low(op, 0);
        let a = self.reg(rd);
        let b = self.reg(low(op, 3));
        let (value, mut c, v) = thumb_alu_result(code, a, b, self.carry(), self.overflow());
        let clocks = match code {
            2..=4 | 7 => 1,
            13 => {
                // GBA-3 uses the old destination as the Booth multiplier.
                let m = multiply_cycles(a, true);
                c = gba_multiply_carry(b, a, 0, true, false, m);
                m
            }
            _ => 0,
        };
        if clocks == 0 {
            self.thumb_flags(value, c, v);
            if thumb_alu_writes(code) {
                self.reg_write(rd, value);
            }
        } else {
            self.s.cont = Continuation {
                rd,
                result: value,
                flags: Some(nzcv(value >> 31 != 0, value == 0, c, v)),
                ..Continuation::default()
            };
            self.internal(clocks as u16, Body::Result);
        }
    }

    fn thumb_high(&mut self, op: u32) {
        let rd = ((op & 7) | ((op >> 4) & 8)) as u8;
        let b = self.reg(((op >> 3) & 15) as u8);
        match (op >> 8) & 3 {
            0 => self.result(rd, self.reg(rd).wrapping_add(b)),
            1 => {
                self.thumb_add(self.reg(rd), b, true);
            }
            2 => self.result(rd, b),
            // Bit 7 is ignored: there is no link form on ARMv4T (GBA-6).
            _ => self.bx(b),
        }
    }

    fn thumb_reg_mem(&mut self, op: u32) {
        let address = self.reg(low(op, 3)).wrapping_add(self.reg(low(op, 6)));
        let kind = (op >> 9) & 7;
        let (size, signed) = match kind {
            0 | 4 => (Size::Long, false),
            1 | 5 => (Size::Word, false),
            3 => (Size::Byte, true),
            7 => (
                if address & 1 == 0 {
                    Size::Word
                } else {
                    Size::Byte
                },
                true,
            ),
            _ => (Size::Byte, false),
        };
        self.thumb_mem(kind >= 3, low(op, 0), address, size, signed);
    }

    fn thumb_mem(&mut self, load: bool, rd: u8, address: u32, size: Size, signed: bool) {
        self.data(Continuation {
            body: if load { Body::Load } else { Body::Store },
            address,
            size,
            rd,
            signed,
            result: self.reg(rd),
            ..Continuation::default()
        });
    }

    fn thumb_block(&mut self, op: u32) {
        let stack = op >> 12 == 0xb;
        let load = op & 0x800 != 0;
        let push = stack && !load;
        let extra = if stack && op & 0x100 != 0 {
            if load { 1 << 15 } else { 1 << 14 }
        } else {
            0
        };
        self.start_block(
            Block {
                pre: push,
                up: !push,
                psr: false,
                writeback: true,
                load,
            },
            if stack { 13 } else { low(op, 8) },
            (op & 0xff) as u16 | extra,
            stack,
        );
    }
}

const fn low(op: u32, shift: u32) -> u8 {
    ((op >> shift) & 7) as u8
}
