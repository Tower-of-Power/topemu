// SPDX-License-Identifier: MPL-2.0
//! The coprocessor port of the core (ADR-0072 §3).
//!
//! A coprocessor belongs to the machine: its registers are in the machine's state, behind
//! [`Bus::coprocessor`](crate::Bus::coprocessor). The core decodes, asks, and moves the
//! registers.
//!
//! # Behaviour
//!
//! 1. The fields of CDP, MCR and MRC are those of the architecture manual \[1]
//!    (official, confidence high).
//! 2. MRC with R15 as its register writes the four condition flags from bits 31:28 and
//!    nothing else \[1] (official, confidence high).
//! 3. A coprocessor that does not answer gives the undefined trap \[1] (official, confidence
//!    high). The trap costs what any undefined instruction costs here.
//! 4. Cycles of an answered instruction: `1S` for CDP, `1S + 1C` for MCR, `1S + 1I + 1C` for
//!    MRC, without busy-wait cycles. `C` is shown to the bus as an internal cycle. (From
//!    memory of the ARM7TDMI's cycle table, confidence medium. No machine uses it yet.)
//! 5. LDC and STC are undefined (ADR-0072 C3).
//!
//! # References
//!
//! 1. ARM Ltd, *ARM Architecture Reference Manual*, ARM DDI 0100I: sections A3.13 and A4.1
//!    (CDP, MCR, MRC).

/// A coprocessor instruction whose condition has passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CoprocessorCall {
    /// The instruction word.
    pub opcode: u32,
    /// What the core sends: the register of an MCR in the first place, both registers of an
    /// MCRR (`Rd`, then `Rn`), otherwise 0.
    pub sent: [u32; 2],
    /// Whether the core is in a privileged mode.
    pub privileged: bool,
}

impl CoprocessorCall {
    /// Number of the coprocessor, 0 to 15.
    #[must_use]
    pub const fn number(&self) -> u32 {
        (self.opcode >> 8) & 0xF
    }

    /// MCRR or MRRC: two registers and no `CRn`.
    #[must_use]
    pub const fn is_pair(&self) -> bool {
        (self.opcode >> 21) & 0x7F == 0b110_0010
    }

    /// MRC and MRRC: from the coprocessor to the core.
    #[must_use]
    pub const fn is_read(&self) -> bool {
        (self.is_pair() || self.opcode & (1 << 4) != 0) && self.opcode & (1 << 20) != 0
    }

    /// MCR and MCRR: from the core to the coprocessor.
    #[must_use]
    pub const fn is_write(&self) -> bool {
        (self.is_pair() || self.opcode & (1 << 4) != 0) && self.opcode & (1 << 20) == 0
    }

    /// The first operation: three bits for MCR and MRC, four for CDP, and the only one of
    /// MCRR and MRRC, four bits.
    #[must_use]
    pub const fn operation1(&self) -> u32 {
        if self.is_pair() {
            (self.opcode >> 4) & 0xF
        } else if self.opcode & (1 << 4) == 0 {
            (self.opcode >> 20) & 0xF
        } else {
            (self.opcode >> 21) & 7
        }
    }

    /// The second operation of CDP, MCR and MRC.
    #[must_use]
    pub const fn operation2(&self) -> u32 {
        (self.opcode >> 5) & 7
    }

    /// Coprocessor register `CRn`.
    #[must_use]
    pub const fn crn(&self) -> u32 {
        (self.opcode >> 16) & 0xF
    }

    /// Coprocessor register `CRm`.
    #[must_use]
    pub const fn crm(&self) -> u32 {
        self.opcode & 0xF
    }
}
