// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Neo Geo Pocket and Pocket Color.

use crate::{DebugError, Probe};

/// Debugger methods of the Neo Geo Pocket and Pocket Color.
pub trait NgpProbeExt: Probe {}

/// Debugger commands of the Neo Geo Pocket and Pocket Color.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NgpCommand {}

impl NgpCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn NgpProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
