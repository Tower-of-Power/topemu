// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the GTIA (shared chip: Atari 5200 and Atari 8-bit).

use crate::{DebugError, Probe};

/// Debugger methods of the GTIA (shared chip: Atari 5200 and Atari 8-bit).
pub trait GtiaProbeExt: Probe {}

/// Debugger commands of the GTIA (shared chip: Atari 5200 and Atari 8-bit).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GtiaCommand {}

impl GtiaCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn GtiaProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
