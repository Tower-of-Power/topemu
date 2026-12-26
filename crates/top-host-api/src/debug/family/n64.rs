// SPDX-License-Identifier: MPL-2.0
//! Read-only inspection of the Nintendo 64 at a published cut.

use alloc::vec::Vec;

use crate::{DebugError, Probe, Register};

/// A stopped VR4300. Other units can still run and finish fields.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct N64Stop {
    /// Virtual address of the requesting or unsupported instruction. For an
    /// asynchronous PIF failure this is the PC where the processor froze.
    pub program_counter: u64,
    pub cause: N64StopCause,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum N64StopCause {
    /// The bus never answered this request at the given physical address.
    Request {
        kind: N64Request,
        address: u32,
    },
    /// Instruction word the processor model could not execute.
    Instruction(u32),
    PifNoChip,
    PifWrongBootCode,
    PifBootTimeout,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum N64Request {
    Read,
    WideRead,
    Write,
    LineRead,
    LineWrite,
}

pub trait N64ProbeExt: Probe {
    /// Why the processor stands still, or `None` while it runs.
    fn n64_stop(&self) -> Option<N64Stop>;

    /// Named 32-bit RCP registers at this cut, without bus side effects.
    fn n64_rcp_registers(&self) -> Vec<Register>;
}

/// The extension has no mutations.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum N64Command {}

impl N64Command {
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply a debugger command to a Nintendo 64 session.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn N64ProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
