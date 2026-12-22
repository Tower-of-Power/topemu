// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Atari 8-bit computers.

use crate::{DebugError, Probe};

/// Debugger methods of the Atari 8-bit computers.
pub trait A8ProbeExt: Probe {}

/// Debugger commands of the Atari 8-bit computers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum A8Command {}

impl A8Command {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn A8ProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
