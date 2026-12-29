// SPDX-License-Identifier: MPL-2.0
//! Canonical block cache key (ADR-0095 §3.1).
//!
//! A [`BlockKey`] uniquely identifies a compiled or pre-decoded block by its
//! guest program counter, packed processor execution/FPU mode bits, address
//! space identifier (`asid`), and monotonic code/TLB invalidation epoch.
//!
//! # References
//!
//! - `docs/adr/0095-foundation-b-block-execution-and-lockstep.md` §3.1

/// Canonical lookup key for a decoded or compiled guest basic block.
///
/// Processors pack every architectural mode bit that alters instruction
/// decoding, legality, register banking, or FPU operand width into `mode`
/// (for example SH-4 `SR.MD`, `SR.FD`, `FPSCR.PR`, `FPSCR.SZ`, `FPSCR.FR`,
/// and `MMUCR.AT`; or ARM Thumb/privilege/endian bits).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct BlockKey {
    /// Guest instruction address (virtual when MMU is active, physical otherwise).
    pub pc: u64,
    /// Processor-packed execution, privilege, ISA, and FPU mode bits.
    pub mode: u32,
    /// Address-space identifier (`0` when MMU is off, physical, or shared page).
    pub asid: u16,
    /// Monotonic invalidation epoch captured when the block was constructed.
    pub page_epoch: u32,
}

impl BlockKey {
    /// Builds a block key with all architectural context fields explicit.
    #[must_use]
    pub const fn new(pc: u64, mode: u32, asid: u16, page_epoch: u32) -> Self {
        Self {
            pc,
            mode,
            asid,
            page_epoch,
        }
    }

    /// Builds a block key for physical or MMU-disabled execution (`asid = 0`).
    #[must_use]
    pub const fn physical(pc: u64, mode: u32, page_epoch: u32) -> Self {
        Self::new(pc, mode, 0, page_epoch)
    }

    /// Returns a copy of this key with an updated invalidation epoch.
    #[must_use]
    pub const fn with_page_epoch(self, page_epoch: u32) -> Self {
        Self { page_epoch, ..self }
    }

    /// Returns whether the execution context (`pc`, `mode`, `asid`) matches
    /// regardless of `page_epoch`.
    #[must_use]
    pub const fn matches_context(self, pc: u64, mode: u32, asid: u16) -> bool {
        self.pc == pc && self.mode == mode && self.asid == asid
    }

    /// Returns the code-page index for `self.pc` under a power-of-two page
    /// size (`1 << page_shift`).
    #[must_use]
    pub const fn page_index(self, page_shift: u8) -> u64 {
        self.pc >> page_shift
    }
}

#[cfg(test)]
mod tests {
    use super::BlockKey;

    #[test]
    fn key_context_and_page_index() {
        let key = BlockKey::new(0x8C01_2340, 0x0003, 7, 11);
        assert!(key.matches_context(0x8C01_2340, 0x0003, 7));
        assert!(!key.matches_context(0x8C01_2340, 0x0001, 7));
        assert!(!key.matches_context(0x8C01_2340, 0x0003, 8));
        assert_eq!(key.page_index(12), 0x0008_C012);
        assert_eq!(key.with_page_epoch(42).page_epoch, 42);
        assert_eq!(BlockKey::physical(0x1000, 1, 2).asid, 0);
    }
}
