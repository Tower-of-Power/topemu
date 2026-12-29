// SPDX-License-Identifier: MPL-2.0
//! Thumb state: the nineteen formats of the `armv4t` header with their cycle sequences.

use crate::alu::{add_with_carry, multiply_cycles};
use crate::arm::{Block, shift_imm, shift_reg};
use crate::bus::{Bus, CostClass, Kind, Size};
use crate::cpu::{ArmCore, BIT_F, BIT_I, FLAG_C, FLAG_V, Mode};
use crate::level::{Arch, Level};
use crate::v6::{bits, psr};

/// Register-only Thumb ALU operation. Each operation writes N/Z.
pub(crate) fn thumb_alu_result(opcode: u32, a: u32, b: u32, c: bool, v: bool) -> (u32, bool, bool) {
    match opcode {
        0 | 8 => (a & b, c, v),
        1 => (a ^ b, c, v),
        2..=4 | 7 => {
            let ty = if opcode == 7 { 3 } else { opcode - 2 };
            let (value, carry) = shift_reg(ty, a, b & 0xff, c);
            (value, carry, v)
        }
        5 => add_with_carry(a, b, c),
        6 => add_with_carry(a, !b, c),
        9 => add_with_carry(0, !b, true),
        10 => add_with_carry(a, !b, true),
        11 => add_with_carry(a, b, false),
        12 => (a | b, c, v),
        13 => (a.wrapping_mul(b), false, v),
        14 => (a & !b, c, v),
        _ => (!b, c, v),
    }
}

pub(crate) const fn thumb_alu_writes(opcode: u32) -> bool {
    !matches!(opcode, 8 | 10 | 11)
}

impl<L: Level> ArmCore<L> {
    fn add_flags(&mut self, a: u32, b: u32, carry_in: bool) -> u32 {
        let (r, c, v) = add_with_carry(a, b, carry_in);
        self.set_nz(r);
        self.set_flag(FLAG_C, c);
        self.set_flag(FLAG_V, v);
        r
    }

    fn thumb_load<B: Bus>(&mut self, bus: &mut B, rd: usize, addr: u32, size: Size, signed: bool) {
        self.record_cost(CostClass::Load);
        self.advance(bus, Kind::S);
        let value = match (size, signed) {
            (Size::Word, _) => self.load_single_word(bus, Kind::N, addr),
            (Size::Byte, false) => self.read(bus, Kind::N, addr, Size::Byte, false),
            (Size::Byte, true) => {
                i32::from(self.read(bus, Kind::N, addr, Size::Byte, false) as i8) as u32
            }
            (Size::Half, signed) => self.load_single_half(bus, Kind::N, addr, signed),
        };
        self.internal(bus, self.state.r[15]);
        if self.data_aborted() {
            return;
        }
        self.state.r[rd] = value;
    }

    fn thumb_store<B: Bus>(&mut self, bus: &mut B, rd: usize, addr: u32, size: Size) {
        self.record_cost(CostClass::Store);
        let value = self.state.r[rd];
        self.advance(bus, Kind::N);
        match size {
            Size::Byte => self.write(bus, Kind::N, addr, Size::Byte, value & 0xFF, false),
            Size::Half => self.store_single_half(bus, Kind::N, addr, value),
            Size::Word => self.store_single_word(bus, Kind::N, addr, value),
        }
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
                    } else {
                        self.record_cost(CostClass::NotExecuted);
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
            // The BLX suffix. Bit 0 set is undefined.
            0b11101 if L::ARCH >= Arch::V5T && op & 1 == 0 => {
                let target = self.state.r[14].wrapping_add((op & 0x7FF) << 1) & !3;
                let link = self.state.r[15].wrapping_sub(2) | 1;
                self.advance(bus, Kind::S);
                self.state.r[14] = link;
                self.branch_exchange(bus, target);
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
            self.record_cost(CostClass::AluRegisterShift);
            self.internal(bus, self.state.r[15]);
        }
        self.advance(bus, Kind::S);
        if opcode == 0xD {
            self.record_cost(CostClass::Multiply);
            for _ in 0..mul_cycles {
                self.internal(bus, self.state.r[15]);
            }
        }
        let (value, c, v) = thumb_alu_result(opcode, a, b, carry, self.flag(FLAG_V));
        self.set_nz(value);
        // A multiply leaves the carry alone from ARMv5T on.
        if L::ARCH < Arch::V5T || opcode != 0xD {
            self.set_flag(FLAG_C, c);
        }
        self.set_flag(FLAG_V, v);
        if thumb_alu_writes(opcode) {
            self.state.r[rd] = value;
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
                if L::ARCH >= Arch::V5T && op & (1 << 7) != 0 {
                    // BLX: R15 is one step further on since the fetch.
                    self.state.r[14] = self.state.r[15].wrapping_sub(4) | 1;
                }
                self.branch_exchange(bus, b);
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
        } else if L::ARCH >= Arch::V5T && op & 0xFF00 == 0xBE00 {
            self.breakpoint(bus);
        } else if L::ARCH >= Arch::V6 && op & 0xFF00 == 0xB200 {
            let rd = (op & 7) as usize;
            let rm = self.state.r[((op >> 3) & 7) as usize];
            let kind = match (op >> 6) & 3 {
                0 => bits::Extend::SignedHalf,
                1 => bits::Extend::SignedByte,
                2 => bits::Extend::UnsignedHalf,
                _ => bits::Extend::UnsignedByte,
            };
            self.advance(bus, Kind::S);
            self.state.r[rd] = bits::extend(kind, rm, 0, None);
        } else if L::ARCH >= Arch::V6 && op & 0xFF00 == 0xBA00 {
            let rd = (op & 7) as usize;
            let rm = self.state.r[((op >> 3) & 7) as usize];
            let value = match (op >> 6) & 3 {
                0 => bits::rev(rm),
                1 => bits::rev16(rm),
                3 => bits::revsh(rm),
                _ => {
                    self.undefined(bus);
                    return;
                }
            };
            self.advance(bus, Kind::S);
            self.state.r[rd] = value;
        } else if L::ARCH >= Arch::V6 && op & 0xFFF7 == 0xB650 {
            self.advance(bus, Kind::S);
            self.set_flag(psr::E, op & 8 != 0);
        } else if L::ARCH >= Arch::V6 && op & 0xFFE8 == 0xB660 {
            self.advance(bus, Kind::S);
            if self.mode() != Some(Mode::User) {
                let masks = (op & 7) << 6;
                debug_assert_eq!(masks & !(psr::A | BIT_I | BIT_F), 0);
                if op & 0x10 != 0 {
                    self.state.cpsr |= masks;
                } else {
                    self.state.cpsr &= !masks;
                }
            }
        } else {
            self.undefined(bus);
        }
    }
}
