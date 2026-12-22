// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the LSPC (shared chip: Neo Geo and Neo Geo CD).

use crate::{DebugError, Probe};

/// Debugger methods of the LSPC (shared chip: Neo Geo and Neo Geo CD).
pub trait LspcProbeExt: Probe {}

/// Debugger commands of the LSPC (shared chip: Neo Geo and Neo Geo CD).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LspcCommand {}

impl LspcCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn LspcProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
