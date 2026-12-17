// SPDX-License-Identifier: MPL-2.0
//! Thumb state: the nineteen formats of the `armv4t` header with their cycle sequences.

use crate::alu::{add_with_carry, multiply_cycles};
use crate::arm::{Block, shift_imm, shift_reg};
use crate::bus::{Bus, Kind, Size};
use crate::cpu::{BIT_T, Cpu, FLAG_C, FLAG_V};

impl Cpu {
    fn add_flags(&mut self, a: u32, b: u32, carry_in: bool) -> u32 {
        let (r, c, v) = add_with_carry(a, b, carry_in);
        self.set_nz(r);
        self.set_flag(FLAG_C, c);
        self.set_flag(FLAG_V, v);
        r
    }

    fn thumb_load<B: Bus>(&mut self, bus: &mut B, rd: usize, addr: u32, size: Size, signed: bool) {
        self.advance(bus, Kind::S);
        let value = match (size, signed) {
            (Size::Word, _) => self
                .read(bus, Kind::N, addr, Size::Word, false)
                .rotate_right(8 * (addr & 3)),
            (Size::Byte, false) => self.read(bus, Kind::N, addr, Size::Byte, false),
            (Size::Byte, true) => {
                i32::from(self.read(bus, Kind::N, addr, Size::Byte, false) as i8) as u32
            }
            (Size::Half, false) => self
                .read(bus, Kind::N, addr, Size::Half, false)
                .rotate_right(8 * (addr & 1)),
            (Size::Half, true) => {
                let half = self.read(bus, Kind::N, addr, Size::Half, false);
                if addr & 1 != 0 {
                    // Misaligned LDRSH returns the sign-extended byte at the address.
                    i32::from((half >> 8) as u8 as i8) as u32
                } else {
                    i32::from(half as u16 as i16) as u32
                }
            }
        };
        self.internal(bus, self.state.r[15]);
        self.state.r[rd] = value;
    }

    fn thumb_store<B: Bus>(&mut self, bus: &mut B, rd: usize, addr: u32, size: Size) {
        let value = self.state.r[rd];
        self.advance(bus, Kind::N);
        let value = match size {
            Size::Byte => value & 0xFF,
            Size::Half => value & 0xFFFF,
            Size::Word => value,
        };
        self.write(bus, Kind::N, addr, size, value, false);
    }

    #[allow(clippy::too_many_lines, reason = "one arm per Thumb format")]
    pub(crate) fn exec_thumb<B: Bus>(&mut self, bus: &mut B, op: u32) {
        let reg = |s: &Self, n: u32| s.state.r[(n & 7) as usize];
        let rd = (op & 7) as usize;
        match op >> 11 {
            // 1: move shifted register.
            0b00000..=0b00010 => {
                let (v, c) = shift_imm(
                    op >> 11,
                    reg(self, op >> 3),
                    (op >> 6) & 0x1F,
                    self.flag(FLAG_C),
                );
                self.advance(bus, Kind::S);
                self.set_nz(v);
                self.set_flag(FLAG_C, c);
                self.state.r[rd] = v;
            }
            // 2: add/subtract.
            0b00011 => {
                let a = reg(self, op >> 3);
                let b = if op & (1 << 10) != 0 {
                    (op >> 6) & 7
                } else {
                    reg(self, op >> 6)
                };
                self.advance(bus, Kind::S);
                self.state.r[rd] = if op & (1 << 9) != 0 {
                    self.add_flags(a, !b, true)
                } else {
                    self.add_flags(a, b, false)
                };
            }
            // 3: move/compare/add/subtract immediate.
            0b00100..=0b00111 => {
                let rd = ((op >> 8) & 7) as usize;
                let imm = op & 0xFF;
                let a = self.state.r[rd];
                self.advance(bus, Kind::S);
                match (op >> 11) & 3 {
                    0 => {
                        self.set_nz(imm);
                        self.state.r[rd] = imm;
                    }
                    1 => {
                        self.add_flags(a, !imm, true);
                    }
                    2 => self.state.r[rd] = self.add_flags(a, imm, false),
                    _ => self.state.r[rd] = self.add_flags(a, !imm, true),
                }
            }
            0b01000 => {
                if op & (1 << 10) == 0 {
                    self.thumb_alu(bus, op);
                } else {
                    self.thumb_hi(bus, op);
                }
            }
            // 6: PC-relative load.
            0b01001 => {
                let rd = ((op >> 8) & 7) as usize;
                let addr = (self.state.r[15] & !3).wrapping_add((op & 0xFF) << 2);
                self.thumb_load(bus, rd, addr, Size::Word, false);
            }
            // 7, 8: load/store with register offset.
            0b01010 | 0b01011 => {
                let addr = reg(self, op >> 3).wrapping_add(reg(self, op >> 6));
                match (op >> 9) & 7 {
                    0 => self.thumb_store(bus, rd, addr, Size::Word),
                    1 => self.thumb_store(bus, rd, addr, Size::Half),
                    2 => self.thumb_store(bus, rd, addr, Size::Byte),
                    3 => self.thumb_load(bus, rd, addr, Size::Byte, true),
                    4 => self.thumb_load(bus, rd, addr, Size::Word, false),
                    5 => self.thumb_load(bus, rd, addr, Size::Half, false),
                    6 => self.thumb_load(bus, rd, addr, Size::Byte, false),
                    _ => self.thumb_load(bus, rd, addr, Size::Half, true),
                }
            }
            // 9: load/store with immediate offset.
            0b01100..=0b01111 => {
                let byte = op & (1 << 12) != 0;
                let imm = (op >> 6) & 0x1F;
                let (size, offset) = if byte {
                    (Size::Byte, imm)
                } else {
                    (Size::Word, imm << 2)
                };
                let addr = reg(self, op >> 3).wrapping_add(offset);
                if op & (1 << 11) != 0 {
                    self.thumb_load(bus, rd, addr, size, false);
                } else {
                    self.thumb_store(bus, rd, addr, size);
                }
            }
            // 10: halfword, immediate offset.
            0b10000 | 0b10001 => {
                let addr = reg(self, op >> 3).wrapping_add(((op >> 6) & 0x1F) << 1);
                if op & (1 << 11) != 0 {
                    self.thumb_load(bus, rd, addr, Size::Half, false);
                } else {
                    self.thumb_store(bus, rd, addr, Size::Half);
                }
            }
            // 11: SP-relative.
            0b10010 | 0b10011 => {
                let rd = ((op >> 8) & 7) as usize;
                let addr = self.state.r[13].wrapping_add((op & 0xFF) << 2);
                if op & (1 << 11) != 0 {
                    self.thumb_load(bus, rd, addr, Size::Word, false);
                } else {
                    self.thumb_store(bus, rd, addr, Size::Word);
                }
            }
            // 12: load address.
            0b10100 | 0b10101 => {
                let rd = ((op >> 8) & 7) as usize;
                let base = if op & (1 << 11) != 0 {
                    self.state.r[13]
                } else {
                    self.state.r[15] & !3
                };
                self.advance(bus, Kind::S);
                self.state.r[rd] = base.wrapping_add((op & 0xFF) << 2);
            }
            0b10110 | 0b10111 => self.thumb_misc(bus, op),
            // 15: multiple load/store.
            0b11000 | 0b11001 => {
                let load = op & (1 << 11) != 0;
                let shape = Block {
                    pre: false,
                    up: true,
                    psr: false,
                    writeback: true,
                    load,
                };
                self.block_transfer(bus, shape, ((op >> 8) & 7) as usize, op & 0xFF);
            }
            // 16, 17: conditional branch and SWI.
            0b11010 | 0b11011 => {
                let cond = (op >> 8) & 0xF;
                if cond == 0xF {
                    self.swi(bus);
                } else {
                    // Condition 1110 branches always (note 18, U-1466).
                    let pc = self.state.r[15];
                    let offset = i32::from((op & 0xFF) as u8 as i8) << 1;
                    self.advance(bus, Kind::S);
                    if self.condition(cond) {
                        self.branch(bus, pc.wrapping_add_signed(offset));
                    }
                }
            }
            // 18: unconditional branch.
            0b11100 => {
                let pc = self.state.r[15];
                let offset = ((op & 0x7FF) << 21) as i32 >> 20;
                self.advance(bus, Kind::S);
                self.branch(bus, pc.wrapping_add_signed(offset));
            }
            // 19: long branch with link, first and second halfword.
            0b11110 => {
                let high = ((op & 0x7FF) << 21) as i32 >> 9;
                let pc = self.state.r[15];
                self.advance(bus, Kind::S);
                self.state.r[14] = pc.wrapping_add_signed(high);
            }
            0b11111 => {
                let target = self.state.r[14].wrapping_add((op & 0x7FF) << 1);
                let link = self.state.r[15].wrapping_sub(2) | 1;
                self.advance(bus, Kind::S);
                self.state.r[14] = link;
                self.branch(bus, target);
            }
            // The BLX suffix does not exist on ARMv4T.
            _ => self.undefined(bus),
        }
    }

    /// Format 4: ALU operations.
    fn thumb_alu<B: Bus>(&mut self, bus: &mut B, op: u32) {
        let rd = (op & 7) as usize;
        let rs = ((op >> 3) & 7) as usize;
        let a = self.state.r[rd];
        let b = self.state.r[rs];
        let carry = self.flag(FLAG_C);
        let opcode = (op >> 6) & 0xF;
        // Multiply timing tests the source register (`armv4t` note 5, consensus).
        let mul_cycles = multiply_cycles(b, true);
        if matches!(opcode, 2 | 3 | 4 | 7) {
            self.internal(bus, self.state.r[15]);
        }
        self.advance(bus, Kind::S);
        let logic = |s: &mut Self, v: u32| {
            s.set_nz(v);
            v
        };
        let result = match opcode {
            0x0 => Some(logic(self, a & b)),
            0x1 => Some(logic(self, a ^ b)),
            0x2..=0x4 | 0x7 => {
                let (v, c) = shift_reg(
                    match opcode {
                        2 => 0,
                        3 => 1,
                        4 => 2,
                        _ => 3,
                    },
                    a,
                    b & 0xFF,
                    carry,
                );
                self.set_flag(FLAG_C, c);
                Some(logic(self, v))
            }
            0x5 => Some(self.add_flags(a, b, carry)),
            0x6 => Some(self.add_flags(a, !b, carry)),
            0x8 => {
                logic(self, a & b);
                None
            }
            0x9 => Some(self.add_flags(0, !b, true)),
            0xA => {
                self.add_flags(a, !b, true);
                None
            }
            0xB => {
                self.add_flags(a, b, false);
                None
            }
            0xC => Some(logic(self, a | b)),
            0xD => {
                for _ in 0..mul_cycles {
                    self.internal(bus, self.state.r[15]);
                }
                self.set_flag(FLAG_C, false);
                Some(logic(self, a.wrapping_mul(b)))
            }
            0xE => Some(logic(self, a & !b)),
            _ => Some(logic(self, !b)),
        };
        if let Some(v) = result {
            self.state.r[rd] = v;
        }
    }

    /// Format 5: high-register operations and BX.
    fn thumb_hi<B: Bus>(&mut self, bus: &mut B, op: u32) {
        let rd = ((op & 7) | ((op >> 4) & 8)) as usize;
        let rs = ((op >> 3) & 0xF) as usize;
        let a = self.state.r[rd];
        let b = self.state.r[rs];
        self.advance(bus, Kind::S);
        match (op >> 8) & 3 {
            0 => self.write_hi(bus, rd, a.wrapping_add(b)),
            1 => {
                self.add_flags(a, !b, true);
            }
            2 => self.write_hi(bus, rd, b),
            _ => {
                if b & 1 != 0 {
                    self.state.cpsr |= BIT_T;
                } else {
                    self.state.cpsr &= !BIT_T;
                }
                self.branch(bus, b);
            }
        }
    }

    fn write_hi<B: Bus>(&mut self, bus: &mut B, rd: usize, value: u32) {
        if rd == 15 {
            self.branch(bus, value);
        } else {
            self.state.r[rd] = value;
        }
    }

    /// Formats 13 and 14: SP adjust, PUSH and POP.
    fn thumb_misc<B: Bus>(&mut self, bus: &mut B, op: u32) {
        if op & 0xFF00 == 0xB000 {
            let offset = (op & 0x7F) << 2;
            self.advance(bus, Kind::S);
            self.state.r[13] = if op & 0x80 != 0 {
                self.state.r[13].wrapping_sub(offset)
            } else {
                self.state.r[13].wrapping_add(offset)
            };
        } else if op & 0x0600 == 0x0400 {
            let load = op & (1 << 11) != 0;
            let extra = op & (1 << 8) != 0;
            let list = (op & 0xFF)
                | if extra {
                    if load { 1 << 15 } else { 1 << 14 }
                } else {
                    0
                };
            let shape = Block {
                pre: !load,
                up: load,
                psr: false,
                writeback: true,
                load,
            };
            self.block_transfer(bus, shape, 13, list);
        } else {
            self.undefined(bus);
        }
    }
}
