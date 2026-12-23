// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Atari 7800.

use crate::{DebugError, Probe};

/// Debugger methods of the Atari 7800.
pub trait A7800ProbeExt: Probe {}

/// Debugger commands of the Atari 7800.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum A7800Command {}

impl A7800Command {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn A7800ProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
