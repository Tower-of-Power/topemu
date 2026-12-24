// SPDX-License-Identifier: MPL-2.0
//! `ARMv6` byte and halfword manipulation: reversal, extension, packing, selection, sum of
//! absolute differences, and the multiplies that fit in a pure function. Manual part A,
//! chapter A4 (`REV`, `REV16`, `REVSH`, `SXTB` … `UXTAH`, `PKHBT`, `PKHTB`, `SEL`, `USAD8`,
//! `USADA8`, `UMAAL`, `SMMUL`, `SMMLA`, `SMMLS`, `CLZ`).

/// `REV`: reverse the four bytes.
#[must_use]
pub const fn rev(rm: u32) -> u32 {
    rm.swap_bytes()
}

/// `REV16`: reverse the two bytes of each halfword.
#[must_use]
pub const fn rev16(rm: u32) -> u32 {
    ((rm & 0x00FF_00FF) << 8) | ((rm >> 8) & 0x00FF_00FF)
}

/// `REVSH`: reverse the low halfword's bytes and sign-extend.
#[must_use]
pub const fn revsh(rm: u32) -> u32 {
    (rm as u16).swap_bytes() as i16 as i32 as u32
}

/// `CLZ` (`ARMv5T`): count of leading zeros, 32 for zero.
#[must_use]
pub const fn clz(rm: u32) -> u32 {
    rm.leading_zeros()
}

/// Bits 22:20 of an extend instruction (`cond 0110 1ooo Rn Rd rot 00 0111 Rm`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Extend {
    /// `SXTB16` / `SXTAB16`: two bytes to two signed halfwords.
    SignedByte16 = 0b000,
    /// `SXTB` / `SXTAB`.
    SignedByte = 0b010,
    /// `SXTH` / `SXTAH`.
    SignedHalf = 0b011,
    /// `UXTB16` / `UXTAB16`.
    UnsignedByte16 = 0b100,
    /// `UXTB` / `UXTAB`.
    UnsignedByte = 0b110,
    /// `UXTH` / `UXTAH`.
    UnsignedHalf = 0b111,
}

impl Extend {
    /// Decode bits 22:20. `0b001` and `0b101` are unallocated in this group.
    #[must_use]
    pub const fn from_bits(bits: u32) -> Option<Self> {
        match bits & 7 {
            0b000 => Some(Self::SignedByte16),
            0b010 => Some(Self::SignedByte),
            0b011 => Some(Self::SignedHalf),
            0b100 => Some(Self::UnsignedByte16),
            0b110 => Some(Self::UnsignedByte),
            0b111 => Some(Self::UnsignedHalf),
            _ => None,
        }
    }
}

/// An extend instruction. `rot` is the 2-bit rotation field (`Rm` is rotated right by
/// `8 * rot` first). `rn` is `Some` for the accumulate forms and `None` when the `Rn` field
/// is 15 (crate header, quirk 5). The 16-bit forms add lane by lane without carry between
/// the halfwords.
#[must_use]
pub fn extend(kind: Extend, rm: u32, rot: u32, rn: Option<u32>) -> u32 {
    let x = rm.rotate_right((rot & 3) * 8);
    let acc = rn.unwrap_or(0);
    match kind {
        Extend::SignedByte => acc.wrapping_add(x as u8 as i8 as i32 as u32),
        Extend::SignedHalf => acc.wrapping_add(x as u16 as i16 as i32 as u32),
        Extend::UnsignedByte => acc.wrapping_add(x & 0xFF),
        Extend::UnsignedHalf => acc.wrapping_add(x & 0xFFFF),
        Extend::SignedByte16 | Extend::UnsignedByte16 => {
            let signed = matches!(kind, Extend::SignedByte16);
            let lo_byte = x as u8;
            let hi_byte = (x >> 16) as u8;
            let (lo, hi) = if signed {
                (lo_byte as i8 as u16, hi_byte as i8 as u16)
            } else {
                (lo_byte as u16, hi_byte as u16)
            };
            let lo = (acc as u16).wrapping_add(lo);
            let hi = ((acc >> 16) as u16).wrapping_add(hi);
            ((hi as u32) << 16) | lo as u32
        }
    }
}

/// `PKHBT`: low halfword from `Rn`, high halfword from `Rm LSL #imm`.
#[must_use]
pub const fn pkhbt(rn: u32, rm: u32, imm: u32) -> u32 {
    (rn & 0x0000_FFFF) | ((rm << (imm & 31)) & 0xFFFF_0000)
}

/// `PKHTB`: high halfword from `Rn`, low halfword from `Rm ASR #imm`, where an amount of 0
/// means 32 (crate header, quirk 6).
#[must_use]
pub const fn pkhtb(rn: u32, rm: u32, imm: u32) -> u32 {
    let amount = match imm & 31 {
        0 => 31,
        n => n,
    };
    (rn & 0xFFFF_0000) | ((((rm as i32) >> amount) as u32) & 0x0000_FFFF)
}

/// `SEL`: byte `i` of the result comes from `Rn` when GE\[i\] is set, from `Rm` otherwise.
#[must_use]
pub const fn sel(ge: u8, rn: u32, rm: u32) -> u32 {
    let mut mask = 0_u32;
    let mut i = 0;
    while i < 4 {
        if ge & (1 << i) != 0 {
            mask |= 0xFF << (i * 8);
        }
        i += 1;
    }
    (rn & mask) | (rm & !mask)
}

/// `USAD8` (`acc` = 0) and `USADA8`: sum of the absolute differences of the four bytes,
/// plus the accumulate operand.
#[must_use]
pub const fn usada8(rm: u32, rs: u32, acc: u32) -> u32 {
    let mut sum = acc;
    let mut i = 0;
    while i < 4 {
        let a = (rm >> (i * 8)) & 0xFF;
        let b = (rs >> (i * 8)) & 0xFF;
        sum = sum.wrapping_add(a.abs_diff(b));
        i += 1;
    }
    sum
}

/// `UMAAL`: `RdHi:RdLo = Rm * Rs + RdLo + RdHi`, unsigned. The sum cannot overflow 64 bits.
/// Returns `(RdLo, RdHi)`.
#[must_use]
pub const fn umaal(rm: u32, rs: u32, rd_lo: u32, rd_hi: u32) -> (u32, u32) {
    let r = rm as u64 * rs as u64 + rd_lo as u64 + rd_hi as u64;
    (r as u32, (r >> 32) as u32)
}

/// `SMMUL` (`acc` = `None`), `SMMLA` (`subtract` false) and `SMMLS` (`subtract` true): the
/// most significant 32 bits of `(Rn << 32) ± Rm * Rs`, with `0x8000_0000` added first when
/// the R bit of the instruction asks for rounding.
#[must_use]
pub fn smm(rm: u32, rs: u32, acc: Option<u32>, subtract: bool, round: bool) -> u32 {
    let product = rm as i32 as i64 * rs as i32 as i64;
    let base = acc.map_or(0, |rn| (rn as i32 as i64) << 32);
    let mut value = if subtract {
        base.wrapping_sub(product)
    } else {
        base.wrapping_add(product)
    };
    if round {
        value = value.wrapping_add(0x8000_0000);
    }
    (value >> 32) as u32
}
