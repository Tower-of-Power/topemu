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

/// Oldest rows are evicted first. Sequence numbers start at one per capture.
pub const MAX_YM2610_PROVENANCE: usize = 8192;
pub const MAX_YM2610_PROVENANCE_PAGE: usize = 512;

/// Identity of one observed 68000 post, independent of byte reuse.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ym2610Epoch {
    pub sequence: u64,
    pub command: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ym2610SoundEvent {
    Post { nmi: bool, enabled: Option<bool> },
    Overwritten,
    Clear { port: u8 },
    Gate { enabled: bool },
    Raised { edge: u64 },
    Accepted { edge: u64, sample: u64 },
    Read { value: u8 },
    Reply { value: u8 },
    ReplyRead { value: u8, reply: Option<u64> },
    Select { bank: u8, reg: u8 },
    Write { bank: u8, reg: u8, value: u8 },
    IgnoredData { bank: u8, value: u8 },
    UnknownSelection { bank: u8, value: u8 },
    Reset,
    HostCommand { value: u8 },
    Gap,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ym2610ProvenanceRow {
    pub sequence: u64,
    pub tick: u64,
    pub producer: Option<crate::NeoGeoProducerPc>,
    /// For writes, the most recent observed consumption. This temporal
    /// association alone cannot prove the driver's reason for a write.
    pub epoch: Option<Ym2610Epoch>,
    pub event: Ym2610SoundEvent,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Ym2610ProvenanceQuery {
    pub after: u64,
    pub offset: usize,
    pub limit: usize,
    pub command: Option<u8>,
    pub epoch: Option<u64>,
    pub bank: Option<u8>,
    pub reg: Option<u8>,
    pub writes_only: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Ym2610ProvenanceStatus {
    pub recording: bool,
    pub start: u64,
    pub end: u64,
    pub retained: usize,
    pub evicted: u64,
    pub lost: u64,
    pub gaps: u64,
    pub unqualified: u64,
    pub overwritten: u64,
    pub disabled_posts: u64,
    pub unmatched_nmis: u64,
    pub unmatched_reads: u64,
    pub unmatched_writes: u64,
    pub pending: Option<Ym2610Epoch>,
    pub active: Option<Ym2610Epoch>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ym2610ProvenancePage {
    pub cut: Time,
    pub board_name: &'static str,
    pub tick_hz: u64,
    pub available: bool,
    pub status: Ym2610ProvenanceStatus,
    pub oldest: Option<u64>,
    pub more: bool,
    pub rows: alloc::vec::Vec<Ym2610ProvenanceRow>,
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
    /// Start a fresh provenance capture or freeze the retained log.
    ///
    /// # Errors
    /// Refused under an integrity claim or if observation cannot start.
    fn set_ym2610_provenance(&mut self, recording: bool) -> Result<(), DebugError>;
    /// Discard the log and stop observing.
    ///
    /// # Errors
    /// Refused under an integrity claim.
    fn clear_ym2610_provenance(&mut self) -> Result<(), DebugError>;
    /// Filter before paging. A zero limit reads metadata only.
    ///
    /// # Errors
    /// Refused under an integrity claim.
    fn ym2610_provenance(
        &self,
        query: &Ym2610ProvenanceQuery,
    ) -> Result<Ym2610ProvenancePage, DebugError>;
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
    /// Start or freeze command provenance.
    Provenance(bool),
    /// Discard command provenance.
    ClearProvenance,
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
            Self::Provenance(recording) => probe.set_ym2610_provenance(recording),
            Self::ClearProvenance => probe.clear_ym2610_provenance(),
            Self::ClearVgmCapture => probe.clear_ym2610_vgm_capture(),
        }
    }
}
