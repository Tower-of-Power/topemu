// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Neo Geo AES and MVS.

use crate::{DebugError, Probe};

/// Debugger methods of the Neo Geo AES and MVS.
pub trait NeoGeoProbeExt: Probe {}

/// Debugger commands of the Neo Geo AES and MVS.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NeoGeoCommand {}

impl NeoGeoCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn NeoGeoProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
