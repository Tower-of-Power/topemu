// SPDX-License-Identifier: MPL-2.0
//! Retained Atari 7800 memory evidence for debugger clients.

use alloc::{collections::BTreeMap, vec::Vec};

use super::A7800MemoryRegion;

/// A byte in physical storage, independent of the current bank latch.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct A7800MemoryAddress {
    pub region: A7800MemoryRegion,
    pub offset: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A7800MemoryAccess {
    CpuRead,
    CpuWrite,
    MariaRead { ordinal: u16, fetch: A7800FetchKind },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A7800FetchKind {
    Dll,
    Header,
    Map,
    Graphics,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A7800MemoryTransfer {
    pub at: u64,
    pub address: u16,
    pub value: u8,
    pub memory: Option<A7800MemoryAddress>,
    pub access: A7800MemoryAccess,
}

/// Retained rows and the number of records dropped from their capture.
pub struct A7800MemoryEvidence<T> {
    pub rows: Vec<T>,
    pub dropped: usize,
}

/// Independent use bits for a cartridge payload byte.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct A7800CdlFlags(u8);

impl A7800CdlFlags {
    pub const CPU_OPCODE: Self = Self(1);
    pub const CPU_OPERAND: Self = Self(2);
    pub const CPU_DATA: Self = Self(4);
    pub const MARIA_DLL: Self = Self(8);
    pub const MARIA_DL: Self = Self(16);
    pub const MARIA_MAP: Self = Self(32);
    pub const MARIA_GRAPHICS: Self = Self(64);

    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    pub const fn insert(&mut self, flags: Self) {
        self.0 |= flags.0;
    }
}

pub type A7800Cdl = BTreeMap<usize, A7800CdlFlags>;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct A7800ProfilePc {
    pub address: u16,
    pub memory: Option<A7800MemoryAddress>,
}

#[derive(Default)]
pub struct A7800ProfileRow {
    pub instructions: u64,
    pub ticks: u64,
}

/// User-local source for the captured Atari 7800 cartridge payload.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct A7800DisassemblyExport {
    pub source: alloc::string::String,
}
