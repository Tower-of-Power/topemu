// SPDX-License-Identifier: MPL-2.0
//! Generated MC68000 micro-program data. See the chip's micro-program README.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod file;
mod group0;
mod selectors;
mod tables;
pub use group0::{FaultDivergence, address_error_divergence};
use group0::{FaultPath, FaultPc, FaultSr};

pub use tables::{
    Act, COUNTERS, Cond, DECODE, EDGE_LIST, ENTRIES, EXCEPTIONS, Kind, LOOPS, MICRO_OPS, NODE_EDGES,
};

/// One cycle or internal phase. Its control-flow and fault edges live in `NODE_EDGES`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct Uop {
    pub kind: Kind,
    pub flags: UopFlags,
    pub act: Act,
}

const _: () = assert!(core::mem::size_of::<Uop>() == 4);

/// Prefetch and sample enables from ADR-0004 §3.2.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(transparent)]
pub struct UopFlags(pub u8);

impl UopFlags {
    pub const POLL: u8 = 1;
    pub const ADDR_AU: u8 = 2;
    pub const ADDR_T: u8 = 4;
    pub const SHIFT: u8 = 8;
    pub const LOAD_IRC: u8 = 16;
    pub const ADV: u8 = 32;
    pub const INL: u8 = 64;
    pub const LOAD_IRD: u8 = 128;

    #[must_use]
    pub const fn contains(self, flag: u8) -> bool {
        self.0 & flag == flag
    }
}

/// Nominal transfer shape. Byte strobes select UDS on even addresses and LDS
/// on odd addresses. IACK uses both and returns its vector on D7–D0.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BusShape {
    pub direction: Direction,
    pub size: TransferSize,
    pub strobes: Strobes,
    pub function: FunctionCode,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    Read,
    Write,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransferSize {
    Byte,
    Word,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Strobes {
    ByAddress,
    Both,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FunctionCode {
    CurrentProgram,
    CurrentData,
    SupervisorProgram,
    SupervisorData,
    Cpu,
}

impl Kind {
    /// Elapsed clocks at zero wait. IACK's VPA duration comes from the bus.
    #[must_use]
    pub const fn clocks(self) -> u16 {
        if self.bus().is_some() { 4 } else { 2 }
    }

    #[must_use]
    pub const fn bus(self) -> Option<BusShape> {
        use Direction::{Read, Write};
        use FunctionCode::{Cpu, CurrentData, CurrentProgram, SupervisorData, SupervisorProgram};
        use Strobes::{Both, ByAddress};
        let (direction, strobes, function) = match self {
            Self::Idle | Self::Pin | Self::RmwIdle | Self::StopEnter => {
                return None;
            }
            Self::Fetch | Self::ProgramWord | Self::ProgramHigh | Self::ProgramLow => {
                (Read, Both, CurrentProgram)
            }
            Self::ProgramByte => (Read, ByAddress, CurrentProgram),
            Self::SupervisorFetch | Self::ResetVector => (Read, Both, SupervisorProgram),
            Self::SupervisorReadWord | Self::VectorHigh | Self::VectorLow => {
                (Read, Both, SupervisorData)
            }
            Self::FramePcLow
            | Self::FramePcHigh
            | Self::FrameSr
            | Self::FrameIr
            | Self::FrameAddrLow
            | Self::FrameAddrHigh
            | Self::FrameSsw => (Write, Both, SupervisorData),
            Self::ReadByte | Self::RmwRead => (Read, ByAddress, CurrentData),
            Self::ReadWord | Self::ReadHigh | Self::ReadLow => (Read, Both, CurrentData),
            Self::WriteByte | Self::RmwWrite => (Write, ByAddress, CurrentData),
            Self::WriteWord | Self::WriteHigh | Self::WriteLow => (Write, Both, CurrentData),
            Self::Iack => (Read, Both, Cpu),
        };
        let size = match self {
            Kind::ReadByte
            | Kind::WriteByte
            | Kind::ProgramByte
            | Kind::RmwRead
            | Kind::RmwWrite => TransferSize::Byte,
            Kind::Idle
            | Kind::Pin
            | Kind::StopEnter
            | Kind::Fetch
            | Kind::SupervisorFetch
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::WriteWord
            | Kind::WriteHigh
            | Kind::WriteLow
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwIdle => TransferSize::Word,
        };
        Some(BusShape {
            direction,
            size,
            strobes,
            function,
        })
    }
}

// tablegen: selector
#[derive(Clone, Copy, Debug)]
pub enum Exit {
    /// Reached the next address/execute segment of this form.
    Segment,
    /// Run the instruction-boundary check, including trace before interrupt.
    Boundary,
    /// Run the STOP boundary check, then enter the stopped sampling grid.
    Stop,
    /// Double-fault halt. Only external reset can leave it.
    Halt,
}

// tablegen: selector
#[derive(Clone, Copy, Debug)]
pub enum Target {
    Pc(u16),
    Exit(Exit),
}

#[derive(Clone, Copy, Debug)]
pub struct Edge {
    pub cond: Cond,
    pub target: Target,
}

/// Fault edges are independent of the action's success condition.
// tablegen: selector
#[derive(Clone, Copy, Debug)]
pub enum Fault {
    None,
    Bus,
    AddressOrBus,
    DoubleBus,
    DoubleAddressOrBus,
    /// IACK BERR selects vector 24 and follows its success edge.
    Spurious,
}

#[derive(Clone, Copy, Debug)]
pub struct NodeEdges {
    pub success: Span,
    pub fault: Fault,
}

/// A contiguous range in a generated table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Span {
    pub start: u16,
    pub len: u16,
}

impl Span {
    #[must_use]
    pub const fn pc(self, step: u16) -> Option<u16> {
        if step < self.len {
            self.start.checked_add(step)
        } else {
            None
        }
    }

    #[must_use]
    pub const fn step(self, pc: u16) -> Option<u16> {
        match pc.checked_sub(self.start) {
            Some(step) if step < self.len => Some(step),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Segment {
    Source,
    Destination,
    Execute,
}

// tablegen: data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Size {
    Unsized,
    Byte,
    Word,
    Long,
}

// tablegen: data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Dn,
    An,
    Indirect,
    Postincrement,
    Predecrement,
    Displacement,
    Index,
    AbsoluteWord,
    AbsoluteLong,
    PcDisplacement,
    PcIndex,
    Immediate,
}

#[derive(Clone, Copy, Debug)]
pub struct Entry {
    /// Stable continuation identity. The decode entry index is derived.
    pub id: u16,
    pub continuation: u64,
    /// Source EA, destination EA and execute ranges in `MICRO_OPS`.
    pub segments: [Span; 3],
    /// Execute entry choices in `EDGE_LIST`. EA segments start at step zero.
    pub execute: Span,
    pub select: Option<Act>,
    pub privileged: bool,
    pub size: Size,
    pub ea: Option<Mode>,
    pub dst: Option<Mode>,
}

impl Entry {
    /// Address of a saved continuation within this form.
    #[must_use]
    pub const fn pc(&self, segment: Segment, step: u16) -> Option<u16> {
        self.segments[segment as usize].pc(step)
    }

    /// The local step of a PC, interpreted in this caller's form and segment.
    #[must_use]
    pub const fn step(&self, segment: Segment, pc: u16) -> Option<u16> {
        self.segments[segment as usize].step(pc)
    }
}

/// Recover the form of a continuation by its stable id.
#[must_use]
pub fn form(id: u16) -> Option<&'static Entry> {
    let index = ENTRIES.binary_search_by_key(&id, |entry| entry.id).ok()?;
    ENTRIES.get(index)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Loop {
    pub body: Span,
    pub counter: u8,
    pub min: u8,
    pub max: u8,
    /// Iterations already paid before entering this loop, if any.
    pub subtract: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExceptionEntries {
    pub address_error: u16,
    pub bus_error: u16,
    pub chk_negative: u16,
    pub chk_upper: u16,
    pub divide_zero: u16,
    pub halt: u16,
    pub illegal: u16,
    pub interrupt: u16,
    pub line_a: u16,
    pub line_f: u16,
    pub privilege: u16,
    pub reset: u16,
    pub trace: u16,
    pub trap: u16,
    pub trap_v: u16,
}

impl Entry {
    /// Decode-time replacement for a user-mode privileged instruction.
    #[must_use]
    pub const fn privilege_violation(&self) -> Option<u16> {
        if self.privileged {
            Some(EXCEPTIONS.privilege)
        } else {
            None
        }
    }
}

/// IACK BERR continues the interrupt entry with vector 24.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BusErrorTarget {
    Entry(u16),
    SpuriousVector24,
}

impl Fault {
    #[must_use]
    pub const fn address_error(self) -> Option<u16> {
        match self {
            Self::AddressOrBus => Some(EXCEPTIONS.address_error),
            Self::DoubleAddressOrBus => Some(EXCEPTIONS.halt),
            Self::None | Self::Bus | Self::DoubleBus | Self::Spurious => None,
        }
    }

    #[must_use]
    pub const fn bus_error(self) -> Option<BusErrorTarget> {
        match self {
            Self::None => None,
            Self::Bus | Self::AddressOrBus => Some(BusErrorTarget::Entry(EXCEPTIONS.bus_error)),
            Self::DoubleBus | Self::DoubleAddressOrBus => {
                Some(BusErrorTarget::Entry(EXCEPTIONS.halt))
            }
            Self::Spurious => Some(BusErrorTarget::SpuriousVector24),
        }
    }
}

/// RESET output pin id in a [`top_bus::CycleKind::Pin`] request.
/// A data value of 1 asserts the signal and 0 releases it.
pub const RESET_PIN: u32 = 0;

mod actions;
mod alu;
mod engine;
mod state;

#[cfg(feature = "fold-coverage")]
pub use engine::CompletionCoverage;
pub use engine::M68000;
pub use state::{Config, Inputs, Registers, Scalars};
mod execute;

impl Exit {
    pub(crate) const fn is_stop(self) -> bool {
        match self {
            Exit::Stop => true,
            Exit::Segment | Exit::Boundary | Exit::Halt => false,
        }
    }
}
