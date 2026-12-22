// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Game Boy Advance.

use crate::{DebugError, Probe};

/// Debugger methods of the Game Boy Advance.
pub trait GbaProbeExt: Probe {}

/// Debugger commands of the Game Boy Advance.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GbaCommand {}

impl GbaCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn GbaProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
