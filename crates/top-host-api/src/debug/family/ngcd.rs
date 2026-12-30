// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Neo Geo CD.

use crate::{DebugError, Probe, Time};
pub use top_bus::telemetry::{DriveState as NgcdDriveState, DriveStatus as NgcdDriveStatus};

/// Current machine state. The independent, optional DMA history lives in
/// [`crate::NeoBusView::dma`] and can be absent even during a bus hold.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgcdState {
    pub cut: Time,
    pub upload_area: u8,
    pub sprite_bank: u8,
    pub pcm_bank: u8,
    /// Set by request strobes and cleared by release strobes. Bits 0 to 3
    /// correspond to sprite, PCM, Z80 and fix.
    pub requests: u8,
    pub rom_vectors: bool,
    pub cd_mask: u16,
    pub irq_status: u8,
    /// Pending board requests in the shared Neo IRQ mask.
    pub irq_pending: u8,
    pub drive: NgcdDriveStatus,
    /// Applied disc index, excluding queued tray changes.
    pub inserted: Option<u8>,
    pub decoder: NgcdDecoderView,
    /// Raw $FF0061 status, distinct from ownership of the 68000 bus.
    pub dma_status: u16,
    /// Pending release edge on the board clock while DMA owns the bus.
    pub release_edge: Option<u64>,
}

/// Decoder position and handshakes, including the unmultiplexed sector header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgcdDecoderView {
    pub ar: u8,
    pub ifctrl: u8,
    pub ifstat: u8,
    pub ctrl0: u8,
    pub ctrl1: u8,
    pub head: [u8; 4],
    pub pt: u16,
    pub wa: u16,
    pub deci: bool,
    pub dac: u16,
    /// Raw byte count minus one, valid while armed.
    pub dbc: u16,
    pub armed: bool,
    pub end: bool,
}

/// Debugger methods of the Neo Geo CD.
pub trait NgcdProbeExt: Probe {
    /// Read immutable installations without starting capture or sampling RAM.
    /// A label names a singleton BIOS request observed at entry. It does
    /// not certify the contents of the transfer or identify a disc sector.
    ///
    /// # Errors
    /// Refused under an integrity claim, unavailable without retained history.
    fn ngcd_overlays(&self) -> Result<crate::NgcdOverlays, DebugError>;

    /// Whether an observed run anchors the call journal at the current cut.
    /// An anchored journal can be empty if there were no transfers.
    ///
    /// # Errors
    /// Returns [`DebugError::Refused`] under an integrity claim.
    fn call_history_anchored(&self) -> Result<bool, DebugError>;

    /// Inspect the current cut without strobing ports or enabling telemetry.
    ///
    /// # Errors
    /// Refuses an inadmissible debugger session or an unavailable drive.
    fn ngcd_state(&self) -> Result<NgcdState, DebugError>;
}

/// Debugger commands of the Neo Geo CD.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NgcdCommand {}

impl NgcdCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn NgcdProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
