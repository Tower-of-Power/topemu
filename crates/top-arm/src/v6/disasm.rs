// SPDX-License-Identifier: MPL-2.0
//! Text of the added instructions, for debuggers. Presentation only: it reads nothing and
//! changes nothing, and the text is not a stable interface.
//!
//! [`Arm`] and [`Thumb`] format one word with the address it was fetched from, so that a
//! branch shows its absolute target. They know only the rows of [`super::decode`]: any other
//! word prints as `undefined`, `ARMv4T` instructions included. Use
//! [`crate::disasm::Instruction`] for the combined instruction set.
//!
//! The syntax is the unified one of ARM DDI 0406C (condition at the end of the mnemonic,
//! `ASX` and `SAX` for the exchanging forms), with the register names and the `cs`/`cc`
//! condition names of `top-arm`. A subtracted offset of zero prints as `#-0`, because it is
//! a different encoding from `#0`. The suffix of a Thumb `BLX` pair prints alone, as
//! `blx.lo`, in the way `top-arm` prints `bl.lo`; the target of the pair is the one of `BL`
//! with bits 1:0 clear.

use core::fmt;

use super::decode::{Row, lookup_arm, lookup_thumb};
use super::simd::{Op, Prefix};
use crate::level::Arch;

/// One ARM word, the address it sits at and the architecture level to read it with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arm {
    pub opcode: u32,
    pub address: u32,
    pub level: Arch,
}

/// One Thumb halfword and the architecture level to read it with. No added Thumb
/// instruction shows an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Thumb {
    pub opcode: u16,
    pub level: Arch,
}

const REGISTERS: [&str; 16] = [
    "r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8", "r9", "r10", "r11", "r12", "sp", "lr",
    "pc",
];
/// Index 14 is "always"; index 15 is the unconditional space, whose mnemonics take none.
const CONDITIONS: [&str; 16] = [
    "eq", "ne", "cs", "cc", "mi", "pl", "vs", "vc", "hi", "ls", "ge", "lt", "gt", "le", "", "",
];
/// Bits 24:23 of `SRS` and `RFE`: before (P) and increment (U).
const BLOCK_MODES: [&str; 4] = ["da", "ia", "db", "ib"];
const SHIFTS: [&str; 4] = ["lsl", "lsr", "asr", "ror"];
/// Coprocessor register transfers name the flags where a core register field is 15.
const FLAGS: &str = "apsr_nzcv";

/// The register whose number sits at bit `at`.
const fn reg(word: u32, at: u32) -> &'static str {
    REGISTERS[((word >> at) & 15) as usize]
}

const fn bit(word: u32, at: u32) -> bool {
    (word >> at) & 1 != 0
}

const fn field(word: u32, at: u32, width: u32) -> u32 {
    (word >> at) & ((1 << width) - 1)
}

/// `b` or `t`: which half of an operand a halfword multiply takes.
const fn half(word: u32, at: u32) -> &'static str {
    if bit(word, at) { "t" } else { "b" }
}

/// `x` where the halves of the second operand are exchanged, `r` where the result is rounded.
const fn suffix(word: u32, text: &'static str) -> &'static str {
    if bit(word, 5) { text } else { "" }
}

const fn minus(word: u32) -> &'static str {
    if bit(word, 23) { "" } else { "-" }
}

const fn bang(set: bool) -> &'static str {
    if set { "!" } else { "" }
}

/// The interrupt mask letters of `CPS`: A, I and F from bit 2 down.
fn masks(f: &mut fmt::Formatter<'_>, bits: u32) -> fmt::Result {
    for (at, letter) in [(2, "a"), (1, "i"), (0, "f")] {
        if bit(bits, at) {
            f.write_str(letter)?;
        }
    }
    Ok(())
}

/// An immediate offset inside the brackets: nothing for `#0`, but `#-0` is kept.
fn offset(f: &mut fmt::Formatter<'_>, word: u32, amount: u32) -> fmt::Result {
    if amount == 0 && bit(word, 23) {
        Ok(())
    } else {
        write!(f, ", #{}{amount}", minus(word))
    }
}

impl Arm {
    /// MSR selects status bytes by bits 19:16, in flags, status, extension,
    /// control order (ARM DDI 0100I, A4, MSR). Do not name an empty field set.
    pub(crate) fn msr(f: &mut fmt::Formatter<'_>, w: u32) -> fmt::Result {
        let immediate = bit(w, 25);
        if field(w, 12, 4) != 15 || field(w, 16, 4) == 0 || (!immediate && field(w, 4, 8) != 0) {
            return write!(f, ".word {w:#010x}");
        }
        let cond = CONDITIONS[(w >> 28) as usize];
        let psr = if bit(w, 22) { "spsr" } else { "cpsr" };
        write!(f, "msr{cond} {psr}_")?;
        for (at, name) in [(19, "f"), (18, "s"), (17, "x"), (16, "c")] {
            if bit(w, at) {
                f.write_str(name)?;
            }
        }
        if immediate {
            let value = field(w, 0, 8).rotate_right(2 * field(w, 8, 4));
            write!(f, ", #{value:#x}")
        } else {
            write!(f, ", {}", reg(w, 0))
        }
    }

    /// `CPS` and its two interrupt forms (bits 19:18 imod, bit 17 mode change).
    fn cps(f: &mut fmt::Formatter<'_>, w: u32) -> fmt::Result {
        let mode = field(w, 0, 5);
        if !bit(w, 19) {
            return write!(f, "cps #{mode}");
        }
        f.write_str(if bit(w, 18) { "cpsid " } else { "cpsie " })?;
        masks(f, field(w, 6, 3))?;
        if bit(w, 17) {
            write!(f, ", #{mode}")?;
        }
        Ok(())
    }

    fn preload(f: &mut fmt::Formatter<'_>, w: u32, register: bool) -> fmt::Result {
        write!(f, "pld [{}", reg(w, 16))?;
        if register {
            write!(f, ", {}{}", minus(w), reg(w, 0))?;
            let amount = field(w, 7, 5);
            match (field(w, 5, 2), amount) {
                (0, 0) => {}
                (3, 0) => f.write_str(", rrx")?,
                (kind, 0) => write!(f, ", {} #32", SHIFTS[kind as usize])?,
                (kind, _) => write!(f, ", {} #{amount}", SHIFTS[kind as usize])?,
            }
        } else {
            offset(f, w, field(w, 0, 12))?;
        }
        f.write_str("]")
    }

    /// `LDC2` and `STC2`, in the four forms bits 24, 23 and 21 select.
    fn coprocessor_memory(f: &mut fmt::Formatter<'_>, w: u32) -> fmt::Result {
        let name = if bit(w, 20) { "ldc2" } else { "stc2" };
        let long = if bit(w, 22) { "l" } else { "" };
        let bytes = field(w, 0, 8) * 4;
        write!(
            f,
            "{name}{long} p{}, c{}, [{}",
            field(w, 8, 4),
            field(w, 12, 4),
            reg(w, 16)
        )?;
        match (bit(w, 24), bit(w, 21)) {
            (true, writeback) => {
                offset(f, w, bytes)?;
                write!(f, "]{}", bang(writeback))
            }
            (false, true) => write!(f, "], #{}{bytes}", minus(w)),
            (false, false) => write!(f, "], {{{}}}", field(w, 0, 8)),
        }
    }

    /// CDP, MCR and MRC, conditional or unconditional. Reads into R15 write the flags.
    pub(crate) fn coprocessor(f: &mut fmt::Formatter<'_>, w: u32) -> fmt::Result {
        let tail = if w >> 28 == 15 {
            "2"
        } else {
            CONDITIONS[(w >> 28) as usize]
        };
        if !bit(w, 4) {
            return write!(
                f,
                "cdp{tail} p{}, #{}, c{}, c{}, c{}, #{}",
                field(w, 8, 4),
                field(w, 20, 4),
                field(w, 12, 4),
                field(w, 16, 4),
                field(w, 0, 4),
                field(w, 5, 3)
            );
        }
        let load = bit(w, 20);
        let core = if load && field(w, 12, 4) == 15 {
            FLAGS
        } else {
            reg(w, 12)
        };
        write!(
            f,
            "{}{tail} p{}, #{}, {core}, c{}, c{}, #{}",
            if load { "mrc" } else { "mcr" },
            field(w, 8, 4),
            field(w, 21, 3),
            field(w, 16, 4),
            field(w, 0, 4),
            field(w, 5, 3)
        )
    }

    /// `MCRR`, `MRRC` and their unconditional forms.
    fn coprocessor_pair(f: &mut fmt::Formatter<'_>, w: u32, tail: &str) -> fmt::Result {
        write!(
            f,
            "{}{tail} p{}, #{}, {}, {}, c{}",
            if bit(w, 20) { "mrrc" } else { "mcrr" },
            field(w, 8, 4),
            field(w, 4, 4),
            reg(w, 12),
            reg(w, 16),
            field(w, 0, 4)
        )
    }

    /// `LDRD` and `STRD` (addressing mode 3).
    fn double(f: &mut fmt::Formatter<'_>, w: u32, cond: &str) -> fmt::Result {
        write!(
            f,
            "{}{cond} {}, {}, [{}",
            if bit(w, 5) { "strd" } else { "ldrd" },
            reg(w, 12),
            reg(w | 1 << 12, 12),
            reg(w, 16)
        )?;
        let pre = bit(w, 24);
        if !pre {
            f.write_str("]")?;
        }
        let bytes = field(w, 8, 4) << 4 | field(w, 0, 4);
        match (bit(w, 22), pre) {
            (true, true) => offset(f, w, bytes)?,
            (true, false) => write!(f, ", #{}{bytes}", minus(w))?,
            (false, _) => write!(f, ", {}{}", minus(w), reg(w, 0))?,
        }
        if pre {
            write!(f, "]{}", bang(bit(w, 21)))?;
        }
        Ok(())
    }

    /// Sign and zero extension; `Rn` = 15 is the form without accumulate (quirk 5).
    fn extend(f: &mut fmt::Formatter<'_>, w: u32, cond: &str) -> fmt::Result {
        let sign = if bit(w, 22) { "u" } else { "s" };
        let size = match field(w, 20, 2) {
            0 => "b16",
            2 => "b",
            _ => "h",
        };
        if field(w, 16, 4) == 15 {
            write!(f, "{sign}xt{size}{cond} {}, {}", reg(w, 12), reg(w, 0))?;
        } else {
            write!(
                f,
                "{sign}xta{size}{cond} {}, {}, {}",
                reg(w, 12),
                reg(w, 16),
                reg(w, 0)
            )?;
        }
        match field(w, 10, 2) {
            0 => Ok(()),
            n => write!(f, ", ror #{}", n * 8),
        }
    }

    /// The shift of `PKH`, `SSAT` and `USAT`: an arithmetic shift by 0 means 32 (quirk 6).
    fn pack_shift(f: &mut fmt::Formatter<'_>, w: u32) -> fmt::Result {
        match (bit(w, 6), field(w, 7, 5)) {
            (false, 0) => Ok(()),
            (false, n) => write!(f, ", lsl #{n}"),
            (true, 0) => f.write_str(", asr #32"),
            (true, n) => write!(f, ", asr #{n}"),
        }
    }

    fn parallel(f: &mut fmt::Formatter<'_>, w: u32, cond: &str) -> fmt::Result {
        let prefix = match Prefix::from_bits(w >> 20) {
            Some(Prefix::Signed) => "s",
            Some(Prefix::SignedSaturating) => "q",
            Some(Prefix::SignedHalving) => "sh",
            Some(Prefix::Unsigned) => "u",
            Some(Prefix::UnsignedSaturating) => "uq",
            Some(Prefix::UnsignedHalving) => "uh",
            None => return f.write_str("undefined"),
        };
        let op = match Op::from_bits(w >> 5) {
            Some(Op::Add16) => "add16",
            Some(Op::AddSubX) => "asx",
            Some(Op::SubAddX) => "sax",
            Some(Op::Sub16) => "sub16",
            Some(Op::Add8) => "add8",
            Some(Op::Sub8) => "sub8",
            None => return f.write_str("undefined"),
        };
        write!(f, "{prefix}{op}{cond} ")?;
        Self::registers(f, w, [12, 16, 0])
    }

    /// Register operands, by the position of each field.
    fn registers<const N: usize>(f: &mut fmt::Formatter<'_>, w: u32, at: [u32; N]) -> fmt::Result {
        for (i, position) in at.into_iter().enumerate() {
            if i != 0 {
                f.write_str(", ")?;
            }
            f.write_str(reg(w, position))?;
        }
        Ok(())
    }

    /// The multiplies whose accumulator field (bits 15:12) is 15 in the plain form.
    fn dual(
        f: &mut fmt::Formatter<'_>,
        w: u32,
        cond: &str,
        plain: &str,
        accumulate: &str,
        tail: &str,
    ) -> fmt::Result {
        if field(w, 12, 4) == 15 {
            write!(f, "{plain}{tail}{cond} ")?;
            Self::registers(f, w, [16, 0, 8])
        } else {
            write!(f, "{accumulate}{tail}{cond} ")?;
            Self::registers(f, w, [16, 0, 8, 12])
        }
    }
}

impl fmt::Display for Arm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match lookup_arm(self.opcode, self.level) {
            Some(row) => self.fmt_row(f, row),
            None => f.write_str("undefined"),
        }
    }
}

impl Arm {
    #[allow(
        clippy::too_many_lines,
        reason = "one arm per decode row, in the order of the table"
    )]
    pub(crate) fn fmt_row(self, f: &mut fmt::Formatter<'_>, row: &Row) -> fmt::Result {
        let w = self.opcode;
        let cond = CONDITIONS[(w >> 28) as usize];
        match row.name {
            "BLX imm" => {
                let words = ((w << 8) as i32) >> 6;
                let target = self
                    .address
                    .wrapping_add(8)
                    .wrapping_add_signed(words)
                    .wrapping_add(field(w, 24, 1) * 2);
                write!(f, "blx 0x{target:08x}")
            }
            "PLD immediate" => Self::preload(f, w, false),
            "PLD register" => Self::preload(f, w, true),
            "SETEND" => write!(f, "setend {}", if bit(w, 9) { "be" } else { "le" }),
            "CPS" => Self::cps(f, w),
            "SRS" => write!(
                f,
                "srs{} sp{}, #{}",
                BLOCK_MODES[field(w, 23, 2) as usize],
                bang(bit(w, 21)),
                field(w, 0, 5)
            ),
            "RFE" => write!(
                f,
                "rfe{} {}{}",
                BLOCK_MODES[field(w, 23, 2) as usize],
                reg(w, 16),
                bang(bit(w, 21))
            ),
            "CLREX" => f.write_str("clrex"),
            "CDP2" | "MCR2" | "MRC2" => Self::coprocessor(f, w),
            "LDC2 offset or pre-indexed"
            | "LDC2 upward"
            | "LDC2 downward"
            | "STC2 offset or pre-indexed"
            | "STC2 upward"
            | "STC2 downward" => Self::coprocessor_memory(f, w),
            "MCRR2" | "MRRC2" => Self::coprocessor_pair(f, w, "2"),
            "MCRR" | "MRRC" => Self::coprocessor_pair(f, w, cond),
            "BLX reg" => write!(f, "blx{cond} {}", reg(w, 0)),
            "BXJ" => write!(f, "bxj{cond} {}", reg(w, 0)),
            "CLZ" => write!(f, "clz{cond} {}, {}", reg(w, 12), reg(w, 0)),
            "BKPT" => write!(f, "bkpt #{}", field(w, 8, 12) << 4 | field(w, 0, 4)),
            "QADD" | "QSUB" | "QDADD" | "QDSUB" => {
                let name = ["qadd", "qsub", "qdadd", "qdsub"][field(w, 21, 2) as usize];
                write!(f, "{name}{cond} ")?;
                Self::registers(f, w, [12, 0, 16])
            }
            "SMLAxy" => {
                write!(f, "smla{}{}{cond} ", half(w, 5), half(w, 6))?;
                Self::registers(f, w, [16, 0, 8, 12])
            }
            "SMLAWy" => {
                write!(f, "smlaw{}{cond} ", half(w, 6))?;
                Self::registers(f, w, [16, 0, 8, 12])
            }
            "SMULWy" => {
                write!(f, "smulw{}{cond} ", half(w, 6))?;
                Self::registers(f, w, [16, 0, 8])
            }
            "SMLALxy" => {
                write!(f, "smlal{}{}{cond} ", half(w, 5), half(w, 6))?;
                Self::registers(f, w, [12, 16, 0, 8])
            }
            "SMULxy" => {
                write!(f, "smul{}{}{cond} ", half(w, 5), half(w, 6))?;
                Self::registers(f, w, [16, 0, 8])
            }
            "LDRD" | "STRD" => Self::double(f, w, cond),
            "UMAAL" => {
                write!(f, "umaal{cond} ")?;
                Self::registers(f, w, [12, 16, 0, 8])
            }
            "LDREX" | "LDREXD" | "LDREXB" | "LDREXH" | "STREX" | "STREXD" | "STREXB" | "STREXH" => {
                let size = ["", "d", "b", "h"][field(w, 21, 2) as usize];
                let load = bit(w, 20);
                let data = if load { 12 } else { 0 };
                if load {
                    write!(f, "ldrex{size}{cond} {}", reg(w, data))?;
                } else {
                    write!(f, "strex{size}{cond} {}, {}", reg(w, 12), reg(w, data))?;
                }
                if size == "d" {
                    write!(f, ", {}", reg(w | 1 << data, data))?;
                }
                write!(f, ", [{}]", reg(w, 16))
            }
            "REV" => write!(f, "rev{cond} {}, {}", reg(w, 12), reg(w, 0)),
            "REV16" => write!(f, "rev16{cond} {}, {}", reg(w, 12), reg(w, 0)),
            "REVSH" => write!(f, "revsh{cond} {}, {}", reg(w, 12), reg(w, 0)),
            "SSAT16" => write!(
                f,
                "ssat16{cond} {}, #{}, {}",
                reg(w, 12),
                field(w, 16, 4) + 1,
                reg(w, 0)
            ),
            "USAT16" => write!(
                f,
                "usat16{cond} {}, #{}, {}",
                reg(w, 12),
                field(w, 16, 4),
                reg(w, 0)
            ),
            "SEL" => {
                write!(f, "sel{cond} ")?;
                Self::registers(f, w, [12, 16, 0])
            }
            "SXTAB16/SXTB16" | "SXTAB/SXTB" | "SXTAH/SXTH" | "UXTAB16/UXTB16" | "UXTAB/UXTB"
            | "UXTAH/UXTH" => Self::extend(f, w, cond),
            "PKHBT" | "PKHTB" => {
                write!(f, "pkh{}{cond} ", if bit(w, 6) { "tb" } else { "bt" })?;
                Self::registers(f, w, [12, 16, 0])?;
                Self::pack_shift(f, w)
            }
            "SSAT" | "USAT" => {
                let (name, bits) = if bit(w, 22) {
                    ("usat", field(w, 16, 5))
                } else {
                    ("ssat", field(w, 16, 5) + 1)
                };
                write!(f, "{name}{cond} {}, #{bits}, {}", reg(w, 12), reg(w, 0))?;
                Self::pack_shift(f, w)
            }
            "parallel add/sub" => Self::parallel(f, w, cond),
            "SMLAD/SMUAD" => Self::dual(f, w, cond, "smuad", "smlad", suffix(w, "x")),
            "SMLSD/SMUSD" => Self::dual(f, w, cond, "smusd", "smlsd", suffix(w, "x")),
            "SMLALD" | "SMLSLD" => {
                let name = if bit(w, 6) { "smlsld" } else { "smlald" };
                write!(f, "{name}{}{cond} ", suffix(w, "x"))?;
                Self::registers(f, w, [12, 16, 0, 8])
            }
            "SMMLA/SMMUL" => Self::dual(f, w, cond, "smmul", "smmla", suffix(w, "r")),
            "SMMLS" => {
                write!(f, "smmls{}{cond} ", suffix(w, "r"))?;
                Self::registers(f, w, [16, 0, 8, 12])
            }
            "USADA8/USAD8" => Self::dual(f, w, cond, "usad8", "usada8", ""),
            // A row without text here: the row test fails on it.
            _ => f.write_str("undefined"),
        }
    }
}

impl fmt::Display for Thumb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match lookup_thumb(self.opcode, self.level) {
            Some(row) => self.fmt_row(f, row),
            None => f.write_str("undefined"),
        }
    }
}

impl Thumb {
    pub(crate) fn fmt_row(self, f: &mut fmt::Formatter<'_>, row: &Row) -> fmt::Result {
        let w = u32::from(self.opcode);
        let name = match row.name {
            "BLX reg" => return write!(f, "blx {}", reg(w, 3)),
            "BLX suffix" => return write!(f, "blx.lo #{}", field(w, 0, 11)),
            "BKPT" => return write!(f, "bkpt #{}", field(w, 0, 8)),
            "SETEND" => {
                return write!(f, "setend {}", if bit(w, 3) { "be" } else { "le" });
            }
            "CPS" => {
                f.write_str(if bit(w, 4) { "cpsid " } else { "cpsie " })?;
                return masks(f, field(w, 0, 3));
            }
            "CPY" => "mov",
            "SXTH" => "sxth",
            "SXTB" => "sxtb",
            "UXTH" => "uxth",
            "UXTB" => "uxtb",
            "REV" => "rev",
            "REV16" => "rev16",
            "REVSH" => "revsh",
            _ => return f.write_str("undefined"),
        };
        write!(
            f,
            "{name} {}, {}",
            REGISTERS[field(w, 0, 3) as usize],
            REGISTERS[field(w, 3, 3) as usize]
        )
    }
}

#[cfg(test)]
mod tests;
