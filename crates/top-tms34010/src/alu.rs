// SPDX-License-Identifier: MPL-2.0
//! Pure TMS34010 ALU, shift/rotate, multiply/divide, XY coordinate, and
//! condition-code operations.

use crate::regs::{ST_C, ST_N, ST_V, ST_Z};

/// Mask clearing `N`, `C`, `Z`, `V` in `ST`.
const NZCV_MASK: u32 = ST_N | ST_C | ST_Z | ST_V;

/// Evaluate a 4-bit TMS34010 jump condition code (`0x0..=0xF`) against `st`.
#[must_use]
pub const fn eval_cond(cc: u8, st: u32) -> bool {
    let n = (st & ST_N) != 0;
    let c = (st & ST_C) != 0;
    let z = (st & ST_Z) != 0;
    let v = (st & ST_V) != 0;
    match cc & 0x0F {
        0x0 => true,           // UC (unconditional)
        0x1 => !n && !z,       // P  (positive)
        0x2 => c || z,         // LS (lower or same, unsigned <=)
        0x3 => !c && !z,       // HI (higher, unsigned >)
        0x4 => n != v,         // LT (less than, signed <)
        0x5 => n == v,         // GE (greater or equal, signed >=)
        0x6 => z || (n != v),  // LE (less or equal, signed <=)
        0x7 => !z && (n == v), // GT (greater than, signed >)
        0x8 => c,              // C / LO (carry / lower, unsigned <)
        0x9 => !c,             // NC / HS (no carry / higher or same, unsigned >=)
        0xA => z,              // EQ / Z
        0xB => !z,             // NE / NZ
        0xC => v,              // V (overflow)
        0xD => !v,             // NV (no overflow)
        0xE => n,              // N (negative)
        _ => !n,               // NN (non-negative)
    }
}

/// Update `N`, `Z`, and clear `V`, preserving `C` (used by `MOVE`/`MOVI`/`MOVB` loads).
#[must_use]
pub const fn flags_nz_clear_v(st: u32, result: u32) -> u32 {
    let mut s = st & !(ST_N | ST_Z | ST_V);
    if (result & 0x8000_0000) != 0 {
        s |= ST_N;
    }
    if result == 0 {
        s |= ST_Z;
    }
    s
}

/// Update only `Z`, preserving `N`, `C`, `V` (used by `AND`/`OR`/`XOR`/`NOT`/`BTST`/`ZEXT`).
#[must_use]
pub const fn flags_z(st: u32, zero: bool) -> u32 {
    if zero { st | ST_Z } else { st & !ST_Z }
}

/// Update `N` and `Z`, preserving `C` and `V` (used by `SEXT`, `MPYS`).
#[must_use]
pub const fn flags_nz(st: u32, negative: bool, zero: bool) -> u32 {
    let mut s = st & !(ST_N | ST_Z);
    if negative {
        s |= ST_N;
    }
    if zero {
        s |= ST_Z;
    }
    s
}

/// 32-bit addition with optional carry-in (`ADD`, `ADDC`, `ADDI`, `ADDK`).
#[must_use]
pub const fn add_with_carry(dst: u32, src: u32, carry_in: bool, st: u32) -> (u32, u32) {
    let cin = carry_in as u64;
    let wide = (dst as u64) + (src as u64) + cin;
    let result = wide as u32;
    let carry = wide > 0xFFFF_FFFF;
    let signed_sum = (dst as i32 as i64) + (src as i32 as i64) + (carry_in as i64);
    let overflow = signed_sum < (i32::MIN as i64) || signed_sum > (i32::MAX as i64);

    let mut s = st & !NZCV_MASK;
    if (result & 0x8000_0000) != 0 {
        s |= ST_N;
    }
    if carry {
        s |= ST_C;
    }
    if result == 0 {
        s |= ST_Z;
    }
    if overflow {
        s |= ST_V;
    }
    (result, s)
}

/// 32-bit subtraction with optional borrow-in (`SUB`, `SUBB`, `SUBI`, `SUBK`, `CMP`, `CMPI`).
///
/// On TMS34010, `ST.C = 1` indicates a **borrow** (`dst < src + borrow_in` unsigned).
#[must_use]
pub const fn sub_with_borrow(dst: u32, src: u32, borrow_in: bool, st: u32) -> (u32, u32) {
    let bin = borrow_in as u64;
    let subtrahend = (src as u64) + bin;
    let borrow = (dst as u64) < subtrahend;
    let result = dst.wrapping_sub(src).wrapping_sub(borrow_in as u32);
    let signed_diff = (dst as i32 as i64) - (src as i32 as i64) - (borrow_in as i64);
    let overflow = signed_diff < (i32::MIN as i64) || signed_diff > (i32::MAX as i64);

    let mut s = st & !NZCV_MASK;
    if (result & 0x8000_0000) != 0 {
        s |= ST_N;
    }
    if borrow {
        s |= ST_C;
    }
    if result == 0 {
        s |= ST_Z;
    }
    if overflow {
        s |= ST_V;
    }
    (result, s)
}

/// `ABS Rd`: absolute value; `N` = bit 31 of result, `Z` = (result == 0),
/// `V` = (`input == 0x8000_0000`), `C` unchanged.
#[must_use]
pub const fn op_abs(val: u32, st: u32) -> (u32, u32) {
    let result = if (val & 0x8000_0000) != 0 {
        val.wrapping_neg()
    } else {
        val
    };
    let overflow = val == 0x8000_0000;
    let mut s = st & !(ST_N | ST_Z | ST_V);
    if (result & 0x8000_0000) != 0 {
        s |= ST_N;
    }
    if result == 0 {
        s |= ST_Z;
    }
    if overflow {
        s |= ST_V;
    }
    (result, s)
}

/// `SLA`: shift left arithmetic by `count` (`0..=31`).
///
/// Updates `N`, `C` (last bit shifted out, 0 if `count == 0`), `Z`, and `V`
/// (1 if sign bit changed during any step of the shift).
#[must_use]
pub const fn op_sla(val: u32, count: u32, st: u32) -> (u32, u32) {
    let cnt = count & 31;
    let result = val.wrapping_shl(cnt);
    let carry = if cnt == 0 {
        false
    } else {
        ((val >> (32 - cnt)) & 1) != 0
    };
    // Sign changed during shift iff the top `cnt + 1` bits of `val` are not all identical.
    let overflow = if cnt == 0 {
        false
    } else {
        let sign = (val as i32) >> 31;
        let top_mask = !((1u32 << (31 - cnt)) - 1);
        let masked = val & top_mask;
        let expected = (sign as u32) & top_mask;
        masked != expected
    };
    let mut s = st & !NZCV_MASK;
    if (result & 0x8000_0000) != 0 {
        s |= ST_N;
    }
    if carry {
        s |= ST_C;
    }
    if result == 0 {
        s |= ST_Z;
    }
    if overflow {
        s |= ST_V;
    }
    (result, s)
}

/// `SLL`: shift left logical by `count` (`0..=31`). Updates `C` and `Z`.
#[must_use]
pub const fn op_sll(val: u32, count: u32, st: u32) -> (u32, u32) {
    let cnt = count & 31;
    let result = val.wrapping_shl(cnt);
    let carry = if cnt == 0 {
        false
    } else {
        ((val >> (32 - cnt)) & 1) != 0
    };
    let mut s = st & !(ST_C | ST_Z);
    if carry {
        s |= ST_C;
    }
    if result == 0 {
        s |= ST_Z;
    }
    (result, s)
}

/// `SRA`: shift right arithmetic by `count` (`0..=31`). Updates `N`, `C`, `Z`.
#[must_use]
pub const fn op_sra(val: u32, count: u32, st: u32) -> (u32, u32) {
    let cnt = count & 31;
    let result = ((val as i32) >> cnt) as u32;
    let carry = if cnt == 0 {
        false
    } else {
        ((val >> (cnt - 1)) & 1) != 0
    };
    let mut s = st & !(ST_N | ST_C | ST_Z);
    if (result & 0x8000_0000) != 0 {
        s |= ST_N;
    }
    if carry {
        s |= ST_C;
    }
    if result == 0 {
        s |= ST_Z;
    }
    (result, s)
}

/// `SRL`: shift right logical by `count` (`0..=31`). Updates `C` and `Z`.
#[must_use]
pub const fn op_srl(val: u32, count: u32, st: u32) -> (u32, u32) {
    let cnt = count & 31;
    let result = val.wrapping_shr(cnt);
    let carry = if cnt == 0 {
        false
    } else {
        ((val >> (cnt - 1)) & 1) != 0
    };
    let mut s = st & !(ST_C | ST_Z);
    if carry {
        s |= ST_C;
    }
    if result == 0 {
        s |= ST_Z;
    }
    (result, s)
}

/// `RL`: rotate left by `count` (`0..=31`). Updates `C` and `Z`.
#[must_use]
pub const fn op_rl(val: u32, count: u32, st: u32) -> (u32, u32) {
    let cnt = count & 31;
    let result = val.rotate_left(cnt);
    let carry = if cnt == 0 { false } else { (result & 1) != 0 };
    let mut s = st & !(ST_C | ST_Z);
    if carry {
        s |= ST_C;
    }
    if result == 0 {
        s |= ST_Z;
    }
    (result, s)
}

/// `SEXT Rd, F`: sign-extend low `width` (`1..=32`) bits of `val`. Updates `N`, `Z`.
#[must_use]
pub const fn op_sext(val: u32, width: u32, st: u32) -> (u32, u32) {
    let result = if width >= 32 {
        val
    } else {
        let shift = 32 - width;
        (((val << shift) as i32) >> shift) as u32
    };
    (
        result,
        flags_nz(st, (result & 0x8000_0000) != 0, result == 0),
    )
}

/// `ZEXT Rd, F`: zero-extend low `width` (`1..=32`) bits of `val`. Updates `Z`.
#[must_use]
pub const fn op_zext(val: u32, width: u32, st: u32) -> (u32, u32) {
    let result = if width >= 32 {
        val
    } else {
        val & ((1u32 << width) - 1)
    };
    (result, flags_z(st, result == 0))
}

/// `LMO Rs, Rd`: leftmost one (`leading_zeros()`, or `0` with `Z = 1` when `rs == 0`).
#[must_use]
pub const fn op_lmo(rs: u32, st: u32) -> (u32, u32) {
    if rs == 0 {
        (0, flags_z(st, true))
    } else {
        (rs.leading_zeros(), flags_z(st, false))
    }
}

/// Independent 16-bit X and Y addition without carry from X into Y.
#[must_use]
pub const fn add_xy_raw(a: u32, b: u32) -> u32 {
    let x = (a as u16).wrapping_add(b as u16);
    let y = ((a >> 16) as u16).wrapping_add((b >> 16) as u16);
    ((y as u32) << 16) | (x as u32)
}

/// Independent 16-bit X and Y subtraction (`dst - src`).
#[must_use]
pub const fn sub_xy_raw(dst: u32, src: u32) -> u32 {
    let x = (dst as u16).wrapping_sub(src as u16);
    let y = ((dst >> 16) as u16).wrapping_sub((src >> 16) as u16);
    ((y as u32) << 16) | (x as u32)
}

/// Status flags for `ADDXY`, `SUBXY`, and `CMPXY`:
/// `N = (res_x == 0)`, `C = sign(res_y)`, `Z = (res_y == 0)`, `V = sign(res_x)`.
#[must_use]
pub const fn flags_xy(st: u32, res: u32) -> u32 {
    let x = res as u16;
    let y = (res >> 16) as u16;
    let mut s = st & !NZCV_MASK;
    if x == 0 {
        s |= ST_N;
    }
    if (y & 0x8000) != 0 {
        s |= ST_C;
    }
    if y == 0 {
        s |= ST_Z;
    }
    if (x & 0x8000) != 0 {
        s |= ST_V;
    }
    s
}

/// `CPW Rs, Rd`: compute 4-bit Cohen-Sutherland window outcode in bits `8:5`.
///
/// - Bit 5 (`0x0020`): `x < wstart.x` (left)
/// - Bit 6 (`0x0040`): `x > wend.x` (right)
/// - Bit 7 (`0x0080`): `y < wstart.y` (above)
/// - Bit 8 (`0x0100`): `y > wend.y` (below)
///
/// Also sets `ST.V = 1` if any outcode bit is set, else `0`.
#[must_use]
pub const fn op_cpw(point: u32, wstart: u32, wend: u32, st: u32) -> (u32, u32) {
    let px = point as i16;
    let py = (point >> 16) as i16;
    let x0 = wstart as i16;
    let y0 = (wstart >> 16) as i16;
    let x1 = wend as i16;
    let y1 = (wend >> 16) as i16;

    let mut code = 0u32;
    if px < x0 {
        code |= 1 << 5;
    }
    if px > x1 {
        code |= 1 << 6;
    }
    if py < y0 {
        code |= 1 << 7;
    }
    if py > y1 {
        code |= 1 << 8;
    }
    let next_st = if code != 0 { st | ST_V } else { st & !ST_V };
    (code, next_st)
}

/// Decode `FS0` or `FS1` (`0` encodes 32 bits, `1..=31` encodes `1..=31` bits).
#[must_use]
pub const fn field_width(st: u32, field: u8) -> u32 {
    let raw = if field == 0 {
        st & 0x1F
    } else {
        (st >> 6) & 0x1F
    };
    if raw == 0 { 32 } else { raw }
}

/// Decode `FE0` or `FE1` (`true` = sign-extend on read).
#[must_use]
pub const fn field_signed(st: u32, field: u8) -> bool {
    if field == 0 {
        (st & (1 << 5)) != 0
    } else {
        (st & (1 << 11)) != 0
    }
}
