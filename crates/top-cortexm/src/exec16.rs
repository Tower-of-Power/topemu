// SPDX-License-Identifier: MPL-2.0
//! The 16-bit Thumb instructions (tier T0 and the 16-bit additions of T1: `IT`, `CBZ`, `CBNZ`),
//! plus the load, store and multiple-register helpers the 32-bit forms share.

use crate::alu::{Shift, add_with_carry, cond_passed, decode_imm_shift, shift_c};
use crate::bus::{Bus, Stop};
use crate::ctx::{Ctx, NO_REG, sign_extend};

impl<B: Bus> Ctx<'_, B> {
    /// A single load into R0..R14 with its cost and pipelining bookkeeping.
    pub(crate) fn ld(
        &mut self,
        rt: u32,
        a: u32,
        bytes: u32,
        signed: bool,
        base: u32,
        index: u32,
    ) -> Result<(), Stop> {
        self.single_cost(base, index);
        let raw = self.load(a, bytes)?;
        let value = if signed {
            sign_extend(raw, bytes * 8)
        } else {
            raw
        };
        self.set(rt, value);
        self.load_dest = rt as u8;
        Ok(())
    }

    /// A single store of register `rt` with its cost.
    pub(crate) fn st(
        &mut self,
        rt: u32,
        a: u32,
        bytes: u32,
        base: u32,
        index: u32,
    ) -> Result<(), Stop> {
        self.single_cost(base, index);
        let value = self.reg(rt);
        self.store(a, bytes, value)
    }

    /// Stores the registers of `list` (bits 0..=14) at consecutive words from `start`, lowest
    /// register at the lowest address.
    pub(crate) fn store_regs(&mut self, start: u32, list: u32) -> Result<(), Stop> {
        Self::require_aligned(start, 4)?;
        let mut a = start;
        for r in 0..15 {
            if list >> r & 1 != 0 {
                let value = self.reg(r);
                self.store(a, 4, value)?;
                a = a.wrapping_add(4);
            }
        }
        Ok(())
    }

    /// Loads the registers of `list` (bits 0..=15) from consecutive words from `start` into a
    /// temporary array. Nothing is committed here, so a stop part-way leaves the registers alone.
    pub(crate) fn load_regs(&mut self, start: u32, list: u32) -> Result<[u32; 16], Stop> {
        Self::require_aligned(start, 4)?;
        let mut values = [0; 16];
        let mut a = start;
        for r in 0..16 {
            if list >> r & 1 != 0 {
                values[r as usize] = self.load(a, 4)?;
                a = a.wrapping_add(4);
            }
        }
        Ok(values)
    }

    /// Commits loaded values into R0..R14 and branches when the list holds PC.
    pub(crate) fn commit_regs(&mut self, list: u32, values: &[u32; 16]) -> Result<(), Stop> {
        for r in 0..15 {
            if list >> r & 1 != 0 {
                self.set(r, values[r as usize]);
            }
        }
        if list >> 15 & 1 != 0 {
            self.check_branch_in_it()?;
            self.bx(values[15])?;
        }
        Ok(())
    }
}

/// Executes one 16-bit instruction whose condition passed.
pub(crate) fn exec16<B: Bus>(c: &mut Ctx<'_, B>, op: u32) -> Result<(), Stop> {
    let s = !c.in_it;
    match op >> 11 {
        0b00000..=0b00010 => {
            let rd = op & 7;
            let rm = op >> 3 & 7;
            let (kind, amount) = decode_imm_shift(op >> 11, op >> 6 & 0x1F);
            let (value, carry) = shift_c(c.reg(rm), kind, amount, c.flag_c());
            c.set(rd, value);
            if s {
                c.set_nz(value);
                c.set_c(carry);
            }
        }
        0b00011 => {
            let rd = op & 7;
            let rn = c.reg(op >> 3 & 7);
            let operand = if op & 0x0400 != 0 {
                op >> 6 & 7
            } else {
                c.reg(op >> 6 & 7)
            };
            let (value, carry, overflow) = if op & 0x0200 != 0 {
                add_with_carry(rn, !operand, true)
            } else {
                add_with_carry(rn, operand, false)
            };
            c.set(rd, value);
            if s {
                c.set_nzcv(value, carry, overflow);
            }
        }
        0b00100 => {
            let value = op & 0xFF;
            c.set(op >> 8 & 7, value);
            if s {
                c.set_nz(value);
            }
        }
        0b00101 => {
            let (value, carry, overflow) = add_with_carry(c.reg(op >> 8 & 7), !(op & 0xFF), true);
            c.set_nzcv(value, carry, overflow);
        }
        0b00110 | 0b00111 => {
            let rdn = op >> 8 & 7;
            let imm = op & 0xFF;
            let (value, carry, overflow) = if op >> 11 == 0b00110 {
                add_with_carry(c.reg(rdn), imm, false)
            } else {
                add_with_carry(c.reg(rdn), !imm, true)
            };
            c.set(rdn, value);
            if s {
                c.set_nzcv(value, carry, overflow);
            }
        }
        0b01000 => {
            if op & 0x0400 == 0 {
                data_processing(c, op);
            } else {
                special_data(c, op)?;
            }
        }
        0b01001 => {
            let a = c.pc_aligned().wrapping_add((op & 0xFF) << 2);
            c.ld(op >> 8 & 7, a, 4, false, 15, NO_REG)?;
        }
        0b01010 | 0b01011 => {
            let rt = op & 7;
            let rn = op >> 3 & 7;
            let rm = op >> 6 & 7;
            let a = c.reg(rn).wrapping_add(c.reg(rm));
            match op >> 9 & 7 {
                0 => c.st(rt, a, 4, rn, rm)?,
                1 => c.st(rt, a, 2, rn, rm)?,
                2 => c.st(rt, a, 1, rn, rm)?,
                3 => c.ld(rt, a, 1, true, rn, rm)?,
                4 => c.ld(rt, a, 4, false, rn, rm)?,
                5 => c.ld(rt, a, 2, false, rn, rm)?,
                6 => c.ld(rt, a, 1, false, rn, rm)?,
                _ => c.ld(rt, a, 2, true, rn, rm)?,
            }
        }
        0b01100..=0b10001 => {
            let rt = op & 7;
            let rn = op >> 3 & 7;
            let imm = op >> 6 & 0x1F;
            let base = c.reg(rn);
            match op >> 11 {
                0b01100 => c.st(rt, base.wrapping_add(imm << 2), 4, rn, NO_REG)?,
                0b01101 => c.ld(rt, base.wrapping_add(imm << 2), 4, false, rn, NO_REG)?,
                0b01110 => c.st(rt, base.wrapping_add(imm), 1, rn, NO_REG)?,
                0b01111 => c.ld(rt, base.wrapping_add(imm), 1, false, rn, NO_REG)?,
                0b10000 => c.st(rt, base.wrapping_add(imm << 1), 2, rn, NO_REG)?,
                _ => c.ld(rt, base.wrapping_add(imm << 1), 2, false, rn, NO_REG)?,
            }
        }
        0b10010 | 0b10011 => {
            let rt = op >> 8 & 7;
            let a = c.reg(13).wrapping_add((op & 0xFF) << 2);
            if op >> 11 == 0b10010 {
                c.st(rt, a, 4, 13, NO_REG)?;
            } else {
                c.ld(rt, a, 4, false, 13, NO_REG)?;
            }
        }
        0b10100 => {
            let value = c.pc_aligned().wrapping_add((op & 0xFF) << 2);
            c.set(op >> 8 & 7, value);
        }
        0b10101 => {
            let value = c.reg(13).wrapping_add((op & 0xFF) << 2);
            c.set(op >> 8 & 7, value);
        }
        0b10110 | 0b10111 => misc(c, op)?,
        0b11000 | 0b11001 => multiple(c, op)?,
        0b11010 | 0b11011 => {
            let cond = op >> 8 & 0xF;
            match cond {
                0xE => return Err(c.undef()),
                0xF => return Err(Stop::Svc(op as u8)),
                _ => {
                    if c.in_it {
                        return Err(c.undef());
                    }
                    if cond_passed(cond, c.st.apsr) {
                        let offset = sign_extend(op & 0xFF, 8) << 1;
                        c.branch(c.addr.wrapping_add(4).wrapping_add(offset));
                    }
                }
            }
        }
        0b11100 => {
            c.check_branch_in_it()?;
            let offset = sign_extend(op & 0x7FF, 11) << 1;
            c.branch(c.addr.wrapping_add(4).wrapping_add(offset));
        }
        _ => return Err(c.undef()),
    }
    Ok(())
}

/// `010000`: the register-register data-processing group.
fn data_processing<B: Bus>(c: &mut Ctx<'_, B>, op: u32) {
    let s = !c.in_it;
    let rd = op & 7;
    let a = c.reg(rd);
    let b = c.reg(op >> 3 & 7);
    let carry = c.flag_c();
    // Logical result, written and flagged with N and Z only.
    let logic = |c: &mut Ctx<'_, B>, value: u32| {
        c.set(rd, value);
        if s {
            c.set_nz(value);
        }
    };
    match op >> 6 & 0xF {
        0 => logic(c, a & b),
        1 => logic(c, a ^ b),
        2 | 3 | 4 | 7 => {
            let kind = match op >> 6 & 0xF {
                2 => Shift::Lsl,
                3 => Shift::Lsr,
                4 => Shift::Asr,
                _ => Shift::Ror,
            };
            let (value, out) = shift_c(a, kind, b & 0xFF, carry);
            c.set(rd, value);
            if s {
                c.set_nz(value);
                c.set_c(out);
            }
        }
        5 | 6 | 9 => {
            let (value, out, overflow) = match op >> 6 & 0xF {
                5 => add_with_carry(a, b, carry),
                6 => add_with_carry(a, !b, carry),
                _ => add_with_carry(!b, 0, true),
            };
            c.set(rd, value);
            if s {
                c.set_nzcv(value, out, overflow);
            }
        }
        8 => c.set_nz(a & b),
        10 => {
            let (value, out, overflow) = add_with_carry(a, !b, true);
            c.set_nzcv(value, out, overflow);
        }
        11 => {
            let (value, out, overflow) = add_with_carry(a, b, false);
            c.set_nzcv(value, out, overflow);
        }
        12 => logic(c, a | b),
        13 => logic(c, a.wrapping_mul(b)),
        14 => logic(c, a & !b),
        _ => logic(c, !b),
    }
}

/// `010001`: the high-register `ADD`, `CMP`, `MOV` and `BX`/`BLX`.
fn special_data<B: Bus>(c: &mut Ctx<'_, B>, op: u32) -> Result<(), Stop> {
    let rm = op >> 3 & 0xF;
    let rdn = op & 7 | op >> 4 & 8;
    match op >> 8 & 3 {
        0 => {
            let value = c.reg(rdn).wrapping_add(c.reg(rm));
            if rdn == 15 {
                c.check_branch_in_it()?;
                c.branch(value);
            } else {
                c.set(rdn, value);
            }
        }
        1 => {
            let (value, carry, overflow) = add_with_carry(c.reg(rdn), !c.reg(rm), true);
            c.set_nzcv(value, carry, overflow);
        }
        2 => {
            let value = c.reg(rm);
            if rdn == 15 {
                c.check_branch_in_it()?;
                c.branch(value);
            } else {
                c.set(rdn, value);
            }
        }
        _ => {
            c.check_branch_in_it()?;
            let target = c.reg(rm);
            if op & 0x80 != 0 {
                if rm == 15 {
                    return Err(c.undef());
                }
                c.set(14, c.addr.wrapping_add(2) | 1);
            }
            c.bx(target)?;
        }
    }
    Ok(())
}

/// `1011xxxx`: the miscellaneous 16-bit instructions.
fn misc<B: Bus>(c: &mut Ctx<'_, B>, op: u32) -> Result<(), Stop> {
    match op >> 8 & 0xF {
        0x0 => {
            let imm = (op & 0x7F) << 2;
            let sp = c.reg(13);
            let value = if op & 0x80 != 0 {
                sp.wrapping_sub(imm)
            } else {
                sp.wrapping_add(imm)
            };
            c.set(13, value);
        }
        0x1 | 0x3 | 0x9 | 0xB => {
            if c.in_it {
                return Err(c.undef());
            }
            let offset = (op >> 9 & 1) << 6 | (op >> 3 & 0x1F) << 1;
            let zero = c.reg(op & 7) == 0;
            let branch_if_nonzero = op & 0x0800 != 0;
            if zero != branch_if_nonzero {
                c.branch(c.addr.wrapping_add(4).wrapping_add(offset));
            }
        }
        0x2 => {
            let value = c.reg(op >> 3 & 7);
            let extended = match op >> 6 & 3 {
                0 => sign_extend(value, 16),
                1 => sign_extend(value, 8),
                2 => value & 0xFFFF,
                _ => value & 0xFF,
            };
            c.set(op & 7, extended);
        }
        0x4 | 0x5 => {
            let list = op & 0xFF | (op >> 8 & 1) << 14;
            if list == 0 {
                return Err(c.undef());
            }
            let count = list.count_ones();
            let start = c.reg(13).wrapping_sub(4 * count);
            c.cy = 1 + count;
            c.store_regs(start, list)?;
            c.set(13, start);
        }
        0xC | 0xD => {
            let list = op & 0xFF | (op >> 8 & 1) << 15;
            if list == 0 {
                return Err(c.undef());
            }
            let count = list.count_ones();
            let sp = c.reg(13);
            c.cy = 1 + count;
            let values = c.load_regs(sp, list)?;
            c.set(13, sp.wrapping_add(4 * count));
            c.commit_regs(list, &values)?;
        }
        0x6 => {
            if op & 0xFFE8 != 0xB660 || op & 7 == 0 || op & 4 != 0 {
                return Err(c.undef());
            }
            let disable = u32::from(op & 0x10 != 0);
            if op & 2 != 0 {
                c.st.primask = disable;
            }
            if op & 1 != 0 {
                c.st.faultmask = disable;
            }
        }
        0xA => {
            let value = c.reg(op >> 3 & 7);
            let swapped = match op >> 6 & 3 {
                0 => value.swap_bytes(),
                1 => (value & 0x00FF_00FF) << 8 | (value >> 8 & 0x00FF_00FF),
                3 => sign_extend((value & 0xFF) << 8 | (value >> 8 & 0xFF), 16),
                _ => return Err(c.undef()),
            };
            c.set(op & 7, swapped);
        }
        0xE => return Err(Stop::Bkpt(op as u8)),
        0xF => {
            let mask = op & 0xF;
            let first = op >> 4 & 0xF;
            if mask != 0 {
                if c.in_it || first == 0xF || (first == 0xE && mask.count_ones() != 1) {
                    return Err(c.undef());
                }
                c.st.itstate = (first << 4 | mask) as u8;
            }
        }
        _ => return Err(c.undef()),
    }
    Ok(())
}

/// `STMIA` and `LDMIA` with a low base register and write-back rule of the manual.
fn multiple<B: Bus>(c: &mut Ctx<'_, B>, op: u32) -> Result<(), Stop> {
    let rn = op >> 8 & 7;
    let list = op & 0xFF;
    if list == 0 {
        return Err(c.undef());
    }
    let count = list.count_ones();
    let base = c.reg(rn);
    c.cy = 1 + count;
    if op >> 11 == 0b11000 {
        let base_in_list = list >> rn & 1 != 0;
        if base_in_list && list & ((1 << rn) - 1) != 0 {
            return Err(c.undef());
        }
        c.store_regs(base, list)?;
        c.set(rn, base.wrapping_add(4 * count));
    } else {
        let values = c.load_regs(base, list)?;
        if list >> rn & 1 == 0 {
            c.set(rn, base.wrapping_add(4 * count));
        }
        c.commit_regs(list, &values)?;
    }
    Ok(())
}
