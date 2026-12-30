// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Mega Drive, Mega-CD and 32X.

use crate::{DebugError, Probe, SourceId, Time, observe::Sh2TraceEvent};
use alloc::collections::VecDeque;

/// Execution and logical operands in MD ticks, oldest first. Master IDs 3
/// and 4 identify the master and slave on both 32X boards. The configured
/// trace capacity counts events here, up to 16,384. The instruction log
/// retains its independent instruction capacity.
pub struct MdSh2Trace<'a> {
    pub events: &'a VecDeque<Sh2TraceEvent>,
    /// Events evicted or lost since clear, load or reconfiguration.
    pub dropped: u64,
}

/// Debugger methods of the Mega Drive, Mega-CD and 32X.
pub trait MdProbeExt: Probe {
    /// Read native cartridge or Mega CD physical coverage, optionally for one producing CPU.
    /// Store and producer IDs come from the physical evidence dictionary.
    ///
    /// # Errors
    /// Returns an admission error, or `InvalidTarget` for an invalid range or plane.
    fn md_cartridge_cdl(
        &self,
        _store: crate::evidence::StoreId,
        _producer: Option<crate::evidence::ProducerId>,
        _offset: u64,
        _out: &mut [crate::CdlFlags],
    ) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Retained logical SH-2 events at the current cut.
    ///
    /// # Errors
    /// Unavailable without an active SH-2 trace, refused in integrity mode.
    fn md_sh2_trace(&self) -> Result<MdSh2Trace<'_>, DebugError> {
        Err(DebugError::Unavailable)
    }

    /// Accepted cut and the single physical 8 KiB Sound RAM image. The
    /// Z80's mirrored window, bus grant and reset state do not affect it.
    ///
    /// # Errors
    /// Refused under integrity restrictions. Unsupported on probes without
    /// live MD storage, including the Power Base Converter.
    fn md_sound_ram(&self) -> Result<(Time, &[u8]), DebugError>;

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
