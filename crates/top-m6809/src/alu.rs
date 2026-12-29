// SPDX-License-Identifier: MPL-2.0
//! Pure 8-bit and 16-bit ALU operations and condition-code updates for the MC6809.
//!
//! Flag rules follow the official Motorola MC6809 Programming Manual (M6809PM/AD) \[2].

/// Entire state stacked flag (CC bit 7).
pub const CC_E: u8 = 0x80;
/// Fast IRQ mask flag (CC bit 6; 1 = masked).
pub const CC_F: u8 = 0x40;
/// Half-carry flag (CC bit 5; carry from bit 3 to bit 4).
pub const CC_H: u8 = 0x20;
/// Normal IRQ mask flag (CC bit 4; 1 = masked).
pub const CC_I: u8 = 0x10;
/// Negative flag (CC bit 3).
pub const CC_N: u8 = 0x08;
/// Zero flag (CC bit 2).
pub const CC_Z: u8 = 0x04;
/// Signed two's-complement overflow flag (CC bit 1).
pub const CC_V: u8 = 0x02;
/// Carry / unsigned borrow flag (CC bit 0).
pub const CC_C: u8 = 0x01;

/// Sign-extends an 8-bit two's-complement byte to 16 bits.
#[inline]
pub const fn sign_extend_8(byte: u8) -> u16 {
    let hi = if byte & 0x80 != 0 { 0xFF } else { 0x00 };
    u16::from_be_bytes([hi, byte])
}

#[inline]
pub fn set_nz8(cc: &mut u8, val: u8) {
    *cc &= !(CC_N | CC_Z);
    if val & 0x80 != 0 {
        *cc |= CC_N;
    }
    if val == 0 {
        *cc |= CC_Z;
    }
}

/// 8-bit logical / load / store flags: updates N and Z, clears V, preserves H and C.
#[inline]
pub fn set_nzv0_8(cc: &mut u8, val: u8) {
    *cc &= !(CC_N | CC_Z | CC_V);
    if val & 0x80 != 0 {
        *cc |= CC_N;
    }
    if val == 0 {
        *cc |= CC_Z;
    }
}

/// 16-bit load / store flags: updates N and Z, clears V, preserves H and C.
#[inline]
pub fn set_nzv0_16(cc: &mut u8, val: u16) {
    *cc &= !(CC_N | CC_Z | CC_V);
    if val & 0x8000 != 0 {
        *cc |= CC_N;
    }
    if val == 0 {
        *cc |= CC_Z;
    }
}

/// 8-bit `ADD` (`ADDA`, `ADDB`): updates H, N, Z, V, C.
#[inline]
pub fn add8(cc: &mut u8, a: u8, b: u8) -> u8 {
    let sum = u16::from(a) + u16::from(b);
    let r = sum.to_le_bytes()[0];
    *cc &= !(CC_H | CC_N | CC_Z | CC_V | CC_C);
    if ((a ^ b ^ r) & 0x10) != 0 {
        *cc |= CC_H;
    }
    if r & 0x80 != 0 {
        *cc |= CC_N;
    }
    if r == 0 {
        *cc |= CC_Z;
    }
    if ((a ^ r) & (b ^ r) & 0x80) != 0 {
        *cc |= CC_V;
    }
    if sum > 0xFF {
        *cc |= CC_C;
    }
    r
}

/// 8-bit `ADC` (`ADCA`, `ADCB`): updates H, N, Z, V, C.
#[inline]
pub fn adc8(cc: &mut u8, a: u8, b: u8) -> u8 {
    let c_in = u16::from(*cc & CC_C);
    let sum = u16::from(a) + u16::from(b) + c_in;
    let r = sum.to_le_bytes()[0];
    *cc &= !(CC_H | CC_N | CC_Z | CC_V | CC_C);
    if ((a ^ b ^ r) & 0x10) != 0 {
        *cc |= CC_H;
    }
    if r & 0x80 != 0 {
        *cc |= CC_N;
    }
    if r == 0 {
        *cc |= CC_Z;
    }
    if ((a ^ r) & (b ^ r) & 0x80) != 0 {
        *cc |= CC_V;
    }
    if sum > 0xFF {
        *cc |= CC_C;
    }
    r
}

/// 8-bit `SUB` / `CMP` (`SUBA`, `SUBB`, `CMPA`, `CMPB`): updates N, Z, V, C (borrow).
/// H is officially undefined on the MC6809 and left unchanged.
#[inline]
pub fn sub8(cc: &mut u8, a: u8, b: u8) -> u8 {
    let r = a.wrapping_sub(b);
    *cc &= !(CC_N | CC_Z | CC_V | CC_C);
    if r & 0x80 != 0 {
        *cc |= CC_N;
    }
    if r == 0 {
        *cc |= CC_Z;
    }
    if ((a ^ b) & (a ^ r) & 0x80) != 0 {
        *cc |= CC_V;
    }
    if a < b {
        *cc |= CC_C;
    }
    r
}

/// 8-bit `SBC` (`SBCA`, `SBCB`): updates N, Z, V, C (borrow).
/// H is officially undefined on the MC6809 and left unchanged.
#[inline]
pub fn sbc8(cc: &mut u8, a: u8, b: u8) -> u8 {
    let c_in = *cc & CC_C;
    let sub = u16::from(b) + u16::from(c_in);
    let r = a.wrapping_sub(b).wrapping_sub(c_in);
    *cc &= !(CC_N | CC_Z | CC_V | CC_C);
    if r & 0x80 != 0 {
        *cc |= CC_N;
    }
    if r == 0 {
        *cc |= CC_Z;
    }
    if ((a ^ b) & (a ^ r) & 0x80) != 0 {
        *cc |= CC_V;
    }
    if u16::from(a) < sub {
        *cc |= CC_C;
    }
    r
}

/// 16-bit `ADDD`: updates N, Z, V, C; H is unaffected.
#[inline]
pub fn add16(cc: &mut u8, a: u16, b: u16) -> u16 {
    let sum = u32::from(a) + u32::from(b);
    let [lo, hi, _, _] = sum.to_le_bytes();
    let r = u16::from_le_bytes([lo, hi]);
    *cc &= !(CC_N | CC_Z | CC_V | CC_C);
    if r & 0x8000 != 0 {
        *cc |= CC_N;
    }
    if r == 0 {
        *cc |= CC_Z;
    }
    if ((a ^ r) & (b ^ r) & 0x8000) != 0 {
        *cc |= CC_V;
    }
    if sum > 0xFFFF {
        *cc |= CC_C;
    }
    r
}

/// 16-bit `SUBD` / `CMPD` / `CMPX` / `CMPY` / `CMPU` / `CMPS`: updates N, Z, V, C (borrow);
/// H is unaffected.
#[inline]
pub fn sub16(cc: &mut u8, a: u16, b: u16) -> u16 {
    let r = a.wrapping_sub(b);
    *cc &= !(CC_N | CC_Z | CC_V | CC_C);
    if r & 0x8000 != 0 {
        *cc |= CC_N;
    }
    if r == 0 {
        *cc |= CC_Z;
    }
    if ((a ^ b) & (a ^ r) & 0x8000) != 0 {
        *cc |= CC_V;
    }
    if a < b {
        *cc |= CC_C;
    }
    r
}

/// `DAA` (Decimal Addition Adjust on A) \[2]\[5].
///
/// Updates N and Z from the adjusted result, sets C if a decimal carry out
/// occurs (and never clears an incoming C = 1), and leaves H and V unchanged.
#[inline]
pub fn daa(cc: &mut u8, a: u8) -> u8 {
    let msn = a & 0xF0;
    let lsn = a & 0x0F;
    let mut cf = 0u8;
    if lsn > 0x09 || (*cc & CC_H) != 0 {
        cf |= 0x06;
    }
    if msn > 0x80 && lsn > 0x09 {
        cf |= 0x60;
    }
    if msn > 0x90 || (*cc & CC_C) != 0 {
        cf |= 0x60;
    }
    let res = u16::from(a) + u16::from(cf);
    let r = res.to_le_bytes()[0];
    set_nz8(cc, r);
    if res > 0xFF {
        *cc |= CC_C;
    }
    r
}

/// `MUL` (unsigned 8x8 -> 16): `D = A * B`, sets `Z = (D == 0)` and
/// `C = (B & 0x80 != 0)` (bit 7 of low byte); leaves H, N, V unchanged \[2].
#[inline]
pub fn mul(cc: &mut u8, a: u8, b: u8) -> u16 {
    let prod = u16::from(a) * u16::from(b);
    *cc &= !(CC_Z | CC_C);
    if prod == 0 {
        *cc |= CC_Z;
    }
    if (prod & 0x0080) != 0 {
        *cc |= CC_C;
    }
    prod
}

/// `NEG`: `0 - x`. Sets N, Z, `V = (r == 0x80)`, `C = (r != 0)`.
#[inline]
pub fn neg8(cc: &mut u8, x: u8) -> u8 {
    let r = 0u8.wrapping_sub(x);
    *cc &= !(CC_N | CC_Z | CC_V | CC_C);
    if r & 0x80 != 0 {
        *cc |= CC_N;
    }
    if r == 0 {
        *cc |= CC_Z;
    }
    if r == 0x80 {
        *cc |= CC_V;
    }
    if r != 0 {
        *cc |= CC_C;
    }
    r
}

/// `COM`: `!x`. Sets N, Z, clears V, always sets C = 1.
#[inline]
pub fn com8(cc: &mut u8, x: u8) -> u8 {
    let r = !x;
    set_nzv0_8(cc, r);
    *cc |= CC_C;
    r
}

/// `LSR`: logical shift right by 1. Clears N, updates Z and C, preserves V \[2].
#[inline]
pub fn lsr8(cc: &mut u8, x: u8) -> u8 {
    let r = x >> 1;
    *cc &= !(CC_N | CC_Z | CC_C);
    if r == 0 {
        *cc |= CC_Z;
    }
    if x & 0x01 != 0 {
        *cc |= CC_C;
    }
    r
}

/// `ROR`: rotate right through carry. Updates N, Z, C; preserves V \[2].
#[inline]
pub fn ror8(cc: &mut u8, x: u8) -> u8 {
    let c_in = (*cc & CC_C) << 7;
    let r = c_in | (x >> 1);
    *cc &= !(CC_N | CC_Z | CC_C);
    if r & 0x80 != 0 {
        *cc |= CC_N;
    }
    if r == 0 {
        *cc |= CC_Z;
    }
    if x & 0x01 != 0 {
        *cc |= CC_C;
    }
    r
}

/// `ASR`: arithmetic shift right by 1. Updates N, Z, C; preserves V \[2].
#[inline]
pub fn asr8(cc: &mut u8, x: u8) -> u8 {
    let r = (x & 0x80) | (x >> 1);
    *cc &= !(CC_N | CC_Z | CC_C);
    if r & 0x80 != 0 {
        *cc |= CC_N;
    }
    if r == 0 {
        *cc |= CC_Z;
    }
    if x & 0x01 != 0 {
        *cc |= CC_C;
    }
    r
}

/// `ASL` / `LSL`: shift left by 1. Updates N, Z, `V = old_b7 ^ old_b6`, C \[2].
#[inline]
pub fn asl8(cc: &mut u8, x: u8) -> u8 {
    let r = x << 1;
    *cc &= !(CC_N | CC_Z | CC_V | CC_C);
    if r & 0x80 != 0 {
        *cc |= CC_N;
    }
    if r == 0 {
        *cc |= CC_Z;
    }
    if ((x ^ r) & 0x80) != 0 {
        *cc |= CC_V;
    }
    if x & 0x80 != 0 {
        *cc |= CC_C;
    }
    r
}

/// `ROL`: rotate left through carry. Updates N, Z, `V = old_b7 ^ old_b6`, C \[2].
#[inline]
pub fn rol8(cc: &mut u8, x: u8) -> u8 {
    let c_in = *cc & CC_C;
    let r = (x << 1) | c_in;
    *cc &= !(CC_N | CC_Z | CC_V | CC_C);
    if r & 0x80 != 0 {
        *cc |= CC_N;
    }
    if r == 0 {
        *cc |= CC_Z;
    }
    if ((x ^ r) & 0x80) != 0 {
        *cc |= CC_V;
    }
    if x & 0x80 != 0 {
        *cc |= CC_C;
    }
    r
}

/// `DEC`: `x - 1`. Updates N, Z, `V = (x == 0x80)`; preserves C.
#[inline]
pub fn dec8(cc: &mut u8, x: u8) -> u8 {
    let r = x.wrapping_sub(1);
    *cc &= !(CC_N | CC_Z | CC_V);
    if r & 0x80 != 0 {
        *cc |= CC_N;
    }
    if r == 0 {
        *cc |= CC_Z;
    }
    if x == 0x80 {
        *cc |= CC_V;
    }
    r
}

/// `INC`: `x + 1`. Updates N, Z, `V = (x == 0x7F)`; preserves C.
#[inline]
pub fn inc8(cc: &mut u8, x: u8) -> u8 {
    let r = x.wrapping_add(1);
    *cc &= !(CC_N | CC_Z | CC_V);
    if r & 0x80 != 0 {
        *cc |= CC_N;
    }
    if r == 0 {
        *cc |= CC_Z;
    }
    if x == 0x7F {
        *cc |= CC_V;
    }
    r
}

/// `TST`: tests `x` without modifying it. Updates N, Z, clears V, preserves C.
#[inline]
pub fn tst8(cc: &mut u8, x: u8) {
    set_nzv0_8(cc, x);
}

/// `CLR`: returns `0`. Clears N, V, C and sets Z = 1 \[2].
#[inline]
pub fn clr8(cc: &mut u8) -> u8 {
    *cc &= !(CC_N | CC_V | CC_C);
    *cc |= CC_Z;
    0
}

/// Evaluates the 4-bit branch condition (`op & 0x0F`) for `0x20..=0x2F` and
/// `0x10 0x20..=0x2F`.
#[inline]
pub fn branch_cond(cc: u8, cond: u8) -> bool {
    let n = (cc & CC_N) != 0;
    let z = (cc & CC_Z) != 0;
    let v = (cc & CC_V) != 0;
    let c = (cc & CC_C) != 0;
    match cond & 0x0F {
        0x0 => true,           // BRA / LBRA
        0x1 => false,          // BRN / LBRN
        0x2 => !(c || z),      // BHI / LBHI
        0x3 => c || z,         // BLS / LBLS
        0x4 => !c,             // BCC / BHS / LBCC / LBHS
        0x5 => c,              // BCS / BLO / LBCS / LBLO
        0x6 => !z,             // BNE / LBNE
        0x7 => z,              // BEQ / LBEQ
        0x8 => !v,             // BVC / LBVC
        0x9 => v,              // BVS / LBVS
        0xA => !n,             // BPL / LBPL
        0xB => n,              // BMI / LBMI
        0xC => n == v,         // BGE / LBGE
        0xD => n != v,         // BLT / LBLT
        0xE => !z && (n == v), // BGT / LBGT
        0xF => z || (n != v),  // BLE / LBLE
        _ => unreachable!(),
    }
}
