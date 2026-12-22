// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Game Boy, Game Boy Color and Super Game Boy.

use crate::{DebugError, Probe};

/// Debugger methods of the Game Boy, Game Boy Color and Super Game Boy.
pub trait GbProbeExt: Probe {}

/// Debugger commands of the Game Boy, Game Boy Color and Super Game Boy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GbCommand {}

impl GbCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn GbProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
