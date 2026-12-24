// SPDX-License-Identifier: MPL-2.0
//! Instruction cost of the `PowerPC` 603, in processor clocks.
//!
//! The numbers are \[1] tables 6-1 to 6-6 (p. 6-21 to 6-28) with the two
//! differences of the plain 603 from \[1] tables C-5 and C-6 (p. C-19,
//! C-20): a store occupies its unit for two clocks, not one, and the
//! system register unit does not add or compare. `tlbsync` is \[3] table
//! 6-6, p. 6-28. Confidence: the manual, for accesses that hit the cache.
//!
//! The table gives the cost of one instruction in its own unit. It says
//! nothing about dispatch, completion or cache misses. The executor does not
//! use it: the machine places the parts of a step in time.
//!
//! Numbered notes:
//!
//! 1. The multiplies take from two clocks to the longest value listed. The
//!    manual does not give the rule that selects one (U-5015).
//! 2. A branch that is folded costs nothing \[1] table 6-1.
//! 3. `dcbst` and `dcbf` list the clocks of a hit and of a miss.

use crate::decode::{Insn, Op};
use crate::reg::spr;

/// Execution unit of an instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Branch,
    Integer,
    FloatingPoint,
    LoadStore,
    SystemRegister,
}

/// Cost of one instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cost {
    pub unit: Unit,
    /// Clocks until the result is ready, at least.
    pub latency: u8,
    /// The same, at most (notes 1 and 3).
    pub longest: u8,
    /// Clocks before the unit accepts another instruction, at least.
    pub interval: u8,
    /// One more clock for each word transferred.
    pub per_word: bool,
    /// More clocks, not a fixed number, while other instructions finish.
    pub serialises: bool,
}

impl Cost {
    const fn new(unit: Unit, latency: u8) -> Self {
        Self {
            unit,
            latency,
            longest: latency,
            interval: latency,
            per_word: false,
            serialises: false,
        }
    }

    const fn up_to(mut self, longest: u8) -> Self {
        self.longest = longest;
        self
    }

    const fn every(mut self, interval: u8) -> Self {
        self.interval = interval;
        self
    }

    const fn per_word(mut self) -> Self {
        self.per_word = true;
        self
    }

    const fn serialises(mut self) -> Self {
        self.serialises = true;
        self
    }
}

/// `mfspr`, `mftb` and `mtspr` by register number.
const fn special(number: u32, write: bool) -> Cost {
    let instruction_block = matches!(number, 528..=535);
    let data_block = matches!(number, 536..=543);
    let unit = Unit::SystemRegister;
    if write {
        match number {
            spr::TBL_WRITE | spr::TBU_WRITE => Cost::new(unit, 1),
            spr::XER => Cost::new(unit, 2).serialises(),
            _ if instruction_block => Cost::new(unit, 2).serialises(),
            _ => Cost::new(unit, 2),
        }
    } else if instruction_block || data_block {
        Cost::new(unit, 3).serialises()
    } else {
        Cost::new(unit, 1)
    }
}

/// The cost of `op`, decoded from `i`. `None` for what the 603 does not
/// execute.
#[must_use]
#[allow(clippy::too_many_lines, reason = "one arm per row of the manual")]
pub const fn cost(op: Op, i: Insn) -> Option<Cost> {
    use Op as O;
    use Unit::{Branch, FloatingPoint, Integer, LoadStore, SystemRegister};
    Some(match op {
        O::Illegal | O::Tlbia => return None,

        // Note 2.
        O::B | O::Bc | O::Bclr | O::Bcctr => Cost::new(Branch, 1),

        O::Sc | O::Rfi => Cost::new(SystemRegister, 3),
        O::Isync | O::Sync | O::Mcrxr => Cost::new(SystemRegister, 1).serialises(),
        O::Mtmsr | O::Mtsr | O::Mtsrin => Cost::new(SystemRegister, 2),
        O::Mfsr | O::Mfsrin => Cost::new(SystemRegister, 3).serialises(),
        O::Mfspr | O::Mftb => special(i.spr(), false),
        O::Mtspr => special(i.spr(), true),
        O::Mfmsr
        | O::Eieio
        | O::Mcrf
        | O::Crnor
        | O::Crandc
        | O::Crxor
        | O::Crnand
        | O::Crand
        | O::Creqv
        | O::Crorc
        | O::Cror
        | O::Mfcr
        | O::Mtcrf => Cost::new(SystemRegister, 1),

        // Note 1.
        O::Mulli => Cost::new(Integer, 2).up_to(3),
        O::Mulhw | O::Mullw => Cost::new(Integer, 2).up_to(5),
        O::Mulhwu => Cost::new(Integer, 2).up_to(6),
        O::Divw | O::Divwu => Cost::new(Integer, 37),
        O::Tw | O::Twi => Cost::new(Integer, 2),
        O::Subfic
        | O::Cmpli
        | O::Cmpi
        | O::Addic
        | O::AddicRc
        | O::Addi
        | O::Addis
        | O::Rlwimi
        | O::Rlwinm
        | O::Rlwnm
        | O::Ori
        | O::Oris
        | O::Xori
        | O::Xoris
        | O::AndiRc
        | O::AndisRc
        | O::Cmp
        | O::Cmpl
        | O::Subfc
        | O::Addc
        | O::Slw
        | O::Cntlzw
        | O::And
        | O::Subf
        | O::Andc
        | O::Neg
        | O::Nor
        | O::Subfe
        | O::Adde
        | O::Subfze
        | O::Addze
        | O::Subfme
        | O::Addme
        | O::Add
        | O::Eqv
        | O::Xor
        | O::Orc
        | O::Or
        | O::Nand
        | O::Srw
        | O::Sraw
        | O::Srawi
        | O::Extsh
        | O::Extsb => Cost::new(Integer, 1),

        O::Fdivs | O::Fres => Cost::new(FloatingPoint, 18),
        O::Fdiv => Cost::new(FloatingPoint, 33),
        O::Fmul | O::Fmadd | O::Fmsub | O::Fnmadd | O::Fnmsub => {
            Cost::new(FloatingPoint, 4).every(2)
        }
        O::Fadds
        | O::Fsubs
        | O::Fmuls
        | O::Fmadds
        | O::Fmsubs
        | O::Fnmadds
        | O::Fnmsubs
        | O::Fadd
        | O::Fsub
        | O::Fsel
        | O::Frsqrte
        | O::Fcmpu
        | O::Fcmpo
        | O::Frsp
        | O::Fctiw
        | O::Fctiwz
        | O::Fneg
        | O::Fmr
        | O::Fnabs
        | O::Fabs => Cost::new(FloatingPoint, 3).every(1),
        O::Mtfsb0 | O::Mtfsb1 | O::Mtfsfi | O::Mtfsf | O::Mcrfs | O::Mffs => {
            Cost::new(FloatingPoint, 3).every(1).serialises()
        }

        O::Lwz
        | O::Lwzu
        | O::Lwzx
        | O::Lwzux
        | O::Lbz
        | O::Lbzu
        | O::Lbzx
        | O::Lbzux
        | O::Lhz
        | O::Lhzu
        | O::Lhzx
        | O::Lhzux
        | O::Lha
        | O::Lhau
        | O::Lhax
        | O::Lhaux
        | O::Lwbrx
        | O::Lhbrx
        | O::Lwarx
        | O::Eciwx
        | O::Lfs
        | O::Lfsu
        | O::Lfsx
        | O::Lfsux
        | O::Lfd
        | O::Lfdu
        | O::Lfdx
        | O::Lfdux => Cost::new(LoadStore, 2).every(1),
        O::Stw
        | O::Stwu
        | O::Stwx
        | O::Stwux
        | O::Stb
        | O::Stbu
        | O::Stbx
        | O::Stbux
        | O::Sth
        | O::Sthu
        | O::Sthx
        | O::Sthux
        | O::Stwbrx
        | O::Sthbrx
        | O::Ecowx
        | O::Stfs
        | O::Stfsu
        | O::Stfsx
        | O::Stfsux
        | O::Stfd
        | O::Stfdu
        | O::Stfdx
        | O::Stfdux
        | O::Stfiwx
        | O::Dcbt
        | O::Dcbtst => Cost::new(LoadStore, 2),
        O::Stwcx => Cost::new(LoadStore, 8),
        O::Lmw | O::Lswi | O::Lswx => Cost::new(LoadStore, 2).per_word().serialises(),
        O::Stmw | O::Stswi | O::Stswx => Cost::new(LoadStore, 1).per_word().serialises(),
        // Note 3.
        O::Dcbst | O::Dcbf => Cost::new(LoadStore, 2).up_to(5).serialises(),
        O::Dcbi | O::Tlbld | O::Tlbsync => Cost::new(LoadStore, 2).serialises(),
        O::Tlbie | O::Icbi | O::Tlbli => Cost::new(LoadStore, 3).serialises(),
        O::Dcbz => Cost::new(LoadStore, 10).serialises(),
    })
}
