// SPDX-License-Identifier: MPL-2.0
//! The 32-bit Thumb-2 integer instructions (tier T1). Encodings follow the "32-bit Thumb
//! instruction encoding" tables of the Armv7-M manual. The DSP extension (T2) and the FPU (T3)
//! are not implemented and stop the core with `Undefined`.

use crate::alu::{
    Shift, add_with_carry, cond_passed, decode_imm_shift, low_mask, sat_signed, sat_unsigned,
    shift_c, thumb_expand_imm_c,
};
use crate::bus::{Bus, Stop};
use crate::ctx::{Ctx, NO_REG, PIPE, sign_extend};
use crate::state::APSR_MASK;

fn bad(r: u32) -> bool {
    r == 13 || r == 15
}

/// Executes one 32-bit instruction whose condition passed.
pub(crate) fn exec32<B: Bus>(c: &mut Ctx<'_, B>, h1: u32, h2: u32) -> Result<(), Stop> {
    match (h1 >> 11) & 3 {
        // 0xE8xx..0xEFxx
        0b01 => match h1 >> 8 & 7 {
            0 | 1 => {
                if h1 & 0x40 == 0 {
                    load_store_multiple(c, h1, h2)
                } else {
                    dual_exclusive_table(c, h1, h2)
                }
            }
            2 | 3 => shifted_register(c, h1, h2),
            _ => Err(c.undef()),
        },
        // 0xF0xx..0xF7xx
        0b10 => {
            if h2 & 0x8000 != 0 {
                branch_misc(c, h1, h2)
            } else if h1 & 0x0200 == 0 {
                modified_immediate(c, h1, h2)
            } else {
                plain_immediate(c, h1, h2)
            }
        }
        // 0xF8xx..0xFFxx
        _ => match h1 >> 8 & 7 {
            0 | 1 => load_store_single(c, h1, h2),
            2 => register_group(c, h1, h2),
            3 => {
                if h1 & 0x80 == 0 {
                    multiply(c, h1, h2)
                } else {
                    long_multiply_divide(c, h1, h2)
                }
            }
            _ => Err(c.undef()),
        },
    }
}

/// The data-processing operation shared by the modified-immediate and shifted-register forms.
/// `shifter_carry` is the carry out of the second operand for the logical operations.
#[allow(
    clippy::too_many_arguments,
    reason = "the operand fields of one encoding"
)]
fn dp_op<B: Bus>(
    c: &mut Ctx<'_, B>,
    op: u32,
    s: bool,
    rn: u32,
    rd: u32,
    b: u32,
    shifter_carry: bool,
) -> Result<(), Stop> {
    let a = if rn == 15 {
        // ORR and ORN with PC as the first operand are MOV and MVN.
        if op == 2 || op == 3 {
            0
        } else {
            return Err(c.undef());
        }
    } else {
        c.reg(rn)
    };
    let carry = c.flag_c();
    let logical = |value: u32| (value, shifter_carry, false, true);
    let arith = |(value, out, overflow): (u32, bool, bool)| (value, out, overflow, false);
    let (value, out, overflow, is_logical) = match op {
        0 => logical(a & b),
        1 => logical(a & !b),
        2 => logical(a | b),
        3 => logical(a | !b),
        4 => logical(a ^ b),
        8 => arith(add_with_carry(a, b, false)),
        10 => arith(add_with_carry(a, b, carry)),
        11 => arith(add_with_carry(a, !b, carry)),
        13 => arith(add_with_carry(a, !b, true)),
        14 => arith(add_with_carry(b, !a, true)),
        _ => return Err(c.undef()),
    };
    // Rd = PC with S is the TST, TEQ, CMN and CMP form of AND, EOR, ADD and SUB.
    let compare = rd == 15 && s && matches!(op, 0 | 4 | 8 | 13);
    if rd == 15 && !compare {
        return Err(c.undef());
    }
    if s {
        c.set_nz(value);
        if is_logical {
            c.set_c(out);
        } else {
            c.set_nzcv(value, out, overflow);
        }
    }
    if !compare {
        c.set(rd, value);
    }
    Ok(())
}

/// Data processing (modified immediate).
fn modified_immediate<B: Bus>(c: &mut Ctx<'_, B>, h1: u32, h2: u32) -> Result<(), Stop> {
    let imm12 = (h1 >> 10 & 1) << 11 | (h2 >> 12 & 7) << 8 | (h2 & 0xFF);
    let Some((imm, carry)) = thumb_expand_imm_c(imm12, c.flag_c()) else {
        return Err(c.undef());
    };
    dp_op(
        c,
        h1 >> 5 & 0xF,
        h1 & 0x10 != 0,
        h1 & 0xF,
        h2 >> 8 & 0xF,
        imm,
        carry,
    )
}

/// Data processing (shifted register).
fn shifted_register<B: Bus>(c: &mut Ctx<'_, B>, h1: u32, h2: u32) -> Result<(), Stop> {
    let rm = h2 & 0xF;
    if bad(rm) {
        return Err(c.undef());
    }
    let (kind, amount) = decode_imm_shift(h2 >> 4 & 3, (h2 >> 12 & 7) << 2 | (h2 >> 6 & 3));
    let (b, carry) = shift_c(c.reg(rm), kind, amount, c.flag_c());
    dp_op(
        c,
        h1 >> 5 & 0xF,
        h1 & 0x10 != 0,
        h1 & 0xF,
        h2 >> 8 & 0xF,
        b,
        carry,
    )
}

/// Data processing (plain binary immediate): `ADDW`, `SUBW`, `MOVW`, `MOVT`, saturation and
/// bit-field instructions.
fn plain_immediate<B: Bus>(c: &mut Ctx<'_, B>, h1: u32, h2: u32) -> Result<(), Stop> {
    let rn = h1 & 0xF;
    let rd = h2 >> 8 & 0xF;
    let imm12 = (h1 >> 10 & 1) << 11 | (h2 >> 12 & 7) << 8 | (h2 & 0xFF);
    let imm5 = (h2 >> 12 & 7) << 2 | (h2 >> 6 & 3);
    match h1 >> 4 & 0x1F {
        0x00 | 0x0A => {
            if rd == 15 {
                return Err(c.undef());
            }
            let base = if rn == 15 { c.pc_aligned() } else { c.reg(rn) };
            let value = if h1 >> 4 & 0x1F == 0 {
                base.wrapping_add(imm12)
            } else {
                base.wrapping_sub(imm12)
            };
            c.set(rd, value);
        }
        0x04 | 0x0C => {
            if bad(rd) {
                return Err(c.undef());
            }
            let imm16 = (h1 & 0xF) << 12 | imm12;
            if h1 >> 4 & 0x1F == 4 {
                c.set(rd, imm16);
            } else {
                let low = c.reg(rd) & 0xFFFF;
                c.set(rd, low | imm16 << 16);
            }
        }
        0x10 | 0x12 | 0x18 | 0x1A => {
            if bad(rd) || bad(rn) {
                return Err(c.undef());
            }
            let arithmetic = h1 & 0x20 != 0;
            if arithmetic && imm5 == 0 {
                // SSAT16 and USAT16 belong to the DSP extension.
                return Err(c.undef());
            }
            let kind = if arithmetic { Shift::Asr } else { Shift::Lsl };
            let (shifted, _) = shift_c(c.reg(rn), kind, imm5, c.flag_c());
            let (value, saturated) = if h1 & 0x80 == 0 {
                sat_signed(shifted as i32, (h2 & 0x1F) + 1)
            } else {
                sat_unsigned(shifted as i32, h2 & 0x1F)
            };
            c.set(rd, value);
            if saturated {
                c.set_q();
            }
        }
        0x14 | 0x1C => {
            if bad(rd) || bad(rn) || imm5 + (h2 & 0x1F) > 31 {
                return Err(c.undef());
            }
            let width = (h2 & 0x1F) + 1;
            let field = c.reg(rn) >> imm5 & low_mask(width);
            let value = if h1 >> 4 & 0x1F == 0x14 {
                sign_extend(field, width)
            } else {
                field
            };
            c.set(rd, value);
        }
        0x16 => {
            let msb = h2 & 0x1F;
            if bad(rd) || rn == 13 || msb < imm5 {
                return Err(c.undef());
            }
            let mask = low_mask(msb - imm5 + 1);
            let source = if rn == 15 { 0 } else { c.reg(rn) };
            let value = (c.reg(rd) & !(mask << imm5)) | ((source & mask) << imm5);
            c.set(rd, value);
        }
        _ => return Err(c.undef()),
    }
    Ok(())
}

/// Reads a special register for `MRS`.
fn read_special<B: Bus>(c: &Ctx<'_, B>, sysm: u32) -> Result<u32, Stop> {
    const T: u32 = 1 << 24;
    let apsr = c.st.apsr & APSR_MASK;
    Ok(match sysm {
        0 | 1 => apsr,
        2 | 3 => apsr | T,
        5 => 0,
        6 | 7 => T,
        8 => c.st.r[13],
        9 => c.st.psp,
        16 => c.st.primask,
        17 => c.st.basepri,
        19 => c.st.faultmask,
        20 => c.st.control,
        _ => return Err(c.undef()),
    })
}

/// Writes a special register for `MSR`. Only the flags have an effect.
fn write_special<B: Bus>(c: &mut Ctx<'_, B>, sysm: u32, mask: u32, value: u32) -> Result<(), Stop> {
    match sysm {
        0..=3 => {
            let mut keep = 0;
            if mask & 2 != 0 {
                keep |= 0xF800_0000;
            }
            if mask & 1 != 0 {
                keep |= 0x000F_0000;
            }
            c.st.apsr = (c.st.apsr & !keep) | (value & keep);
        }
        5..=7 => {}
        8 => c.st.r[13] = value,
        9 => c.st.psp = value,
        16 => c.st.primask = value & 1,
        17 => c.st.basepri = value & 0xFF,
        19 => c.st.faultmask = value & 1,
        20 => c.st.control = value & 3,
        _ => return Err(c.undef()),
    }
    Ok(())
}

/// Branches and miscellaneous control.
fn branch_misc<B: Bus>(c: &mut Ctx<'_, B>, h1: u32, h2: u32) -> Result<(), Stop> {
    let s = h1 >> 10 & 1;
    let j1 = h2 >> 13 & 1;
    let j2 = h2 >> 11 & 1;
    if h2 & 0x1000 != 0 {
        // B.W (T4) and BL.
        c.check_branch_in_it()?;
        let i1 = !(j1 ^ s) & 1;
        let i2 = !(j2 ^ s) & 1;
        let imm = s << 24 | i1 << 23 | i2 << 22 | (h1 & 0x3FF) << 12 | (h2 & 0x7FF) << 1;
        let target = c.addr.wrapping_add(4).wrapping_add(sign_extend(imm, 25));
        if h2 & 0x4000 != 0 {
            c.set(14, c.addr.wrapping_add(4) | 1);
        }
        c.branch(target);
        return Ok(());
    }
    if h2 & 0x4000 != 0 {
        // BLX (immediate) does not exist in Armv7-M.
        return Err(c.undef());
    }
    let cond = h1 >> 6 & 0xF;
    if cond < 0xE {
        if c.in_it {
            return Err(c.undef());
        }
        if cond_passed(cond, c.st.apsr) {
            let imm = s << 20 | j2 << 19 | j1 << 18 | (h1 & 0x3F) << 12 | (h2 & 0x7FF) << 1;
            c.branch(c.addr.wrapping_add(4).wrapping_add(sign_extend(imm, 21)));
        }
        return Ok(());
    }
    // cond field 111x: system instructions.
    if h1 & 0xFFF0 == 0xF7F0 && h2 & 0xF000 == 0xA000 {
        return Err(c.undef()); // UDF.W
    }
    if h1 & 0xFFF0 == 0xF380 && h2 & 0xF300 == 0x8000 {
        let rn = h1 & 0xF;
        if bad(rn) {
            return Err(c.undef());
        }
        let value = c.reg(rn);
        return write_special(c, h2 & 0xFF, h2 >> 10 & 3, value);
    }
    if h1 == 0xF3EF && h2 & 0xF000 == 0x8000 {
        let rd = h2 >> 8 & 0xF;
        if bad(rd) {
            return Err(c.undef());
        }
        let value = read_special(c, h2 & 0xFF)?;
        c.set(rd, value);
        return Ok(());
    }
    if h1 == 0xF3AF && h2 & 0xFF00 == 0x8000 {
        return Ok(()); // NOP, YIELD, WFE, WFI, SEV, DBG and the unallocated hints
    }
    if h1 == 0xF3BF && h2 & 0xFF00 == 0x8F00 {
        match h2 >> 4 & 0xF {
            2 => c.st.excl_valid = false, // CLREX
            4 | 5 => {}                   // DSB, DMB
            6 => c.cy += PIPE,            // ISB
            _ => return Err(c.undef()),
        }
        return Ok(());
    }
    Err(c.undef())
}

/// `LDM`, `STM`, `LDMDB`, `STMDB` (wide), including `PUSH` and `POP` of several registers.
fn load_store_multiple<B: Bus>(c: &mut Ctx<'_, B>, h1: u32, h2: u32) -> Result<(), Stop> {
    let rn = h1 & 0xF;
    let writeback = h1 & 0x20 != 0;
    let load = h1 & 0x10 != 0;
    let decrement = match h1 >> 7 & 3 {
        1 => false,
        2 => true,
        _ => return Err(c.undef()), // SRS and RFE do not exist in Armv7-M
    };
    let list = h2 & 0xFFFF;
    let count = list.count_ones();
    if rn == 15 || list & 0x2000 != 0 || count < 2 {
        return Err(c.undef());
    }
    let base = c.reg(rn);
    let span = 4 * count;
    let start = if decrement {
        base.wrapping_sub(span)
    } else {
        base
    };
    let updated = if decrement {
        start
    } else {
        base.wrapping_add(span)
    };
    c.cy = 1 + count;
    if load {
        if (list & 0xC000) == 0xC000 || (writeback && list >> rn & 1 != 0) {
            return Err(c.undef());
        }
        if list & 0x8000 != 0 {
            c.check_branch_in_it()?;
        }
        let values = c.load_regs(start, list)?;
        if writeback {
            c.set(rn, updated);
        }
        c.commit_regs(list, &values)?;
    } else {
        let base_not_lowest = list >> rn & 1 != 0 && list & ((1 << rn) - 1) != 0;
        if list & 0x8000 != 0 || (writeback && base_not_lowest) {
            return Err(c.undef());
        }
        c.store_regs(start, list)?;
        if writeback {
            c.set(rn, updated);
        }
    }
    Ok(())
}

/// Load/store dual, load/store exclusive and table branch.
fn dual_exclusive_table<B: Bus>(c: &mut Ctx<'_, B>, h1: u32, h2: u32) -> Result<(), Stop> {
    let rn = h1 & 0xF;
    let rt = h2 >> 12 & 0xF;
    let p_or_u = h1 >> 7 & 3;
    let w_l = h1 >> 4 & 3;
    let imm8 = h2 & 0xFF;
    if p_or_u < 2 && w_l < 2 {
        // P = 0 and W = 0: exclusives and table branches.
        let load = w_l == 1;
        let op3 = h2 >> 4 & 0xF;
        return match (p_or_u, load, op3) {
            (0, false, _) => strex(c, rn, rt, h2 >> 8 & 0xF, imm8 << 2, 4),
            (0, true, _) => ldrex(c, rn, rt, imm8 << 2, 4),
            (_, false, 4) => strex(c, rn, rt, h2 & 0xF, 0, 1),
            (_, false, 5) => strex(c, rn, rt, h2 & 0xF, 0, 2),
            (_, true, 0 | 1) => table_branch(c, rn, h2 & 0xF, op3 == 1),
            (_, true, 4) => ldrex(c, rn, rt, 0, 1),
            (_, true, 5) => ldrex(c, rn, rt, 0, 2),
            _ => Err(c.undef()),
        };
    }
    // LDRD and STRD (immediate).
    let pre = h1 & 0x100 != 0;
    let add = h1 & 0x80 != 0;
    let writeback = h1 & 0x20 != 0;
    let load = h1 & 0x10 != 0;
    let rt2 = h2 >> 8 & 0xF;
    if bad(rt) || bad(rt2) || (load && rt == rt2) || (writeback && (rn == rt || rn == rt2)) {
        return Err(c.undef());
    }
    let base = if rn == 15 {
        if !load || writeback {
            return Err(c.undef());
        }
        c.pc_aligned()
    } else {
        c.reg(rn)
    };
    let offset_addr = if add {
        base.wrapping_add(imm8 << 2)
    } else {
        base.wrapping_sub(imm8 << 2)
    };
    let a = if pre { offset_addr } else { base };
    Ctx::<B>::require_aligned(a, 4)?;
    c.cy = 3;
    if load {
        let lo = c.load(a, 4)?;
        let hi = c.load(a.wrapping_add(4), 4)?;
        if writeback {
            c.set(rn, offset_addr);
        }
        c.set(rt, lo);
        c.set(rt2, hi);
    } else {
        let (v1, v2) = (c.reg(rt), c.reg(rt2));
        c.store(a, 4, v1)?;
        c.store(a.wrapping_add(4), 4, v2)?;
        if writeback {
            c.set(rn, offset_addr);
        }
    }
    Ok(())
}

fn ldrex<B: Bus>(
    c: &mut Ctx<'_, B>,
    rn: u32,
    rt: u32,
    offset: u32,
    bytes: u32,
) -> Result<(), Stop> {
    if rn == 15 || bad(rt) {
        return Err(c.undef());
    }
    let a = c.reg(rn).wrapping_add(offset);
    c.cy = 2;
    let value = c.load_aligned(a, bytes)?;
    c.st.excl_valid = true;
    c.st.excl_addr = a;
    c.set(rt, value);
    Ok(())
}

fn strex<B: Bus>(
    c: &mut Ctx<'_, B>,
    rn: u32,
    rt: u32,
    rd: u32,
    offset: u32,
    bytes: u32,
) -> Result<(), Stop> {
    if rn == 15 || bad(rt) || bad(rd) || rd == rn || rd == rt {
        return Err(c.undef());
    }
    let a = c.reg(rn).wrapping_add(offset);
    Ctx::<B>::require_aligned(a, bytes)?;
    c.cy = 2;
    if c.st.excl_valid && c.st.excl_addr == a {
        let value = c.reg(rt);
        c.store(a, bytes, value)?;
        c.set(rd, 0);
    } else {
        c.st.excl_valid = false;
        c.set(rd, 1);
    }
    Ok(())
}

fn table_branch<B: Bus>(c: &mut Ctx<'_, B>, rn: u32, rm: u32, halfword: bool) -> Result<(), Stop> {
    if bad(rm) || rn == 13 {
        return Err(c.undef());
    }
    c.check_branch_in_it()?;
    let index = c.reg(rm);
    c.cy = 3;
    let (a, bytes) = if halfword {
        (c.reg(rn).wrapping_add(index << 1), 2)
    } else {
        (c.reg(rn).wrapping_add(index), 1)
    };
    let offset = c.load(a, bytes)?;
    c.branch(c.addr.wrapping_add(4).wrapping_add(offset << 1));
    Ok(())
}

/// Single loads and stores: byte, halfword and word, with immediate, register, pre- and
/// post-indexed, literal and unprivileged forms.
fn load_store_single<B: Bus>(c: &mut Ctx<'_, B>, h1: u32, h2: u32) -> Result<(), Stop> {
    let rn = h1 & 0xF;
    let rt = h2 >> 12 & 0xF;
    let load = h1 & 0x10 != 0;
    let size = h1 >> 5 & 3;
    let signed = h1 & 0x100 != 0;
    if size == 3 || (!load && signed) || (signed && size == 2) {
        return Err(c.undef());
    }
    let bytes = 1u32 << size;
    let mut index = NO_REG;
    let mut writeback = None;
    let a;
    if rn == 15 {
        if !load {
            return Err(c.undef());
        }
        let offset = h2 & 0xFFF;
        a = if h1 & 0x80 != 0 {
            c.pc_aligned().wrapping_add(offset)
        } else {
            c.pc_aligned().wrapping_sub(offset)
        };
    } else if h1 & 0x80 != 0 {
        a = c.reg(rn).wrapping_add(h2 & 0xFFF);
    } else if h2 & 0x800 != 0 {
        let p = h2 & 0x400 != 0;
        let u = h2 & 0x200 != 0;
        let w = h2 & 0x100 != 0;
        let imm = h2 & 0xFF;
        let base = c.reg(rn);
        if p && u && !w {
            a = base.wrapping_add(imm); // the unprivileged forms behave as the plain ones
        } else if !p && !w {
            return Err(c.undef());
        } else {
            let offset_addr = if u {
                base.wrapping_add(imm)
            } else {
                base.wrapping_sub(imm)
            };
            a = if p { offset_addr } else { base };
            if w {
                if rn == rt {
                    return Err(c.undef());
                }
                writeback = Some(offset_addr);
            }
        }
    } else {
        let rm = h2 & 0xF;
        if h2 & 0x0FC0 != 0 || bad(rm) {
            return Err(c.undef());
        }
        index = rm;
        a = c.reg(rn).wrapping_add(c.reg(rm) << (h2 >> 4 & 3));
    }
    if load {
        if rt == 15 {
            if size == 2 {
                c.cy = 2;
                let value = c.load(a, 4)?;
                c.check_branch_in_it()?;
                if let Some(v) = writeback {
                    c.set(rn, v);
                }
                return c.bx(value);
            }
            // PLD, PLI and the unallocated hints: no access.
            return Ok(());
        }
        if rt == 13 && size < 2 {
            return Err(c.undef());
        }
        c.ld(rt, a, bytes, signed, rn, index)?;
    } else {
        if rt == 15 || (rt == 13 && size < 2) {
            return Err(c.undef());
        }
        c.st(rt, a, bytes, rn, index)?;
    }
    if let Some(v) = writeback {
        c.set(rn, v);
    }
    Ok(())
}

/// Data processing (register): shifts by register, extends with rotate, `REV*`, `RBIT`, `CLZ`.
fn register_group<B: Bus>(c: &mut Ctx<'_, B>, h1: u32, h2: u32) -> Result<(), Stop> {
    let rn = h1 & 0xF;
    let rd = h2 >> 8 & 0xF;
    let rm = h2 & 0xF;
    let op1 = h1 >> 4 & 0xF;
    let op2 = h2 >> 4 & 0xF;
    if h2 & 0xF000 != 0xF000 {
        return Err(c.undef());
    }
    if op1 < 8 && op2 == 0 {
        // Register-controlled shifts.
        if bad(rd) || bad(rn) || bad(rm) {
            return Err(c.undef());
        }
        let kind = match op1 >> 1 {
            0 => Shift::Lsl,
            1 => Shift::Lsr,
            2 => Shift::Asr,
            _ => Shift::Ror,
        };
        let (value, carry) = shift_c(c.reg(rn), kind, c.reg(rm) & 0xFF, c.flag_c());
        c.set(rd, value);
        if op1 & 1 != 0 {
            c.set_nz(value);
            c.set_c(carry);
        }
        return Ok(());
    }
    if op1 < 6 && (op2 & 0xC) == 0x8 {
        // SXTH, UXTH, SXTB, UXTB with rotation, and the accumulating forms.
        if bad(rd) || bad(rm) || rn == 13 || !matches!(op1, 0 | 1 | 4 | 5) {
            return Err(c.undef());
        }
        let rotated = c.reg(rm).rotate_right((op2 & 3) * 8);
        let extended = match op1 {
            0 => sign_extend(rotated, 16),
            1 => rotated & 0xFFFF,
            4 => sign_extend(rotated, 8),
            _ => rotated & 0xFF,
        };
        let value = if rn == 15 {
            extended
        } else {
            c.reg(rn).wrapping_add(extended)
        };
        c.set(rd, value);
        return Ok(());
    }
    if (8..12).contains(&op1) && (op2 & 0xC) == 0x8 {
        if bad(rd) || bad(rm) || rn != rm {
            return Err(c.undef());
        }
        let value = c.reg(rm);
        let result = match (op1, op2) {
            (9, 8) => value.swap_bytes(),
            (9, 9) => (value & 0x00FF_00FF) << 8 | (value >> 8 & 0x00FF_00FF),
            (9, 10) => value.reverse_bits(),
            (9, 11) => sign_extend((value & 0xFF) << 8 | (value >> 8 & 0xFF), 16),
            (11, 8) => value.leading_zeros(),
            _ => return Err(c.undef()), // QADD family, SEL: DSP extension
        };
        c.set(rd, result);
        return Ok(());
    }
    Err(c.undef())
}

/// `MUL`, `MLA`, `MLS`.
fn multiply<B: Bus>(c: &mut Ctx<'_, B>, h1: u32, h2: u32) -> Result<(), Stop> {
    let rn = h1 & 0xF;
    let ra = h2 >> 12 & 0xF;
    let rd = h2 >> 8 & 0xF;
    let rm = h2 & 0xF;
    let op1 = h1 >> 4 & 7;
    let op2 = h2 >> 4 & 0xF;
    if op1 != 0 || op2 > 1 || bad(rd) || bad(rn) || bad(rm) {
        return Err(c.undef()); // the halfword and dual multiplies are the DSP extension
    }
    let product = c.reg(rn).wrapping_mul(c.reg(rm));
    let value = match (op2, ra) {
        (0, 15) => product,
        (0, _) if ra != 13 => c.reg(ra).wrapping_add(product),
        (1, _) if ra != 13 && ra != 15 => c.reg(ra).wrapping_sub(product),
        _ => return Err(c.undef()),
    };
    c.set(rd, value);
    Ok(())
}

/// `SMULL`, `UMULL`, `SMLAL`, `UMLAL`, `SDIV`, `UDIV`.
fn long_multiply_divide<B: Bus>(c: &mut Ctx<'_, B>, h1: u32, h2: u32) -> Result<(), Stop> {
    let rn = h1 & 0xF;
    let lo = h2 >> 12 & 0xF;
    let hi = h2 >> 8 & 0xF;
    let rm = h2 & 0xF;
    let op1 = h1 >> 4 & 7;
    let op2 = h2 >> 4 & 0xF;
    match (op1, op2) {
        (1 | 3, 0xF) => {
            // The destination of a divide is in bits 11..8; bits 15..12 are 1111.
            if lo != 15 || bad(hi) || bad(rn) || bad(rm) {
                return Err(c.undef());
            }
            let (n, m) = (c.reg(rn), c.reg(rm));
            c.cy = 6;
            let value = if m == 0 {
                0
            } else if op1 == 1 {
                (n as i32).wrapping_div(m as i32) as u32
            } else {
                n / m
            };
            c.set(hi, value);
        }
        (0 | 2 | 4 | 6, 0) => {
            if bad(lo) || bad(hi) || bad(rn) || bad(rm) || lo == hi {
                return Err(c.undef());
            }
            let (n, m) = (c.reg(rn), c.reg(rm));
            let product = if op1 & 2 == 0 {
                i64::from(n as i32).wrapping_mul(i64::from(m as i32)) as u64
            } else {
                u64::from(n) * u64::from(m)
            };
            let accumulated = if op1 >= 4 {
                product.wrapping_add(u64::from(c.reg(hi)) << 32 | u64::from(c.reg(lo)))
            } else {
                product
            };
            c.set(lo, accumulated as u32);
            c.set(hi, (accumulated >> 32) as u32);
        }
        _ => return Err(c.undef()),
    }
    Ok(())
}
