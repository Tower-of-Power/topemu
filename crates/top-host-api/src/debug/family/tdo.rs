// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the 3DO.

use crate::{DebugError, Probe};

/// Debugger methods of the 3DO.
pub trait TdoProbeExt: Probe {}

/// Debugger commands of the 3DO.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TdoCommand {}

impl TdoCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn TdoProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
