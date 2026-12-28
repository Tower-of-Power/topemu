// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the YM2610 (shared chip: Neo Geo and Neo Geo CD).

use crate::{
    DebugError, Probe, Time, Ym2610Debug, Ym2610MixControl, Ym2610VgmCapture, Ym2610VgmStatus,
    Ym2610VgmWrite,
};

/// Maximum number of resolved writes returned by one debugger query.
pub const MAX_YM2610_VGM_PAGE: usize = 1024;

/// Metadata and a borrowed window of the log at one cut. No sample data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ym2610VgmPage<'a> {
    pub cut: Time,
    pub board_name: &'static str,
    /// Distinguishes a stopped empty capture from an absent or cleared log.
    pub available: bool,
    pub status: Ym2610VgmStatus,
    pub writes: &'a [Ym2610VgmWrite],
}

/// Debugger methods of the YM2610 (shared chip: Neo Geo and Neo Geo CD).
pub trait Ym2610ProbeExt: Probe {
    /// Read-only snapshot of the YM2610, mix selection, sound-command player
    /// and VGM capture status.
    ///
    /// # Errors
    /// Returns `Refused` in integrity mode.
    fn ym2610_view(&self) -> Result<Ym2610Debug, DebugError>;
    /// Set host-only presentation mute/solo for the YM2610. Never alters
    /// canonical PCM, chip state or savestate.
    ///
    /// # Errors
    /// Returns `Refused` in integrity mode.
    fn set_ym2610_mix(&mut self, mix: Ym2610MixControl) -> Result<(), DebugError>;
    /// Send a sound command byte directly to the Z80 command latch through the
    /// session gate (T-NEO-DBG5). Refused under any integrity claim.
    ///
    /// # Errors
    /// Returns `Refused` in integrity mode or
    /// `Unavailable` when the machine is not at a canonical cut.
    fn ym2610_send_sound_command(&mut self, command: u8) -> Result<(), DebugError>;
    /// Park or release the 68000 so Z80 sound commands can be auditioned
    /// without running the 68000, through the session gate (T-NEO-DBG5).
    ///
    /// # Errors
    /// Returns `Refused` in integrity mode or
    /// `Unavailable` when the machine is not at a canonical cut.
    fn ym2610_set_hold_68000(&mut self, held: bool) -> Result<(), DebugError>;
    /// Reset the Z80 and YM2610 without resetting the 68000, through the
    /// session gate (T-NEO-DBG5).
    ///
    /// # Errors
    /// Returns `Refused` in integrity mode or
    /// `Unavailable` when the machine is not at a canonical cut.
    fn ym2610_reset_sound(&mut self) -> Result<(), DebugError>;
    /// Start or stop opt-in YM2610 VGM register capture (T-NEO-DBG5). Starting
    /// clears any previous capture; stopping retains it for export.
    ///
    /// # Errors
    /// Returns `Refused` in integrity mode.
    fn set_ym2610_vgm_capture(&mut self, recording: bool) -> Result<(), DebugError>;
    /// Discard the captured YM2610 VGM write log.
    ///
    /// # Errors
    /// Returns `Refused` in integrity mode.
    fn clear_ym2610_vgm_capture(&mut self) -> Result<(), DebugError>;
    /// Read up to `limit` writes from a zero-based offset, capped at
    /// [`MAX_YM2610_VGM_PAGE`]. A zero limit reads metadata only. An absent
    /// log or an offset past the last write gives an empty slice.
    ///
    /// # Errors
    /// Returns `Refused` in integrity mode.
    fn ym2610_vgm_page(&self, offset: usize, limit: usize)
    -> Result<Ym2610VgmPage<'_>, DebugError>;
    /// Take an owned snapshot of the captured YM2610 writes and ADPCM data
    /// blocks for VGM/VGZ encoding.
    ///
    /// # Errors
    /// Returns `Refused` in integrity mode or
    /// `Unavailable` when no capture has been started.
    fn ym2610_vgm_capture_take(&self) -> Result<Ym2610VgmCapture, DebugError>;
}

/// Debugger commands of the YM2610 (shared chip: Neo Geo and Neo Geo CD).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Ym2610Command {
    /// Host-only YM2610 presentation mute/solo selection (T-NEO-DBG5).
    Mix(Ym2610MixControl),
    /// Send a sound command byte directly to the Z80 driver through the session gate.
    SendCommand(u8),
    /// Park or release the 68000 for Z80-only sound-command auditioning.
    Hold68000(bool),
    /// Reset the Z80 and YM2610 without resetting the 68000.
    ResetSound,
    /// Start or stop YM2610 VGM capture.
    VgmCapture(bool),
    /// Discard the captured YM2610 VGM write log.
    ClearVgmCapture,
}

impl Ym2610Command {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        // The driver admits live sound controls at its command boundary.
        false
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, probe: &mut dyn Ym2610ProbeExt) -> Result<(), DebugError> {
        match self {
            Self::Mix(mix) => probe.set_ym2610_mix(mix),
            Self::SendCommand(cmd) => probe.ym2610_send_sound_command(cmd),
            Self::Hold68000(held) => probe.ym2610_set_hold_68000(held),
            Self::ResetSound => probe.ym2610_reset_sound(),
            Self::VgmCapture(recording) => probe.set_ym2610_vgm_capture(recording),
            Self::ClearVgmCapture => probe.clear_ym2610_vgm_capture(),
        }
    }
}
