// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Atari Lynx.

use alloc::vec::Vec;

use crate::{DebugError, LynxMikeyView, LynxScbLaunch, Probe};

/// Debugger methods of the Atari Lynx.
pub trait LynxProbeExt: Probe {
    /// Mikey's timers, interrupt latches, LCD position, UART, I/O pins and
    /// palette at the current cut, read without side effects. The history is
    /// present while the Mikey collector is enabled.
    ///
    /// # Errors
    /// Returns `Refused` in integrity mode or with no debugger attached.
    fn lynx_mikey_view(&self) -> Result<LynxMikeyView, DebugError>;

    /// Start or stop keeping Mikey's history: the timer clocks and the palette
    /// writes with their scan-out position. Starting leaves integrity mode.
    /// [`LynxMikeyView::history`] is present while it is kept.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    fn set_lynx_mikey_history(&mut self, enabled: bool) -> Result<(), DebugError>;

    /// Whether sprite control block inspection is on.
    fn lynx_scb_inspection(&self) -> bool;

    /// Start or stop sprite control block inspection. Starting leaves
    /// integrity mode.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    fn set_lynx_scb_inspection(&mut self, enabled: bool) -> Result<(), DebugError>;

    /// The retained launches of the sprite engine, oldest first, each with the
    /// sprite control blocks it processed.
    ///
    /// # Errors
    /// Returns `Unavailable` while inspection is off.
    fn lynx_scb_view(&self) -> Result<Vec<LynxScbLaunch>, DebugError>;
}

/// Debugger commands of the Atari Lynx.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LynxCommand {
    /// Start or stop sprite control block inspection.
    ScbInspection(bool),
    /// Start or stop keeping Mikey's history.
    MikeyHistory(bool),
    /// Start or stop tracking the frame-to-frame moves of the three buffer
    /// base registers ([`Probe::set_lynx_buffer_flip_tracking`]).
    BufferFlips(bool),
    /// Drop the kept buffer moves and keep tracking.
    ClearBufferFlips,
}

impl LynxCommand {
    /// Whether the command is admitted only at a stable pause. None of the
    /// commands needs one.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match self {
            Self::ScbInspection(_)
            | Self::MikeyHistory(_)
            | Self::BufferFlips(_)
            | Self::ClearBufferFlips => false,
        }
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, probe: &mut dyn LynxProbeExt) -> Result<(), DebugError> {
        match self {
            Self::ScbInspection(enabled) => probe.set_lynx_scb_inspection(enabled),
            Self::MikeyHistory(enabled) => probe.set_lynx_mikey_history(enabled),
            Self::BufferFlips(enabled) => probe.set_lynx_buffer_flip_tracking(enabled),
            Self::ClearBufferFlips => probe.clear_lynx_buffer_flips(),
        }
    }
}
