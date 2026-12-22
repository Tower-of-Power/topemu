// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the PC Engine family.

use crate::{DebugError, Probe};

/// Debugger methods of the PC Engine family.
pub trait PceProbeExt: Probe {}

/// Debugger commands of the PC Engine family.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PceCommand {}

impl PceCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn PceProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
