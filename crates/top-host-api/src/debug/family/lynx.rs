// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Atari Lynx.

use crate::{DebugError, LynxMikeyView, Probe};

/// Debugger methods of the Atari Lynx.
pub trait LynxProbeExt: Probe {
    /// Mikey's timers, interrupt latches, LCD position, UART, I/O pins and
    /// palette at the current cut, read without side effects. The history is
    /// present while the Mikey collector is enabled.
    ///
    /// # Errors
    /// Returns `Refused` in integrity mode or with no debugger attached.
    fn lynx_mikey_view(&self) -> Result<LynxMikeyView, DebugError>;
}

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
