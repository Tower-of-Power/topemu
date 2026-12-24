// SPDX-License-Identifier: MPL-2.0
//! Floating-point unit: `FPSCR`, loads and stores, arithmetic (\[2] ch. 3
//! and 8). The arithmetic itself is `top_softfloat`, in integers.
//!
//! ```text
//! FPSCR bits (manual numbering, bit 0 most significant)
//! 0 FX | 1 FEX | 2 VX | 3 OX | 4 UX | 5 ZX | 6 XX
//! 7 VXSNAN | 8 VXISI | 9 VXIDI | 10 VXZDZ | 11 VXIMZ | 12 VXVC
//! 13 FR | 14 FI | 15-19 FPRF (15 C, 16-19 FPCC) | 21 VXSOFT
//! 22 VXSQRT | 23 VXCVI | 24 VE | 25 OE | 26 UE | 27 ZE | 28 XE | 29 NI
//! 30-31 RN
//! ```
//!
//! Numbered notes:
//!
//! 1. The registers always hold binary64. A single-precision instruction
//!    computes from the full operands and rounds once to binary32.
//! 2. An enabled invalid operation or division by zero leaves `frD` and
//!    `FPRF` unchanged. An enabled overflow or underflow delivers the
//!    result with a wrapped exponent.
//! 3. The program exception is taken when the instruction itself raises an
//!    enabled condition, or when an `FPSCR` move leaves `FEX` set, and
//!    `MSR[FE0]` or `MSR[FE1]` is set. All enabled modes are precise.
//!    An `MSR` write that enables a pending condition raises it too
//!    (`exception` header, note 1).
//! 4. The architecture leaves the upper half of `frD` undefined after
//!    `mffs`, `fctiw` and `fctiwz`, and `FPRF` after the last two. The
//!    half is `0xFFF8_0000`, as in the reference emulator \[7], and `FPRF`
//!    keeps its value (U-5011).
//! 5. While `FPSCR[NI]` is set a denormal result is replaced by a zero of
//!    the same sign \[1] p. 2-24. The status bits stay those of the denormal
//!    result, and denormal operands are used as they are (U-5012).
//! 6. `fres` and `frsqrte` deliver the rounded quotient, as the reference
//!    emulator does \[7]. That is inside the error the architecture allows,
//!    1/256 and 1/32 \[2] p. 8-79, 8-82, and is not what the 603 returns,
//!    whose tables are not published (U-5013). The special operands and the
//!    conditions raised follow \[2]; neither sets `XX`. `FR` and `FI` are
//!    undefined there and are cleared here.
//! 7. `lfs` and `stfs` move bits between the formats without rounding and
//!    without exceptions. `stfs` of a magnitude below 2^-149 is undefined;
//!    a signed zero is stored \[2] app. D.6, D.7.
//! 8. A floating-point load or store needs a word-aligned address. With
//!    page translation a double must not cross into the next page either
//!    \[1] p. 4-26, 4-28.
//! 9. The architecture leaves a single-precision instruction undefined when
//!    an operand does not fit binary32 \[2] p. 3-19. This core computes
//!    from the whole operands (note 1), as the reference emulator does. A
//!    later part shortens `frC` first \[6] (U-5014).

use top_softfloat::{Class, Env, F32, F64, Flags, Float, Rounding, ToInt};

use crate::bus::{Bus, Size};
use crate::decode::{Insn, Op};
use crate::exception::{Exception, Fault, ProgramCause, alignment};
use crate::exec::{Cpu, Flow};
use crate::mmu::bat_lookup;
use crate::reg::{cr, fpscr as bit, msr};

/// The conditions `top_softfloat` reports and their `FPSCR` bits.
const CONDITIONS: [(Flags, u32); 12] = [
    (Flags::OVERFLOW, bit::OX),
    (Flags::UNDERFLOW, bit::UX),
    (Flags::DIVIDE_BY_ZERO, bit::ZX),
    (Flags::INEXACT, bit::XX),
    (Flags::INVALID_SIGNALLING, bit::VXSNAN),
    (Flags::INVALID_INF_MINUS_INF, bit::VXISI),
    (Flags::INVALID_INF_OVER_INF, bit::VXIDI),
    (Flags::INVALID_ZERO_OVER_ZERO, bit::VXZDZ),
    (Flags::INVALID_INF_TIMES_ZERO, bit::VXIMZ),
    (Flags::INVALID_COMPARE, bit::VXVC),
    (Flags::INVALID_SQRT, bit::VXSQRT),
    (Flags::INVALID_INTEGER, bit::VXCVI),
];

fn conditions(flags: Flags) -> u32 {
    CONDITIONS
        .iter()
        .filter(|(flag, _)| flags.contains(*flag))
        .fold(0, |bits, (_, bit)| bits | bit)
}

/// The conditions of `raised` that `fpscr` enables, as enable bits: each
/// summary bit is 22 places above its enable bit.
const fn enabled(raised: u32, fpscr: u32) -> u32 {
    let invalid = if raised & bit::ANY_VX != 0 {
        bit::VX
    } else {
        0
    };
    ((raised | invalid) >> 22) & fpscr & bit::ENABLES
}

/// Upper half that `mffs` and the conversions to integer leave (note 4).
const UPPER_HALF: u64 = 0xFFF8_0000 << 32;

/// 1.0 in binary64.
const ONE: u64 = 0x3FF0_0000_0000_0000;

/// `FPSCR` with `VX` and `FEX` computed from the other bits and the
/// reserved bit clear.
pub(crate) const fn summarised(fpscr: u32) -> u32 {
    let fpscr = fpscr & bit::IMPLEMENTED;
    let vx = if fpscr & bit::ANY_VX != 0 { bit::VX } else { 0 };
    let fex = if enabled(fpscr & bit::EXCEPTIONS, fpscr) != 0 {
        bit::FEX
    } else {
        0
    };
    fpscr | vx | fex
}

/// `FPRF` code of a result.
fn result_class<F: Float>(x: F) -> u32 {
    let code = match (x.classify(), x.is_negative()) {
        (Class::Nan, _) => 0b10001,
        (Class::Infinity, true) => 0b01001,
        (Class::Normal, true) => 0b01000,
        (Class::Subnormal, true) => 0b11000,
        (Class::Zero, true) => 0b10010,
        (Class::Zero, false) => 0b00010,
        (Class::Subnormal, false) => 0b10100,
        (Class::Normal, false) => 0b00100,
        (Class::Infinity, false) => 0b00101,
    };
    code << 12
}

fn negate_number<F: Float>(x: F) -> F {
    if x.classify() == Class::Nan {
        x
    } else {
        x.negate()
    }
}

/// The register image of a single loaded from memory (note 7).
#[must_use]
pub fn widen_bits(single: u32) -> u64 {
    let x = F32(single);
    if x.classify() == Class::Nan {
        // The conversion of the library would make it quiet.
        let sign = u64::from(single >> 31) << 63;
        return sign | 0x7FF << 52 | u64::from(single & 0x007F_FFFF) << 29;
    }
    Env::new().convert::<F32, F64>(x).0.0
}

/// The memory image of a register stored as a single (note 7).
#[must_use]
pub const fn narrow_bits(double: u64) -> u32 {
    let exponent = (double >> 52) as u32 & 0x7FF;
    let sign = (double >> 32) as u32 & 0x8000_0000;
    if exponent > 896 || double << 1 == 0 {
        ((double >> 32) as u32 & 0xC000_0000) | ((double >> 29) as u32 & 0x3FFF_FFFF)
    } else if exponent >= 874 {
        let significand = 1 << 23 | (double >> 29) as u32 & 0x007F_FFFF;
        sign | significand >> (897 - exponent)
    } else {
        sign
    }
}

impl Cpu {
    /// Execute a floating-point instruction with `MSR[FP]` set, or its next
    /// part.
    #[allow(clippy::too_many_lines, reason = "one arm per instruction")]
    pub(crate) fn float<B: Bus>(&mut self, bus: &mut B, op: Op, i: Insn) -> Result<Flow, Fault> {
        use Op as O;
        let register = |field: usize| F64(self.reg.fpr[field]);
        let (a, b, c) = (register(i.a()), register(i.b()), register(i.c()));
        let env = self.float_env();
        match op {
            O::Lfs | O::Lfsu | O::Lfd | O::Lfdu | O::Lfsx | O::Lfsux | O::Lfdx | O::Lfdux => {
                let update = matches!(op, O::Lfsu | O::Lfdu | O::Lfsux | O::Lfdux);
                let indexed = matches!(op, O::Lfsx | O::Lfsux | O::Lfdx | O::Lfdux);
                let ea = self.float_address(i, indexed, update);
                let double = matches!(op, O::Lfd | O::Lfdu | O::Lfdx | O::Lfdux);
                let size = if double { Size::Double } else { Size::Word };
                let refused = alignment(i.0, ea);
                if self.misaligned_float(ea, size) {
                    return Err(refused.into());
                }
                let Some(value) = self
                    .load_wide(bus, ea, size)
                    .map_err(|fault| fault.or_direct_store(refused))?
                else {
                    return Ok(Flow::Continues);
                };
                self.reg.fpr[i.d()] = if double {
                    value
                } else {
                    widen_bits(value as u32)
                };
                if update {
                    self.reg.gpr[i.a()] = ea;
                }
            }
            O::Stfs
            | O::Stfsu
            | O::Stfd
            | O::Stfdu
            | O::Stfsx
            | O::Stfsux
            | O::Stfdx
            | O::Stfdux
            | O::Stfiwx => {
                let update = matches!(op, O::Stfsu | O::Stfdu | O::Stfsux | O::Stfdux);
                let indexed = matches!(op, O::Stfsx | O::Stfsux | O::Stfdx | O::Stfdux | O::Stfiwx);
                let ea = self.float_address(i, indexed, update);
                let value = self.reg.fpr[i.d()];
                let (size, value) = match op {
                    O::Stfd | O::Stfdu | O::Stfdx | O::Stfdux => (Size::Double, value),
                    O::Stfiwx => (Size::Word, value),
                    _ => (Size::Word, u64::from(narrow_bits(value))),
                };
                let refused = alignment(i.0, ea);
                if self.misaligned_float(ea, size) {
                    return Err(refused.into());
                }
                let done = self
                    .store_wide(bus, ea, size, value)
                    .map_err(|fault| fault.or_direct_store(refused))?;
                if !done {
                    return Ok(Flow::Continues);
                }
                if update {
                    self.reg.gpr[i.a()] = ea;
                }
            }

            O::Fadd => self.deliver::<F64>(i, env.add(a, b))?,
            O::Fadds => self.deliver::<F32>(i, env.add(a, b))?,
            O::Fsub => self.deliver::<F64>(i, env.sub(a, b))?,
            O::Fsubs => self.deliver::<F32>(i, env.sub(a, b))?,
            O::Fmul => self.deliver::<F64>(i, env.mul(a, c))?,
            O::Fmuls => self.deliver::<F32>(i, env.mul(a, c))?,
            O::Fdiv => self.deliver::<F64>(i, env.div(a, b))?,
            O::Fdivs => self.deliver::<F32>(i, env.div(a, b))?,
            O::Frsp => self.deliver::<F32>(i, env.convert(b))?,
            O::Fmadd | O::Fmsub | O::Fnmadd | O::Fnmsub => {
                self.fused::<F64>(
                    i,
                    matches!(op, O::Fmsub | O::Fnmsub),
                    matches!(op, O::Fnmadd | O::Fnmsub),
                )?;
            }
            O::Fmadds | O::Fmsubs | O::Fnmadds | O::Fnmsubs => {
                self.fused::<F32>(
                    i,
                    matches!(op, O::Fmsubs | O::Fnmsubs),
                    matches!(op, O::Fnmadds | O::Fnmsubs),
                )?;
            }
            O::Fres => self.estimate::<F32>(i, b, Flags::NONE)?,
            O::Frsqrte => {
                let (root, flags) = env.sqrt::<F64, F64>(b);
                self.estimate::<F64>(i, root, flags)?;
            }
            O::Fctiw | O::Fctiwz => {
                let env = if op == O::Fctiwz {
                    env.with_rounding(Rounding::Zero)
                } else {
                    env
                };
                let (value, flags) = env.to_signed(b, 32);
                let word = match value {
                    ToInt::Value(value) => value as u32,
                    ToInt::OutOfRange { negative: false } => 0x7FFF_FFFF,
                    ToInt::OutOfRange { negative: true } | ToInt::Nan => 0x8000_0000,
                };
                let raised = self.raise(flags);
                if raised & bit::VE == 0 {
                    self.reg.fpr[i.d()] = UPPER_HALF | u64::from(word);
                }
                self.finish(i, raised != 0)?;
            }
            O::Fcmpu | O::Fcmpo => {
                let (order, mut flags) = env.compare(a, b, op == O::Fcmpo);
                if self.reg.fpscr & bit::VE != 0 && flags.contains(Flags::INVALID_SIGNALLING) {
                    flags = Flags::INVALID_SIGNALLING;
                }
                let field = match order {
                    Some(core::cmp::Ordering::Less) => cr::LT,
                    Some(core::cmp::Ordering::Greater) => cr::GT,
                    Some(core::cmp::Ordering::Equal) => cr::EQ,
                    None => cr::SO,
                };
                self.reg.set_cr_field(i.crfd(), field);
                self.reg.fpscr = (self.reg.fpscr & !bit::FPCC) | field << 12;
                let raised = self.raise_conditions(conditions(flags));
                self.trap_float(raised != 0)?;
            }

            // These read and write bits; they do not touch FPSCR.
            O::Fmr | O::Fneg | O::Fabs | O::Fnabs | O::Fsel => {
                const SIGN: u64 = 1 << 63;
                self.reg.fpr[i.d()] = match op {
                    O::Fmr => b.0,
                    O::Fneg => b.0 ^ SIGN,
                    O::Fabs => b.0 & !SIGN,
                    O::Fnabs => b.0 | SIGN,
                    _ => {
                        let number = a.classify() != Class::Nan;
                        let at_least_zero = !a.is_negative() || a.classify() == Class::Zero;
                        if number && at_least_zero { c.0 } else { b.0 }
                    }
                };
                self.finish(i, false)?;
            }

            O::Mffs => {
                self.reg.fpr[i.d()] = UPPER_HALF | u64::from(self.reg.fpscr);
                self.finish(i, false)?;
            }
            O::Mcrfs => {
                let shift = 28 - 4 * i.crfs();
                self.reg
                    .set_cr_field(i.crfd(), (self.reg.fpscr >> shift) & 0xF);
                self.reg.fpscr &= !((0xF << shift) & (bit::FX | bit::EXCEPTIONS));
                self.summarise();
            }
            O::Mtfsf | O::Mtfsfi | O::Mtfsb0 | O::Mtfsb1 => {
                match op {
                    O::Mtfsf => {
                        let mask = (0..8)
                            .filter(|field| i.fm() & (0x80 >> field) != 0)
                            .fold(0, |mask, field| mask | 0xF000_0000_u32 >> (4 * field));
                        self.write_fpscr(mask, b.0 as u32);
                    }
                    O::Mtfsfi => {
                        let shift = 28 - 4 * i.crfd();
                        self.write_fpscr(0xF << shift, (i.b() as u32 >> 1) << shift);
                    }
                    O::Mtfsb0 => self.write_fpscr(0x8000_0000 >> i.d(), 0),
                    _ => {
                        let set = 0x8000_0000 >> i.d();
                        if set & bit::EXCEPTIONS & !self.reg.fpscr != 0 {
                            self.reg.fpscr |= bit::FX;
                        }
                        self.write_fpscr(set, set);
                    }
                }
                self.finish(i, self.reg.fpscr & bit::FEX != 0)?;
            }
            _ => return Ok(Flow::Unimplemented),
        }
        Ok(Flow::Next)
    }

    const fn float_env(&self) -> Env {
        let mut env = Env::new();
        env.rounding = match self.reg.fpscr & bit::RN {
            0 => Rounding::Nearest,
            1 => Rounding::Zero,
            2 => Rounding::Up,
            _ => Rounding::Down,
        };
        env.wrap_overflow = self.reg.fpscr & bit::OE != 0;
        env.wrap_underflow = self.reg.fpscr & bit::UE != 0;
        env
    }

    fn float_address(&self, i: Insn, indexed: bool, update: bool) -> u32 {
        let base = if update {
            self.reg.gpr[i.a()]
        } else {
            self.base(i)
        };
        base.wrapping_add(if indexed {
            self.reg.gpr[i.b()]
        } else {
            i.simm()
        })
    }

    /// Note 8.
    fn misaligned_float(&self, ea: u32, size: Size) -> bool {
        ea & 3 != 0
            || (size == Size::Double
                && ea & 0xFFF == 0xFFC
                && self.reg.msr & msr::DR != 0
                && bat_lookup(&self.reg.dbat, ea, self.reg.supervisor()).is_none())
    }

    /// `±(frA * frC ± frB)`. The final sign change does not apply to NaNs.
    fn fused<D: Float>(&mut self, i: Insn, subtract: bool, negate: bool) -> Result<(), Exception> {
        let register = |field: usize| F64(self.reg.fpr[field]);
        let (a, b, c) = (register(i.a()), register(i.b()), register(i.c()));
        let addend = if subtract { negate_number(b) } else { b };
        let (value, flags): (D, _) = self.float_env().mul_add(a, c, addend);
        self.deliver(
            i,
            (if negate { negate_number(value) } else { value }, flags),
        )
    }

    /// `1 / divisor` as an estimate (note 6), after an operation that
    /// reported `before`.
    fn estimate<D: Float>(
        &mut self,
        i: Insn,
        divisor: F64,
        before: Flags,
    ) -> Result<(), Exception> {
        const REPORTED: Flags = Flags::OVERFLOW
            .union(Flags::UNDERFLOW)
            .union(Flags::DIVIDE_BY_ZERO)
            .union(Flags::INVALID_SIGNALLING)
            .union(Flags::INVALID_SQRT);
        let (value, flags) = self.float_env().div::<F64, D>(F64(ONE), divisor);
        self.deliver(i, (value, before.union(flags).intersection(REPORTED)))
    }

    /// Write an arithmetic result with its status (note 2).
    fn deliver<D: Float>(&mut self, i: Insn, (value, flags): (D, Flags)) -> Result<(), Exception> {
        let raised = self.raise(flags);
        let value = if self.reg.fpscr & bit::NI != 0 && value.classify() == Class::Subnormal {
            // Note 5.
            D::from_raw(u64::from(value.is_negative()) << (D::FRACTION + D::EXPONENT))
        } else {
            value
        };
        if raised & (bit::VE | bit::ZE) == 0 {
            self.reg.fpr[i.d()] = Env::new().convert::<D, F64>(value).0.0;
            self.reg.fpscr = (self.reg.fpscr & !bit::FPRF) | result_class(value);
        }
        self.finish(i, raised != 0)
    }

    /// Record the status of a rounded operation. Returns the enable bits of
    /// the conditions that are enabled.
    fn raise(&mut self, flags: Flags) -> u32 {
        self.reg.fpscr &= !(bit::FR | bit::FI);
        if flags.contains(Flags::INEXACT) {
            self.reg.fpscr |= bit::FI;
        }
        if flags.contains(Flags::ROUNDED_UP) {
            self.reg.fpscr |= bit::FR;
        }
        self.raise_conditions(conditions(flags))
    }

    fn raise_conditions(&mut self, raised: u32) -> u32 {
        if raised & !self.reg.fpscr != 0 {
            self.reg.fpscr |= bit::FX;
        }
        self.reg.fpscr |= raised;
        self.summarise();
        enabled(raised, self.reg.fpscr)
    }

    /// Replace the bits of `mask`, except the two summaries.
    fn write_fpscr(&mut self, mask: u32, value: u32) {
        let mask = mask & bit::IMPLEMENTED;
        self.reg.fpscr = (self.reg.fpscr & !mask) | (value & mask);
        self.summarise();
    }

    fn summarise(&mut self) {
        self.reg.fpscr = summarised(self.reg.fpscr);
    }

    /// Record form, then the exception.
    fn finish(&mut self, i: Insn, trap: bool) -> Result<(), Exception> {
        if i.rc() {
            self.reg.set_cr_field(1, self.reg.fpscr >> 28);
        }
        self.trap_float(trap)
    }

    const fn trap_float(&self, trap: bool) -> Result<(), Exception> {
        if trap && self.reg.msr & (msr::FE0 | msr::FE1) != 0 {
            Err(Exception::Program(ProgramCause::FloatingPoint))
        } else {
            Ok(())
        }
    }
}
