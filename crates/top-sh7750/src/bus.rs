// SPDX-License-Identifier: MPL-2.0
//! The memory system the SH-4 core drives, and the fault it can return.
//!
//! The core presents logical addresses. Translation, the caches, the store
//! queues and the on-chip register window sit behind [`Bus`], because an
//! access through any of them can end in an exception that the instruction
//! must not half complete. The core itself checks what does not depend on
//! them: alignment and the user mode address limit (see [`crate::mem`]).
//!
//! Values are numbers, not byte strings: the implementation applies the
//! endian the console straps. A fault returned here is local to this crate
//! until the shared bus interfaces can carry one (KERNEL-GAP G6 of the
//! Dreamcast plan).
use crate::exception::Exception;

/// An access that did not complete. The instruction leaves every register
/// as it was and the exception is raised with `address` in TEA.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Fault {
    /// One of the address error, TLB or initial page write exceptions.
    pub exception: Exception,
    /// The logical address of the access.
    pub address: u32,
}

/// Operand cache block operations that carry an address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CacheOp {
    /// OCBI: discard the block without writing it back.
    Invalidate,
    /// OCBP: write a dirty block back, then discard it.
    Purge,
    /// OCBWB: write a dirty block back and keep it.
    WriteBack,
}

/// Memory as the core sees it, by logical address.
#[allow(clippy::missing_errors_doc)] // One rule for all: see `Fault`.
pub trait Bus {
    /// Instruction fetch of one word.
    fn fetch(&mut self, address: u32) -> Result<u16, Fault>;
    fn read8(&mut self, address: u32) -> Result<u8, Fault>;
    fn read16(&mut self, address: u32) -> Result<u16, Fault>;
    fn read32(&mut self, address: u32) -> Result<u32, Fault>;
    fn write8(&mut self, address: u32, value: u8) -> Result<(), Fault>;
    fn write16(&mut self, address: u32, value: u16) -> Result<(), Fault>;
    fn write32(&mut self, address: u32, value: u32) -> Result<(), Fault>;
    /// PREF. In the store queue area this sends a queue to memory;
    /// elsewhere it has no result a program can read.
    fn prefetch(&mut self, address: u32) -> Result<(), Fault>;
    /// OCBI, OCBP and OCBWB.
    fn cache_block(&mut self, op: CacheOp, address: u32) -> Result<(), Fault>;
    /// LDTLB: PTEH, PTEL and PTEA go to the UTLB entry MMUCR.URC names.
    fn load_tlb(&mut self);
    /// The accesses that follow are made in privileged or in user mode. The
    /// core calls it only when the mode changes inside a step: RTE restores
    /// SR before its slot runs.
    fn set_privileged(&mut self, _privileged: bool) {}

    /// Quadword read of FMOV: the longword at `address` in the upper half
    /// (the even FPU register), the one at `address + 4` in the lower half.
    fn read64(&mut self, address: u32) -> Result<u64, Fault> {
        let high = self.read32(address)?;
        let low = self.read32(address.wrapping_add(4))?;
        Ok((u64::from(high) << 32) | u64::from(low))
    }

    /// Quadword write of FMOV, in the order of [`Bus::read64`].
    #[allow(clippy::cast_possible_truncation)]
    fn write64(&mut self, address: u32, value: u64) -> Result<(), Fault> {
        self.write32(address, (value >> 32) as u32)?;
        self.write32(address.wrapping_add(4), value as u32)
    }
}
