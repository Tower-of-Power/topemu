// SPDX-License-Identifier: MPL-2.0
//! Channel F debugger snapshots. The 3850 has no address registers. A fetch
//! identifies a device and its PC0 before the device advances it.

use alloc::boxed::Box;
use core::ops::Range;

use crate::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, DebugError, Probe, Rule, RuleAction,
    RuleSelector, SourceId,
};

pub const CHANNELF_CPU: SourceId = SourceId(0);
pub const CHANNELF_BUS: AddressSpace = AddressSpace(0);
pub const CHANNELF_SCRATCH: AddressSpace = AddressSpace(1);
pub const CHANNELF_CELLS: AddressSpace = AddressSpace(2);
pub const CHANNELF_RAM: AddressSpace = AddressSpace(3);
pub const CHANNELF_PORTS: AddressSpace = AddressSpace(4);
pub const CHANNELF_ROMC: AddressSpace = AddressSpace(5);

/// A 3851 is identified by its 1 KiB page. Pages 0 and 1 are firmware.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChannelFDriver {
    Cpu,
    Psu(u8),
    Smi,
    Undriven,
    Conflict,
}

/// One copy of the distributed address registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChannelFDevice {
    pub device: ChannelFDriver,
    pub pc0: u16,
    pub pc1: u16,
    pub dc0: u16,
    /// Absent on the 3851.
    pub dc1: Option<u16>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChannelFProcessor {
    pub a: u8,
    pub isar: u8,
    pub w: u8,
    /// J, HU, HL, KU, KL, QU, QL occupy bytes 9 through 15.
    pub scratchpad: [u8; 64],
    /// The current instruction, if the fetch had one identifiable address.
    pub fetch: Option<(ChannelFDriver, u16)>,
    pub devices: Box<[ChannelFDevice]>,
}

impl ChannelFProcessor {
    #[must_use]
    pub fn divergent(&self) -> bool {
        self.devices
            .windows(2)
            .any(|pair| pair[0].pc0 != pair[1].pc0)
    }
}

/// A completed machine cycle, before any changes to its addressing registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChannelFCycle {
    pub end_phi: u64,
    pub length: u8,
    pub romc: u8,
    pub data: u8,
    pub driver: ChannelFDriver,
    /// The driving memory device's PC0, or a common PC0 when all agree.
    pub pc0: Option<u16>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChannelFTrace {
    pub recording: bool,
    /// Oldest first.
    pub cycles: Box<[ChannelFCycle]>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChannelFVideo {
    /// 128 × 64 raw two-bit cells, row-major, including palette cells.
    pub cells: Box<[u8]>,
    /// The same cells resolved by the video circuit.
    pub rgb: Box<[[u8; 3]]>,
    /// Bit 1 of columns 125 and 126 in that order, by row.
    pub palette: [[u8; 2]; 64],
    pub columns: Range<usize>,
    pub rows: Range<usize>,
    pub line: u16,
    pub row: u8,
    pub phi: u64,
    pub cycle_phi: u8,
    pub strobe: bool,
    pub pending: bool,
    /// Column, row and colour that the next retrace would sample.
    pub write: (usize, usize, u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChannelFPorts {
    /// Ports 0, 1, 4 and 5, in that order.
    pub latches: [u8; 4],
    pub reads: [u8; 4],
    pub gated: bool,
    /// Closed switches, before gating and inversion.
    pub buttons: u8,
    pub right: u8,
    pub left: u8,
    pub select: u8,
    pub level: bool,
    pub charge: u32,
    pub output: u16,
}

/// A post-cycle stop on a scratchpad or port write, or on a ROMC state.
/// The ROMC address is the state code and the value is the settled bus.
#[must_use]
pub fn channelf_watch(space: AddressSpace, address: u8) -> Rule {
    let at = u64::from(address);
    Rule {
        source: CHANNELF_CPU,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(space),
            addresses: at..=at,
            kind: if space == CHANNELF_ROMC {
                AccessKind::Read
            } else {
                AccessKind::Write
            },
            lanes: 0,
            phase: AccessPhase::Post,
            value: None,
            status: None,
            action: RuleAction::Stop,
        },
    }
}

pub trait ChannelFProbeExt: Probe {
    fn channelf_processor(&self) -> ChannelFProcessor;
    fn channelf_trace(&self) -> ChannelFTrace;
    fn channelf_video(&self) -> ChannelFVideo;
    fn channelf_ports(&self) -> ChannelFPorts;
    fn set_channelf_trace(&mut self, recording: bool);
    fn clear_channelf_trace(&mut self);
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ChannelFCommand {
    Record(bool),
    Clear,
}

impl ChannelFCommand {
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        false
    }

    /// # Errors
    /// These commands only change the session's trace buffer and always succeed.
    pub fn apply(self, probe: &mut dyn ChannelFProbeExt) -> Result<(), DebugError> {
        match self {
            Self::Record(on) => probe.set_channelf_trace(on),
            Self::Clear => probe.clear_channelf_trace(),
        }
        Ok(())
    }
}
