// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Atari Jaguar and Jaguar CD.

use crate::{DebugError, Probe};

/// Debugger methods of the Atari Jaguar and Jaguar CD.
pub trait JagProbeExt: Probe {}

/// Debugger commands of the Atari Jaguar and Jaguar CD.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum JagCommand {}

impl JagCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn JagProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
