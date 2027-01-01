// SPDX-License-Identifier: MPL-2.0
//! Canonical, board-independent CPU state.

use crate::{BEHAVIOUR_REV, RESET_VECTOR, cop0, icache::ICache};
use top_state::{StateError, pod_struct};

/// A value on its way to a register: visible one instruction after the
/// load that produced it (specification note 3).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Load {
    pub(crate) reg: u8,
    pub(crate) value: u32,
}

impl Load {
    /// A load of `value` into general register `reg`.
    #[must_use]
    #[inline]
    pub const fn new(reg: u8, value: u32) -> Self {
        Self {
            reg: reg & 31,
            value,
        }
    }

    /// The destination register.
    #[must_use]
    pub const fn register(self) -> u8 {
        self.reg
    }

    /// The value in flight.
    #[must_use]
    pub const fn value(self) -> u32 {
        self.value
    }
}

/// Canonical scalar state for board snapshots. Its `top_state::Pod`
/// encoding carries no domain, machine timestamp or board memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Snapshot {
    pub(crate) revision: u16,
    pub(crate) gpr: [u32; 32],
    pub(crate) hi: u32,
    pub(crate) lo: u32,
    /// Address of the next instruction to execute.
    pub(crate) pc: u32,
    /// Address of the instruction after that one.
    pub(crate) next_pc: u32,
    /// The next instruction is the delay slot of a jump or branch.
    pub(crate) slot: bool,
    /// That jump or branch was taken.
    pub(crate) slot_taken: bool,
    pub(crate) load: Option<Load>,
    pub(crate) sr: u32,
    /// Stored `CAUSE` bits; the external line is `irq_line`.
    pub(crate) cause: u32,
    pub(crate) epc: u32,
    pub(crate) badvaddr: u32,
    pub(crate) bpc: u32,
    pub(crate) bda: u32,
    pub(crate) tar: u32,
    pub(crate) dcic: u32,
    pub(crate) bdam: u32,
    pub(crate) bpcm: u32,
    pub(crate) irq_line: bool,
    /// Cycles until the multiply and divide unit is free (note 6).
    pub(crate) muldiv_left: u32,
    /// The cache control word.
    pub(crate) bcc: u32,
    pub(crate) cache: ICache,
}

impl Snapshot {
    /// State after reset: kernel mode, interrupts off, vectors in ROM. The
    /// general registers start at zero for determinism; the hardware leaves
    /// them undefined.
    pub const RESET: Self = Self {
        revision: BEHAVIOUR_REV,
        gpr: [0; 32],
        hi: 0,
        lo: 0,
        pc: RESET_VECTOR,
        next_pc: RESET_VECTOR.wrapping_add(4),
        slot: false,
        slot_taken: false,
        load: None,
        sr: cop0::SR_BEV,
        cause: 0,
        epc: 0,
        badvaddr: 0,
        bpc: 0,
        bda: 0,
        tar: 0,
        dcic: 0,
        bdam: 0,
        bpcm: 0,
        irq_line: false,
        muldiv_left: 0,
        bcc: 0,
        cache: ICache::EMPTY,
    };

    /// Checks the invariants that execution relies on.
    ///
    /// # Errors
    /// Rejects another behaviour revision, a non-zero register 0, stored
    /// bits outside the writable fields, and a multiply countdown longer
    /// than a divide.
    pub fn validate(&self) -> Result<(), StateError> {
        let consistent = self.revision == BEHAVIOUR_REV
            && self.gpr[0] == 0
            && self.sr & !cop0::SR_DEFINED == 0
            && self.muldiv_left <= crate::cpu::DIVIDE_CYCLES;
        if consistent {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

impl Default for Snapshot {
    fn default() -> Self {
        Self::RESET
    }
}

pod_struct!(Load { 1 => reg: u8 => 0..32, 2 => value: u32 });
pod_struct!(Snapshot {
    1 => revision: u16, 2 => gpr: [u32; 32], 3 => hi: u32, 4 => lo: u32, 5 => pc: u32,
    6 => next_pc: u32, 7 => slot: bool, 8 => slot_taken: bool, 9 => load: Option<Load>,
    10 => sr: u32, 11 => cause: u32, 12 => epc: u32, 13 => badvaddr: u32, 14 => bpc: u32,
    15 => bda: u32, 16 => tar: u32, 17 => dcic: u32, 18 => bdam: u32, 19 => bpcm: u32,
    20 => irq_line: bool, 21 => muldiv_left: u32, 22 => bcc: u32, 23 => cache: ICache,
});
