// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Atari 5200.

use crate::{DebugError, Probe};

/// Debugger methods of the Atari 5200.
pub trait A5200ProbeExt: Probe {}

/// Debugger commands of the Atari 5200.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum A5200Command {}

impl A5200Command {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn A5200ProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
