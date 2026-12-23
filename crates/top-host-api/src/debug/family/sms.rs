// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Master System, Game Gear and SG-1000.

use crate::{DebugError, Probe};

/// Debugger methods of the Master System, Game Gear and SG-1000.
pub trait SmsProbeExt: Probe {}

/// Debugger commands of the Master System, Game Gear and SG-1000.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SmsCommand {}

impl SmsCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn SmsProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
