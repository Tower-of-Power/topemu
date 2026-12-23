// SPDX-License-Identifier: MPL-2.0
//! Exception model of the `PowerPC` 603 (\[2] ch. 6, \[1] ch. 4).
//!
//! ```text
//! vector   exception                      SRR0 holds
//! 0x0100   system reset                   next instruction
//! 0x0200   machine check                  the instruction, if recoverable
//! 0x0300   DSI (data access)              the instruction
//! 0x0400   ISI (instruction access)       the instruction
//! 0x0500   external interrupt             next instruction
//! 0x0600   alignment                      the instruction
//! 0x0700   program                        the instruction
//! 0x0800   floating-point unavailable     the instruction
//! 0x0900   decrementer                    next instruction
//! 0x0C00   system call                    next instruction
//! 0x0D00   trace                          next instruction
//! 0x1000   instruction TLB miss (603)     the instruction
//! 0x1100   data TLB miss on load (603)    the instruction
//! 0x1200   data TLB miss on store (603)   the instruction
//! 0x1300   instruction breakpoint (603)   the instruction
//! 0x1400   system management (603)        next instruction
//! ```
//!
//! Entry (crate header, note 4): `SRR0` and `SRR1` are written, `MSR` keeps
//! only `ME`, `IP` and `ILE` (machine check also clears `ME`; a TLB miss
//! sets `TGPR`), `LE` takes the value of `ILE`, and execution continues at
//! the vector under the prefix chosen by `MSR[IP]`.

use crate::reg::{Registers, msr};

/// `SRR1` cause bits of the program exception (manual bits 11-14).
pub mod program {
    /// Enabled floating-point exception.
    pub const FLOATING_POINT: u32 = 0x0010_0000;
    /// Illegal instruction.
    pub const ILLEGAL: u32 = 0x0008_0000;
    /// Privileged instruction in user state.
    pub const PRIVILEGED: u32 = 0x0004_0000;
    /// Trap instruction.
    pub const TRAP: u32 = 0x0002_0000;
}

/// `DSISR` bits of the DSI exception.
pub mod dsisr {
    /// Translation not found (set by the software table search on the 603).
    pub const NOT_FOUND: u32 = 0x4000_0000;
    /// Access not permitted by the protection bits.
    pub const PROTECTION: u32 = 0x0800_0000;
    /// The access was a store.
    pub const STORE: u32 = 0x0200_0000;
}

/// `SRR1` bits of the ISI exception.
pub mod isi {
    /// Translation not found (set by the software table search on the 603).
    pub const NOT_FOUND: u32 = 0x4000_0000;
    /// Fetch from a no-execute or direct-store segment.
    pub const NO_EXECUTE: u32 = 0x1000_0000;
    /// Access not permitted by the protection bits.
    pub const PROTECTION: u32 = 0x0800_0000;
}

/// `SRR1` bits of the three TLB miss exceptions (manual bits 12-15; bits
/// 0-3 receive a copy of CR0) \[1] ch. 5 (manual, recalled).
pub mod tlb_miss {
    /// Protection key of the segment for the current privilege.
    pub const KEY: u32 = 0x0008_0000;
    /// Set for an instruction miss, clear for a data miss.
    pub const INSTRUCTION: u32 = 0x0004_0000;
    /// TLB way that `tlbld` / `tlbli` will replace.
    pub const WAY: u32 = 0x0002_0000;
    /// Set for a store, clear for a load.
    pub const STORE: u32 = 0x0001_0000;
    /// Field that receives CR0.
    pub const CR0: u32 = 0xF000_0000;
}

/// Why a program exception was raised.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProgramCause {
    FloatingPoint,
    Illegal,
    Privileged,
    Trap,
}

/// What the processor recorded for a TLB miss.
#[allow(
    clippy::struct_excessive_bools,
    reason = "four independent one-bit fields of SRR1"
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TlbMiss {
    /// Instruction fetch (`true`) or data access.
    pub instruction: bool,
    /// Data store. Always `false` for an instruction miss.
    pub store: bool,
    /// Segment protection key for the current privilege.
    pub key: bool,
    /// Way to replace.
    pub way: bool,
}

/// One exception with the cause data its handler reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Exception {
    SystemReset,
    MachineCheck,
    Dsi { dar: u32, dsisr: u32 },
    Isi { srr1: u32 },
    External,
    Alignment { dar: u32, dsisr: u32 },
    Program(ProgramCause),
    FpUnavailable,
    Decrementer,
    SystemCall,
    Trace,
    TlbMiss(TlbMiss),
    InstructionBreakpoint,
    SystemManagement,
}

impl Exception {
    /// Vector offset under the prefix.
    #[must_use]
    pub const fn vector(self) -> u32 {
        match self {
            Self::SystemReset => 0x0100,
            Self::MachineCheck => 0x0200,
            Self::Dsi { .. } => 0x0300,
            Self::Isi { .. } => 0x0400,
            Self::External => 0x0500,
            Self::Alignment { .. } => 0x0600,
            Self::Program(_) => 0x0700,
            Self::FpUnavailable => 0x0800,
            Self::Decrementer => 0x0900,
            Self::SystemCall => 0x0C00,
            Self::Trace => 0x0D00,
            Self::TlbMiss(miss) => {
                if miss.instruction {
                    0x1000
                } else if miss.store {
                    0x1200
                } else {
                    0x1100
                }
            }
            Self::InstructionBreakpoint => 0x1300,
            Self::SystemManagement => 0x1400,
        }
    }

    /// True when `SRR0` receives the address after the instruction that
    /// was executing or completed; false when it receives the address of
    /// the instruction that caused the exception.
    #[must_use]
    pub const fn resumes_after(self) -> bool {
        matches!(
            self,
            Self::SystemReset
                | Self::External
                | Self::Decrementer
                | Self::SystemCall
                | Self::Trace
                | Self::SystemManagement
        )
    }

    /// Cause bits placed in `SRR1` beside the saved `MSR` bits.
    #[must_use]
    pub const fn srr1_cause(self, cr: u32) -> u32 {
        match self {
            Self::Isi { srr1 } => srr1,
            Self::Program(ProgramCause::FloatingPoint) => program::FLOATING_POINT,
            Self::Program(ProgramCause::Illegal) => program::ILLEGAL,
            Self::Program(ProgramCause::Privileged) => program::PRIVILEGED,
            Self::Program(ProgramCause::Trap) => program::TRAP,
            Self::TlbMiss(miss) => {
                let mut bits = cr & tlb_miss::CR0;
                if miss.key {
                    bits |= tlb_miss::KEY;
                }
                if miss.instruction {
                    bits |= tlb_miss::INSTRUCTION;
                }
                if miss.way {
                    bits |= tlb_miss::WAY;
                }
                if miss.store {
                    bits |= tlb_miss::STORE;
                }
                bits
            }
            _ => 0,
        }
    }

    /// Take the exception: write `SRR0`, `SRR1`, `DAR` and `DSISR` as the
    /// kind requires, the new `MSR`, and the vector into `pc`.
    ///
    /// `resume` is the address `SRR0` receives; the caller chooses it with
    /// [`Self::resumes_after`]. A machine check while `MSR[ME]` is clear is
    /// a checkstop and must not reach this function.
    pub fn enter(self, reg: &mut Registers, resume: u32) {
        reg.srr0 = resume;
        reg.srr1 = (reg.msr & msr::SAVED) | self.srr1_cause(reg.cr);
        if let Self::Dsi { dar, dsisr } | Self::Alignment { dar, dsisr } = self {
            reg.dar = dar;
            reg.dsisr = dsisr;
        }
        let mut next = reg.msr & (msr::ME | msr::IP | msr::ILE);
        if next & msr::ILE != 0 {
            next |= msr::LE;
        }
        match self {
            Self::MachineCheck => next &= !msr::ME,
            Self::TlbMiss(_) => next |= msr::TGPR,
            _ => {}
        }
        reg.set_msr(next);
        let prefix = if next & msr::IP != 0 { 0xFFF0_0000 } else { 0 };
        reg.pc = prefix | self.vector();
    }
}
