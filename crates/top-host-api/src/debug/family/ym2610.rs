// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the YM2610 (shared chip: Neo Geo and Neo Geo CD).

use crate::{DebugError, Probe};

/// Debugger methods of the YM2610 (shared chip: Neo Geo and Neo Geo CD).
pub trait Ym2610ProbeExt: Probe {}

/// Debugger commands of the YM2610 (shared chip: Neo Geo and Neo Geo CD).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Ym2610Command {}

impl Ym2610Command {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn Ym2610ProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
