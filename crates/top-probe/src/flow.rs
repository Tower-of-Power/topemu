// SPDX-License-Identifier: MPL-2.0
//! Observed execution and static instruction facts. The adapter supplies
//! retired actions. Static decoding never creates an observed edge.

use top_host_api::evidence::{ContributingRead, EdgeKind, EvidenceKey, QualifiedLocation};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransferKind {
    Call,
    Jump,
    Branch,
    Fallthrough,
    /// Only a proven return expectation can establish a mismatch.
    Return {
        expected: Option<QualifiedLocation>,
    },
}

impl TransferKind {
    #[must_use]
    pub fn observed(self, destination: QualifiedLocation) -> EdgeKind {
        match self {
            Self::Call => EdgeKind::Call,
            Self::Jump => EdgeKind::Jump,
            Self::Branch => EdgeKind::Branch,
            Self::Fallthrough => EdgeKind::Fallthrough,
            Self::Return {
                expected: Some(expected),
            } if expected != destination => EdgeKind::ReturnMismatch,
            Self::Return { .. } => EdgeKind::Return,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Transfer {
    pub kind: TransferKind,
    /// Requires one explicitly observed and retired slot before the target.
    pub delayed: bool,
    /// A proven input, possibly loaded by an earlier instruction. Adapters
    /// must invalidate register provenance on overwrite or loss of observation.
    pub read: Option<ContributingRead>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Flow {
    /// Actual instruction consumption, even for an ordinary instruction.
    Execute(QualifiedLocation),
    DelaySlot(QualifiedLocation),
    /// None for an instruction with no transfer to record.
    Retire(Option<Transfer>),
    /// Accepted interrupt with the observed interrupted location. This
    /// replaces any pending transfer before the handler starts.
    Interrupt(QualifiedLocation),
    /// Synchronous exception in the currently executing instruction.
    Exception,
    /// Exception raised by the last retired instruction before the next
    /// instruction starts. Supersedes any still unconsumed target.
    ExceptionAfterRetire,
    /// Loss, unknown qualification, or an unobserved interval on this CPU.
    Gap,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FlowEvent {
    pub key: EvidenceKey,
    /// Dense per producer within this segment, assigned before loss. Unlike
    /// the evidence ordinal this counts only flow events, across ticks.
    /// Restore it with the adapter's observer mark. Never wrap.
    pub sequence: u64,
    pub flow: Flow,
}

/// Static decode of a complete instruction. These facts carry no evidence of
/// execution. Only the adapter can report a retired [`Transfer`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstructionFacts {
    pub byte_len: usize,
    /// Sequential PC (also the return PC of a call), even for a terminator.
    pub next_pc: u32,
    pub control: ControlFlow,
    /// Explicit effective addresses and literals, plus implicit block data
    /// operands. This is neither a register liveness set nor a bus trace.
    pub operands: alloc::vec::Vec<Operand>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControlFlow {
    Fallthrough,
    Call {
        target: Target,
        conditional: bool,
    },
    Jump {
        target: Target,
        conditional: bool,
    },
    Branch {
        target: Target,
        conditional: bool,
    },
    Return {
        conditional: bool,
    },
    /// A software trap or a data-dependent exception. The vector is a
    /// number, never a handler address.
    Trap {
        vector: u8,
        conditional: bool,
    },
    /// Unassigned opcode or line emulator exception.
    Vector(u8),
    Stop,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Target {
    Direct(u32),
    /// The control operand needs register state, even if it has a static base.
    Indirect,
    /// An odd 68000 instruction fetch takes vector 3 on the taken path.
    AddressError(u32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccessRole {
    Read,
    Write,
    ReadModifyWrite,
    Compare,
    AddressAnchor,
    ControlTarget,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Width {
    Byte,
    Word,
    Long,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Register {
    Data(u16),
    Address(u16),
    Bc,
    De,
    Hl,
    Sp,
    Ix,
    Iy,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Index {
    pub register: Register,
    pub width: Width,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Update {
    None,
    PreDecrement,
    PostIncrement,
    PostDecrement,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EffectiveAddress {
    Register(Register),
    Immediate(u32),
    /// Preserve the encoded bits separately from the logical bus address.
    Absolute {
        raw: u32,
        address: u32,
    },
    /// Base already includes the signed displacement and bus wrapping.
    Relative {
        base: u32,
        displacement: i32,
        index: Option<Index>,
    },
    Indirect {
        register: Register,
        displacement: i32,
        index: Option<Index>,
        update: Update,
    },
    /// Z80 immediate port. A supplies the high byte.
    PortImmediate(u8),
    /// BC supplies the full port. Block outputs decrement B before I/O.
    PortBc {
        decrement_b_first: bool,
    },
}

impl EffectiveAddress {
    /// Known contribution before adding a runtime index.
    #[must_use]
    pub const fn static_base(self) -> Option<u32> {
        match self {
            Self::Absolute { address, .. } | Self::Relative { base: address, .. } => Some(address),
            _ => None,
        }
    }

    /// A fully determined address, never just the base of a dispatch table.
    #[must_use]
    pub const fn address(self) -> Option<u32> {
        match self {
            Self::Relative { index: Some(_), .. } => None,
            _ => self.static_base(),
        }
    }

    pub(crate) fn m68k_target(self) -> Target {
        match self.address() {
            None => Target::Indirect,
            Some(pc) if pc & 1 != 0 => Target::AddressError(pc),
            Some(pc) => Target::Direct(pc),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Operand {
    pub ea: EffectiveAddress,
    /// Logical operand width (per element for a register list). Anchors
    /// and control targets describe addresses, without a data access.
    pub width: Width,
    pub role: AccessRole,
}

#[cfg(test)]
mod tests {
    use super::{EffectiveAddress, Index, Register, Target, Width};

    #[test]
    fn indexed_base_is_neither_a_destination_nor_a_proven_fault() {
        let ea = EffectiveAddress::Relative {
            base: 0x101,
            displacement: -1,
            index: Some(Index {
                register: Register::Data(3),
                width: Width::Word,
            }),
        };
        assert_eq!(ea.static_base(), Some(0x101));
        assert_eq!(ea.address(), None);
        assert_eq!(ea.m68k_target(), Target::Indirect);
    }
}
