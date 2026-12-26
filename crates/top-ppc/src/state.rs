// SPDX-License-Identifier: MPL-2.0
//! Savestate of the processor between two parts of an instruction: the
//! registers, both TLBs, the interrupt requests and the open instruction
//! ([`Transfer`]). Version 1 had no open instruction. Version 3 saves both
//! the `SRESET` level and the pending edge so a held input cannot fire twice.
//!
//! [`Stateful::validate`] refuses what no sequence of instructions leaves
//! behind, so that a damaged file cannot put the core in a state its own
//! rules exclude.

use top_state::{MemBlock, Pod, StateError, Stateful};

use crate::exec::{Cpu, Lines, RESERVATION, Transfer};
use crate::fpu::summarised;
use crate::mmu::{SR_VSID, Tlb};
use crate::reg::{EAR_IMPLEMENTED, Registers, msr, xer};

/// Everything saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct CpuState {
    /// Lower half of the version register: the part this state belongs to.
    #[id(1)]
    pub revision: u16,
    #[id(2)]
    pub reg: Registers,
    #[id(3)]
    pub itlb: Tlb,
    #[id(4)]
    pub dtlb: Tlb,
    #[id(5)]
    pub lines: Lines,
    #[id(6)]
    pub transfer: Transfer,
}

fn reachable(tlb: &Tlb) -> bool {
    tlb.entry
        .iter()
        .flatten()
        .all(|entry| entry.vsid & !SR_VSID == 0 && entry.page & !0x0FFF_F000 == 0)
}

impl Cpu {
    /// Everything saved, as it is now.
    #[must_use]
    pub const fn state(&self) -> CpuState {
        CpuState {
            revision: self.revision,
            reg: self.reg,
            itlb: self.itlb,
            dtlb: self.dtlb,
            lines: self.lines,
            transfer: self.transfer,
        }
    }
}

impl Stateful for Cpu {
    type Scalars = CpuState;
    /// The revision of the part.
    type Config = u16;
    const CHUNK: [u8; 4] = *b"P603";
    const VERSION: u16 = 3;

    fn config(&self) -> &u16 {
        &self.revision
    }

    fn save_scalars(&self, out: &mut CpuState) {
        *out = self.state();
    }

    fn load_scalars(&mut self, src: &CpuState) {
        self.reg = src.reg;
        self.itlb = src.itlb;
        self.dtlb = src.dtlb;
        self.lines = src.lines;
        self.transfer = src.transfer;
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}

    fn validate(s: &CpuState, revision: &u16) -> Result<(), StateError> {
        if s.revision != *revision {
            return Err(StateError::Identity);
        }
        let r = &s.reg;
        if r.pc & 3 != 0
            || r.msr & !msr::IMPLEMENTED != 0
            || r.xer & !xer::IMPLEMENTED != 0
            || r.ear & !EAR_IMPLEMENTED != 0
            || r.reserve_address % RESERVATION != 0
            || r.fpscr != summarised(r.fpscr)
            || !reachable(&s.itlb)
            || !reachable(&s.dtlb)
            || !s.transfer.reachable(r.xer)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}
