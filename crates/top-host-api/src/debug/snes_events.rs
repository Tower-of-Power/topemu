// SPDX-License-Identifier: MPL-2.0
//! Owned SNES line × dot event snapshots.

use alloc::vec::Vec;

use super::SourceId;
use crate::Time;

/// Retained completed fields, plus the open field.
pub const MAX_SNES_EVENT_FIELDS: usize = 2;
/// Retained observations per field. Additional observations count toward `lost`.
pub const MAX_SNES_FIELD_EVENTS: usize = 131_072;

/// The event filter groups.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesEventKind {
    PpuWrite,
    CpuIoWrite,
    ApuPort,
    Dma,
    Hdma,
    NmiAssert,
    NmiAck,
    IrqAssert,
    IrqAck,
    CounterLatch(SnesEventLatch),
}

/// Which input triggered a counter latch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesEventLatch {
    Slhv,
    Wrio,
    External,
}

/// The value and direction of an observed bus access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnesEventAccess {
    pub address: u32,
    pub value: u8,
    pub write: bool,
}

/// Navigation context captured at the edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesEventTarget {
    /// An S-CPU or S-SMP instruction. A hardware access may have no guest PC.
    Cpu { source: SourceId, pc: Option<u32> },
    /// A physical transfer engine and the channel's registers at the strobe.
    Dma {
        hdma: bool,
        channel: u8,
        registers: Option<[u8; 12]>,
    },
    /// Autonomous board work.
    Board,
}

impl SnesEventTarget {
    /// The debugger source and instruction address, when supplied by the event.
    #[must_use]
    pub const fn instruction(self) -> Option<(SourceId, u32)> {
        match self {
            Self::Cpu {
                source,
                pc: Some(pc),
            } => Some((source, pc)),
            _ => None,
        }
    }
}

/// One event in scheduler order. S-SMP events retain their resonator timestamp.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnesEvent {
    pub seq: u64,
    pub at: Time,
    pub line: u16,
    pub dot: u16,
    pub h_clock: u16,
    pub kind: SnesEventKind,
    pub access: Option<SnesEventAccess>,
    pub target: SnesEventTarget,
}

/// A single physical field. The interlaced even field has an extra line.
/// The PAL interlaced odd field has one long line that reaches dot 340.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnesEventField {
    pub index: u64,
    pub odd: bool,
    pub interlace: bool,
    pub lines: u16,
    pub dots: u16,
    pub complete: bool,
    pub events: Vec<SnesEvent>,
    pub lost: u64,
}

/// Owned capture history, ordered oldest to newest with the open field last.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnesEventsView {
    pub epoch: u64,
    pub cut: Time,
    pub fields: Vec<SnesEventField>,
}
