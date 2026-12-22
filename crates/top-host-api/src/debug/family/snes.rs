// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the SNES.

use crate::{DebugError, Probe};

/// Debugger methods of the SNES.
pub trait SnesProbeExt: Probe {}

/// Debugger commands of the SNES.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SnesCommand {}

impl SnesCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn SnesProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
