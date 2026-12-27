// SPDX-License-Identifier: MPL-2.0
//! ARM1136 system control coprocessor, the part available to a user program.
//!
//! The machine holds [`Cp15`] and forwards [`Bus::coprocessor`](crate::Bus::coprocessor)
//! to [`Cp15::access`]. The core has already tested the condition. It handles register
//! writeback, instruction cost and the undefined vector on refusal. No guest write here
//! leaves state to save in `ARV6`. The unaligned access setting stays on the core.
//!
//! # Register map
//!
//! CP15 cache operations (c7), in normal execution outside Debug state. For a register
//! pair c7 is implicit. The operands are the end and start virtual addresses, in that order.
//!
//! | Transfer | Op1 | `CRm` | Op2 | Operation |
//! |----------|-----|-------|-----|-----------|
//! | MCR      | 0   | c5  | 4   | Flush prefetch buffer |
//! | MCR      | 0   | c10 | 4   | Data synchronization barrier |
//! | MCR      | 0   | c10 | 5   | Data memory barrier |
//! | MRC      | 0   | c12 | 4   | Block transfer status, bit 0 set while prefetch runs |
//! | MCR      | 0   | c12 | 5   | Stop range prefetch |
//! | MCRR     | 0   | c12 | —   | Clean data cache range |
//! | MCRR     | 1   | c12 | —   | Prefetch instruction range |
//! | MCRR     | 2   | c12 | —   | Prefetch data range |
//!
//! # Numbered quirks
//!
//! 1. These operations are available in both User and privileged modes. This file
//!    grants no additional access on a privileged call. In particular it never exposes
//!    c0 identification, c1 control, cache line maintenance, DMA or the performance
//!    counters. The c13 thread IDs require the later revision.
//! 2. Condition 1111 selects a different instruction space. CP15 has no MCR2, MRC2 or
//!    MCRR2. For unpredictable register selections (PC or a repeated pair register)
//!    this model refuses the call, following the reserved-field policy in `v6/exec.rs`.
//! 3. Auxiliary control bit RV disables the three range transfers. It resets clear.
//!    Status and stop have separate single-register encodings.
//! 4. ADR-0072 C5 models the writes as no-ops. Single-register source data should be
//!    zero and is ignored. There is no outstanding prefetch, so status always reads
//!    zero. This model performs no cache traffic, translation or pipeline refill.
//!    It cannot make a change to an already prefetched instruction visible.
//!
//! # Known unknowns
//!
//! U-5400 covers applet privilege, U-5401 the core revision and U-5406 the setting
//! of RV when an applet starts. The machine selects RV independently of c1.U (U-5404).
//!
//! # References
//!
//! - Arm, *ARM Architecture Reference Manual*, DDI 0100I, A4.1.33, B3.2.1 and
//!   B6 tables B6-6, B6-9 and B6-11 (official, high confidence).
//! - Arm, *ARM1136JF-S and ARM1136J-S Technical Reference Manual*, DDI 0211K,
//!   p. 1-57, tables 3-5, 3-46 and 3-47, §3.3.17 figures 3-35 and 3-36 and
//!   tables 3-69 to 3-72, 3-78 and 3-86 to 3-89 (official, high confidence).
//! - ADR-0072 §3 C2 and C5 (machine model). Port and retirement in
//!   `crates/top-arm/src/bus.rs:90-95`, `crates/top-arm/src/arm.rs:252-282`
//!   and `crates/top-arm/src/v6/exec.rs:407-428`.

use crate::CoprocessorCall;

/// The machine's user-visible ARM1136 register file. All guest operations complete
/// synchronously. Only the machine can change the auxiliary control setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Cp15 {
    /// Auxiliary control register c1, bit 5 (RV). Clear at reset.
    pub block_transfers_disabled: bool,
}

impl Cp15 {
    /// Answer a call from [`Bus::coprocessor`](crate::Bus::coprocessor).
    /// `None` lets the core take the undefined instruction exception.
    #[must_use]
    pub fn access(self, call: CoprocessorCall) -> Option<[u32; 2]> {
        let rd = (call.opcode >> 12) & 15;
        if call.number() != 15 || call.opcode >> 28 == 15 || rd == 15 {
            return None;
        }

        if call.is_pair() {
            // In MCRR the CRn field holds the second ARM register.
            let rn = call.crn();
            return (!self.block_transfers_disabled
                && call.is_write()
                && rn != 15
                && rn != rd
                && call.crm() == 12
                && call.operation1() <= 2)
                .then_some([0; 2]);
        }

        // Only MCR and MRC with Op1 = 0 and CRn = c7.
        if call.opcode & 0x0F00_0010 != 0x0E00_0010 || call.operation1() != 0 || call.crn() != 7 {
            return None;
        }
        let supported = if call.is_read() {
            // Block transfer status. No prefetch remains in progress.
            call.crm() == 12 && call.operation2() == 4
        } else {
            matches!(
                (call.crm(), call.operation2()),
                (5, 4) | (10, 4 | 5) | (12, 5)
            )
        };
        supported.then_some([0; 2])
    }
}

#[cfg(test)]
mod tests;
