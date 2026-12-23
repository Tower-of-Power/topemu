// SPDX-License-Identifier: MPL-2.0
//! The `ARMv6` parallel add and subtract family (manual part A, chapter A4: `SADD16` …
//! `UHSUB8`) and the GE flags.
//!
//! Encoding: `cond 0110 0ppp Rn Rd 1111 ooo1 Rm`, where `ppp` is the [`Prefix`] and `ooo`
//! the [`Op`]. Six prefixes × six operations = 36 instructions.
//!
//! Lane model. Each operation splits the operands into two 16-bit or four 8-bit lanes. A
//! lane is computed at full precision first (the "wide" value), then the prefix decides
//! what is stored and whether GE is written:
//!
//! | Prefix | Operands read as | Stored            | GE lane bit                        |
//! |--------|------------------|-------------------|------------------------------------|
//! | S      | signed           | wide, truncated   | wide ≥ 0                           |
//! | Q      | signed           | signed saturation | not written                        |
//! | SH     | signed           | wide >> 1         | not written                        |
//! | U      | unsigned         | wide, truncated   | add: carry out; subtract: wide ≥ 0 |
//! | UQ     | unsigned         | unsigned saturation | not written                      |
//! | UH     | unsigned         | wide >> 1         | not written                        |

/// Bits 22:20 of the instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Prefix {
    /// `S`: signed, modulo, writes GE.
    Signed = 0b001,
    /// `Q`: signed saturating.
    SignedSaturating = 0b010,
    /// `SH`: signed halving.
    SignedHalving = 0b011,
    /// `U`: unsigned, modulo, writes GE.
    Unsigned = 0b101,
    /// `UQ`: unsigned saturating.
    UnsignedSaturating = 0b110,
    /// `UH`: unsigned halving.
    UnsignedHalving = 0b111,
}

impl Prefix {
    /// Decode bits 22:20. `0b000` and `0b100` are not parallel instructions.
    #[must_use]
    pub const fn from_bits(bits: u32) -> Option<Self> {
        match bits & 7 {
            0b001 => Some(Self::Signed),
            0b010 => Some(Self::SignedSaturating),
            0b011 => Some(Self::SignedHalving),
            0b101 => Some(Self::Unsigned),
            0b110 => Some(Self::UnsignedSaturating),
            0b111 => Some(Self::UnsignedHalving),
            _ => None,
        }
    }

    const fn signed(self) -> bool {
        matches!(
            self,
            Self::Signed | Self::SignedSaturating | Self::SignedHalving
        )
    }
}

/// Bits 7:5 of the instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Op {
    /// Two 16-bit additions.
    Add16 = 0b000,
    /// High lane `Rn.hi + Rm.lo`, low lane `Rn.lo - Rm.hi`.
    AddSubX = 0b001,
    /// High lane `Rn.hi - Rm.lo`, low lane `Rn.lo + Rm.hi`.
    SubAddX = 0b010,
    /// Two 16-bit subtractions.
    Sub16 = 0b011,
    /// Four 8-bit additions.
    Add8 = 0b100,
    /// Four 8-bit subtractions.
    Sub8 = 0b111,
}

impl Op {
    /// Decode bits 7:5. `0b101` and `0b110` are unallocated.
    #[must_use]
    pub const fn from_bits(bits: u32) -> Option<Self> {
        match bits & 7 {
            0b000 => Some(Self::Add16),
            0b001 => Some(Self::AddSubX),
            0b010 => Some(Self::SubAddX),
            0b011 => Some(Self::Sub16),
            0b100 => Some(Self::Add8),
            0b111 => Some(Self::Sub8),
            _ => None,
        }
    }
}

/// One lane's operand, widened according to the prefix.
const fn lane(word: u32, shift: u32, width: u32, signed: bool) -> i32 {
    let raw = (word >> shift) & ((1 << width) - 1);
    if signed {
        let unused = 32 - width;
        ((raw << unused) as i32) >> unused
    } else {
        raw as i32
    }
}

/// Store rule and GE rule of one lane. Returns the stored bits (already masked to the lane
/// width) and the GE bit when the prefix writes one.
const fn finish(prefix: Prefix, wide: i32, width: u32, is_add: bool) -> (u32, Option<bool>) {
    let mask = (1_u32 << width) - 1;
    match prefix {
        Prefix::Signed => (wide as u32 & mask, Some(wide >= 0)),
        Prefix::Unsigned => {
            let ge = if is_add {
                wide >= (1 << width)
            } else {
                wide >= 0
            };
            (wide as u32 & mask, Some(ge))
        }
        Prefix::SignedSaturating => {
            let (r, _) = crate::sat::signed_sat(wide as i64, width);
            (r as u32 & mask, None)
        }
        Prefix::UnsignedSaturating => {
            let (r, _) = crate::sat::unsigned_sat(wide as i64, width);
            (r & mask, None)
        }
        Prefix::SignedHalving | Prefix::UnsignedHalving => ((wide >> 1) as u32 & mask, None),
    }
}

/// Execute one parallel instruction. Returns `Rd` and, for the `S` and `U` prefixes, the
/// new GE field in bits 3:0 (crate header, quirks 2 and 3).
#[must_use]
pub const fn parallel(prefix: Prefix, op: Op, rn: u32, rm: u32) -> (u32, Option<u8>) {
    let s = prefix.signed();
    let mut rd = 0_u32;
    let mut ge = 0_u8;
    let mut writes_ge = false;
    match op {
        Op::Add8 | Op::Sub8 => {
            let is_add = matches!(op, Op::Add8);
            let mut i = 0;
            while i < 4 {
                let a = lane(rn, i * 8, 8, s);
                let b = lane(rm, i * 8, 8, s);
                let wide = if is_add { a + b } else { a - b };
                let (bits, flag) = finish(prefix, wide, 8, is_add);
                rd |= bits << (i * 8);
                if let Some(f) = flag {
                    writes_ge = true;
                    if f {
                        ge |= 1 << i;
                    }
                }
                i += 1;
            }
        }
        Op::Add16 | Op::AddSubX | Op::SubAddX | Op::Sub16 => {
            // Operand of `Rm` for (low lane, high lane), and whether each lane adds.
            let (m_lo, m_hi, add_lo, add_hi) = match op {
                Op::Add16 => (0, 16, true, true),
                Op::Sub16 => (0, 16, false, false),
                Op::AddSubX => (16, 0, false, true),
                _ => (16, 0, true, false),
            };
            let a_lo = lane(rn, 0, 16, s);
            let b_lo = lane(rm, m_lo, 16, s);
            let wide_lo = if add_lo { a_lo + b_lo } else { a_lo - b_lo };
            let (bits_lo, flag_lo) = finish(prefix, wide_lo, 16, add_lo);
            let a_hi = lane(rn, 16, 16, s);
            let b_hi = lane(rm, m_hi, 16, s);
            let wide_hi = if add_hi { a_hi + b_hi } else { a_hi - b_hi };
            let (bits_hi, flag_hi) = finish(prefix, wide_hi, 16, add_hi);
            rd = (bits_hi << 16) | bits_lo;
            if let Some(f) = flag_lo {
                writes_ge = true;
                if f {
                    ge |= 0b0011;
                }
            }
            if let Some(f) = flag_hi {
                writes_ge = true;
                if f {
                    ge |= 0b1100;
                }
            }
        }
    }
    (rd, if writes_ge { Some(ge) } else { None })
}
