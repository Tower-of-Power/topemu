// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the PC-FX.

use crate::{DebugError, Probe};

/// Debugger methods of the PC-FX.
pub trait PcfxProbeExt: Probe {}

/// Debugger commands of the PC-FX.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PcfxCommand {}

impl PcfxCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn PcfxProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
