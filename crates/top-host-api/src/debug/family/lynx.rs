// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Atari Lynx.

use crate::{DebugError, Probe};

/// Debugger methods of the Atari Lynx.
pub trait LynxProbeExt: Probe {}

/// Debugger commands of the Atari Lynx.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LynxCommand {}

impl LynxCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn LynxProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
