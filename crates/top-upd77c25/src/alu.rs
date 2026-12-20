// SPDX-License-Identifier: MPL-2.0
//! ALU operations, accumulator flag transitions, and 16x16 multiply pipeline
//! for the NEC uPD7725 and uPD96050 fixed-point DSP cores.

use crate::Flags;

/// Low 16 bits of a 32-bit unsigned word without narrowing `as` casts.
#[must_use]
pub(crate) const fn low16(value: u32) -> u16 {
    let [b0, b1, ..] = value.to_le_bytes();
    u16::from_le_bytes([b0, b1])
}

/// Compute the 31-bit shifted fixed-point product `(M, N)` from signed 16-bit
/// factors `K` and `L`.
///
/// For unscaled signed product `P = i32(K) * i32(L)`, the low 32 bits of
/// `2 * P` split into `M` (bits `31:16`) and `N` (bits `15:0`), wrapping
/// `-32768 * -32768` to `M = $8000, N = $0000` (spec note 5).
#[must_use]
pub const fn multiply_product(k: u16, l: u16) -> (u16, u16) {
    let sk = i16::from_le_bytes(k.to_le_bytes());
    let sl = i16::from_le_bytes(l.to_le_bytes());
    let sk_wide = widen_i16_to_i32(sk);
    let sl_wide = widen_i16_to_i32(sl);
    let product = sk_wide * sl_wide;
    let scaled = u32::from_le_bytes(product.to_le_bytes()).wrapping_shl(1);
    let [n0, n1, m0, m1] = scaled.to_le_bytes();
    (u16::from_le_bytes([m0, m1]), u16::from_le_bytes([n0, n1]))
}

const fn widen_i16_to_i32(value: i16) -> i32 {
    let [b0, b1] = value.to_le_bytes();
    let sign = if b1 & 0x80 != 0 { 0xFF } else { 0x00 };
    i32::from_le_bytes([b0, b1, sign, sign])
}

/// Execute one of the 16 ALU operations (`0x0..=0xF`) on left operand `q`
/// with right operand `p`, current accumulator `flags`, and opposite
/// accumulator carry `opposite_c`.
///
/// Operation `0` leaves the accumulator and all flags untouched (spec note 4).
#[must_use]
#[allow(clippy::too_many_lines)] // Flat 16-operation ALU dispatch and flag update table.
pub(crate) const fn execute(
    alu: u8,
    q: u16,
    p: u16,
    flags: Flags,
    opposite_c: bool,
) -> (u16, Flags) {
    let op = alu & 0x0F;
    if op == 0 {
        return (q, flags);
    }

    let old_ov1 = flags.ov1();
    let old_s1 = flags.s1();
    let opp_c_u16: u16 = if opposite_c { 1 } else { 0 };
    let opp_c_u32: u32 = if opposite_c { 1 } else { 0 };

    let (result, c, ov0, arithmetic) = match op {
        // 1: OR
        0x1 => (q | p, false, false, false),
        // 2: AND
        0x2 => (q & p, false, false, false),
        // 3: XOR
        0x3 => (q ^ p, false, false, false),
        // 4: SUB (q - p)
        0x4 => {
            let qw = widen_u16_to_u32(q);
            let pw = widen_u16_to_u32(p);
            let r = low16(qw.wrapping_sub(pw));
            let borrow = qw < pw;
            let overflow = ((q ^ p) & (q ^ r) & 0x8000) != 0;
            (r, borrow, overflow, true)
        }
        // 5: ADD (q + p)
        0x5 => {
            let wide = widen_u16_to_u32(q) + widen_u16_to_u32(p);
            let r = low16(wide);
            let carry = wide > 0xFFFF;
            let overflow = (!(q ^ p) & (q ^ r) & 0x8000) != 0;
            (r, carry, overflow, true)
        }
        // 6: SBB (q - p - opposite_c)
        0x6 => {
            let qw = widen_u16_to_u32(q);
            let subtrahend = widen_u16_to_u32(p) + opp_c_u32;
            let r = low16(qw.wrapping_sub(subtrahend));
            let borrow = qw < subtrahend;
            let overflow = ((q ^ p) & (q ^ r) & 0x8000) != 0;
            (r, borrow, overflow, true)
        }
        // 7: ADC (q + p + opposite_c)
        0x7 => {
            let wide = widen_u16_to_u32(q) + widen_u16_to_u32(p) + opp_c_u32;
            let r = low16(wide);
            let carry = wide > 0xFFFF;
            let overflow = (!(q ^ p) & (q ^ r) & 0x8000) != 0;
            (r, carry, overflow, true)
        }
        // 8: DEC (q - 1)
        0x8 => {
            let r = q.wrapping_sub(1);
            let borrow = q == 0;
            let overflow = q == 0x8000;
            (r, borrow, overflow, true)
        }
        // 9: INC (q + 1)
        0x9 => {
            let r = q.wrapping_add(1);
            let carry = q == 0xFFFF;
            let overflow = q == 0x7FFF;
            (r, carry, overflow, true)
        }
        // A: CMP (ones' complement)
        0xA => (!q, false, false, false),
        // B: SHR1 (arithmetic right shift by 1)
        0xB => ((q >> 1) | (q & 0x8000), (q & 1) != 0, false, false),
        // C: SHL1 (left shift by 1, inserting opposite C)
        0xC => ((q << 1) | opp_c_u16, (q & 0x8000) != 0, false, false),
        // D: SHL2 (left shift by 2, filling vacated bits with ones)
        0xD => ((q << 2) | 0x0003, false, false, false),
        // E: SHL4 (left shift by 4, filling vacated bits with ones)
        0xE => ((q << 4) | 0x000F, false, false, false),
        // F: XCHG (exchange accumulator bytes)
        _ => (q.swap_bytes(), false, false, false),
    };

    let s0 = (result & 0x8000) != 0;
    let z = result == 0;
    let s1 = if old_ov1 { old_s1 } else { s0 };
    let ov1 = if arithmetic {
        if ov0 {
            if old_ov1 { s0 == old_s1 } else { true }
        } else {
            old_ov1
        }
    } else {
        false
    };

    (result, Flags::from_parts(c, z, ov0, ov1, s0, s1))
}

const fn widen_u16_to_u32(value: u16) -> u32 {
    let [b0, b1] = value.to_le_bytes();
    u32::from_le_bytes([b0, b1, 0, 0])
}
