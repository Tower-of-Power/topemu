// SPDX-License-Identifier: MPL-2.0
//! Family-neutral execution facts. The adapter supplies the retired action,
//! never a predicted successor or a speculative instruction start.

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
