// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Mega Drive, Mega-CD and 32X.

use crate::{DebugError, Probe, SourceId};

/// Debugger methods of the Mega Drive, Mega-CD and 32X.
pub trait MdProbeExt: Probe {
    /// The VDP's internal line counter at the current cut. `None` where the
    /// session cannot answer, as in integrity mode.
    ///
    /// This is not [`Probe::beam`]: no run stops at a beam position here.
    fn md_raster_line(&self) -> Option<u16>;

    /// What a read watch on this processor does not see. Show it where the user
    /// sets the watch. `None` when the watch reports every read.
    fn md_read_watch_note(&self, source: SourceId) -> Option<&'static str>;
}

/// Debugger commands of the Mega Drive, Mega-CD and 32X.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MdCommand {}

impl MdCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn MdProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
