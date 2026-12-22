// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Neo Geo CD.

use crate::{DebugError, Probe};

/// Debugger methods of the Neo Geo CD.
pub trait NgcdProbeExt: Probe {}

/// Debugger commands of the Neo Geo CD.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NgcdCommand {}

impl NgcdCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn NgcdProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
