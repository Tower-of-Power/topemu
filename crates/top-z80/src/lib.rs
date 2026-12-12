// SPDX-License-Identifier: MPL-2.0
//! Resumable Zilog Z80 core. See the crate README for dispatch and timing.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod actions;
mod alu;
mod engine;
mod execution;
mod file;
mod operands;
mod selectors;
mod state;
mod tables;

pub use state::{Registers, Silicon, Z80, Z80Config, Z80Inputs, Z80State};

pub use tables::{
    Act, Cond, DECODE, EDGE_LIST, ENTRIES, Kind, MICRO_OPS, NODE_EDGES, SPECIAL, TIMINGS,
};

/// Index into the first dimension of [`DECODE`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Space {
    Base,
    Cb,
    Ed,
    Dd,
    Fd,
    Ddcb,
    Fdcb,
}

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct Uop {
    pub kind: Kind,
    /// Index into [`TIMINGS`].
    pub timing: u8,
    pub act: Act,
}

const _: () = assert!(core::mem::size_of::<Uop>() == 4);

/// Shared cycle commit stages. The phase action identifies the operand/address roles.
// tablegen: selector
#[derive(Clone, Copy, Debug)]
pub enum Commit {
    None,
    /// Latch the opcode, advance PC, and increment R[6:0].
    OpcodePcR,
    /// Latch the fetched byte (including indexed-CB opcode) and advance PC.
    OperandPc,
    /// Latch the data byte from a memory or port read.
    ReadData,
    /// Latch the supplied interrupt byte and increment R[6:0].
    AcknowledgeR,
    /// Increment R[6:0] for a dummy read with discarded data.
    DummyR,
}

/// WAIT re-samples at every inserted Tw's falling edge after the named first sample.
// tablegen: selector
#[derive(Clone, Copy, Debug)]
pub enum Wait {
    None,
    T2Falling,
    FirstAutoTwFalling,
    SecondAutoTwFalling,
}

#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// Nominal T-states, including automatic waits.
    pub t: u8,
    /// Clocks beyond the bus kind's nominal length. The selected decode
    /// entry supplies these after the result for a data-timed M-cycle.
    pub extra_clocks: u16,
    /// One-based nominal T-state of BUSREQ. Use FromEnd(1) for the actual edge.
    pub busreq_t: Option<u8>,
    pub wait: Wait,
    /// Inclusive named T-states of M1 refresh, after any inserted waits.
    pub refresh: Option<[u8; 2]>,
}

// tablegen: selector
#[derive(Clone, Copy, Debug)]
pub enum Target {
    Pc(u16),
    Boundary,
    Prefix(Space),
    IndexedOpcode,
    Repeat,
    Halt,
    Handler,
    ResetHeld,
}

#[derive(Clone, Copy, Debug)]
pub struct Edge {
    pub cond: Cond,
    pub target: Target,
    /// Test INT and the NMI edge identity at the BUSREQ sample for this outcome.
    pub interrupts: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Span {
    pub start: u16,
    pub len: u16,
}

impl Span {
    /// Returns the rows for a generated span, or `None` if it is out of bounds.
    #[must_use]
    pub fn get<T>(self, table: &[T]) -> Option<&[T]> {
        let start = usize::from(self.start);
        table.get(start..start + usize::from(self.len))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Entry {
    pub id: u16,
    pub start: u16,
    pub continuation: u64,
    /// Architectural bound for an ED block instruction, otherwise zero.
    pub repeat_max: u32,
    code_len: u16,
    im0_start: Option<u16>,
}

impl Entry {
    /// Look up the relative step in the normal or IM 0 segment with bounds checks.
    #[must_use]
    pub fn code(self, segment: Segment) -> Option<Span> {
        let start = match segment {
            Segment::Normal => self.start,
            Segment::Im0 => self.im0_start?,
        };
        Some(Span {
            start,
            len: self.code_len,
        })
    }
}

/// Stable segment selector within a form. IM 0 substitutes its first cycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Segment {
    Normal,
    Im0,
}

/// Find a form by its persistent ID.
#[must_use]
pub fn form(id: u16) -> Option<&'static Entry> {
    let index = ENTRIES.binary_search_by_key(&id, |entry| entry.id).ok()?;
    ENTRIES.get(index)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Out-of-band indices into [`ENTRIES`].
pub struct Special {
    pub im0_rst: u16,
    pub im1: u16,
    pub im2: u16,
    pub nmi: u16,
    pub halt: u16,
    pub reset: u16,
    pub index_displacement: u16,
}

impl Target {
    pub(crate) const fn is_handler(self) -> bool {
        match self {
            Self::Handler => true,
            Self::Pc(_)
            | Self::Boundary
            | Self::Prefix(_)
            | Self::IndexedOpcode
            | Self::Repeat
            | Self::Halt
            | Self::ResetHeld => false,
        }
    }

    pub(crate) const fn is_halt(self) -> bool {
        match self {
            Target::Halt => true,
            Target::Pc(_)
            | Target::Boundary
            | Target::Prefix(_)
            | Target::IndexedOpcode
            | Target::Repeat
            | Target::Handler
            | Target::ResetHeld => false,
        }
    }
}
