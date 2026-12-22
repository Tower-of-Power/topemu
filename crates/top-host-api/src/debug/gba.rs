// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance debugger data shared by host clients.

use alloc::vec::Vec;
use core::ops::RangeInclusive;

pub use top_bus::Size as GbaWatchWidth;

use crate::{AccessKind, AddressSpace, SourceId, Time};

pub const GBA_ARM: SourceId = SourceId(0x4742_4100);
pub const GBA_ARM_BUS: AddressSpace = AddressSpace(0x4742_4100);

/// Completed logical CPU transfers. Execute rules observe instruction dispatch
/// rather than speculative pipeline fetches.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbaWatch {
    pub addresses: RangeInclusive<u32>,
    pub kind: AccessKind,
    pub width: Option<GbaWatchWidth>,
    pub value: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbaSwiCall {
    pub at: Time,
    pub pc: u32,
    pub number: u8,
    pub args: [u32; 4],
    /// R0–R3 at the observed firmware return. Pending calls have no result.
    pub result: Option<[u32; 4]>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GbaSwiLog {
    pub calls: Vec<GbaSwiCall>,
    pub dropped: u64,
}

/// The GBA's instruction trace and coverage selection.
pub const GBA_ARM_MASK: super::TraceCpuMask = super::TraceCpuMask::from_bits(1 << 4);
/// GBA-only coverage tags, interpreted in the ARM bus space.
pub const GBA_CDL_ARM: super::CdlFlags = super::CdlFlags::from_bits(1 << 4);
pub const GBA_CDL_THUMB: super::CdlFlags = super::CdlFlags::from_bits(1 << 5);

/// Extra ARM bus cycles and buffered demand fetches, charged to one function.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GbaWaitCost {
    pub iwram_cycles: u64,
    pub ewram_cycles: u64,
    pub rom_cycles: u64,
    pub prefetch_hits: u64,
}
