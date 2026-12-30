// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the YM2610 (shared chip: Neo Geo and Neo Geo CD).

use crate::{
    DebugError, Probe, Time, Ym2610Debug, Ym2610MixControl, Ym2610VgmCapture, Ym2610VgmStatus,
    Ym2610VgmWrite,
};
use alloc::vec::Vec;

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

/// Register strobes, independent of whether the voice was already playing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ym2610AdpcmAction {
    KeyOn,
    Dump,
    Stop,
    Reset,
    DeltaN,
}

/// Inclusive byte offsets on one sample bus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ym2610SampleSpan {
    pub start: u32,
    pub end: u32,
}

/// Address registers at key-on and the resulting physical request in order.
/// An empty span list means immediate end or no addressable CD RAM.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ym2610SampleRequest {
    pub start_addr: u32,
    pub end_addr: u32,
    pub spans: [Option<Ym2610SampleSpan>; 2],
    /// CD PCM RAM installation at the first byte only, when witnessed.
    pub pcm_start: Option<crate::evidence::OccurrenceId>,
}

/// Runs kept for each key-on. More only count in `omitted`.
pub const MAX_YM2610_OBSERVED_SPANS: usize = 4;

/// Inclusive byte offsets the voice fetched from one installation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ym2610ObservedSpan {
    pub start: u32,
    pub end: u32,
    /// CD PCM RAM installation of these bytes, when witnessed. Always absent
    /// for cartridge ROM.
    pub generation: Option<crate::evidence::OccurrenceId>,
}

/// Sample bytes one key-on actually fetched, until the voice's next key-on,
/// dump, stop or reset. The request describes what was programmed, this what
/// the chip read. Counts are lower bounds when the log lost sample reads.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Ym2610SampleReads {
    /// Every fetch, so a repeated byte counts each time.
    pub bytes: u64,
    /// Fetches past the end of the installed region. They return zero and
    /// have no span.
    pub unbacked: u64,
    pub first_tick: Option<u64>,
    pub last_tick: Option<u64>,
    /// Distinct runs in the order of their first fetch.
    pub spans: [Option<Ym2610ObservedSpan>; MAX_YM2610_OBSERVED_SPANS],
    /// Fetches that fit none of the kept runs.
    pub omitted: u64,
}

/// Bytes of one physical store that one YM2610 engine fetched.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ym2610ReadRange {
    pub producer: crate::evidence::ProducerId,
    pub span: crate::evidence::PhysicalSpan,
    /// Installation of the bytes in the CDL capture. Absent when unknown.
    pub generation: Option<u64>,
}

/// Union of the sample bytes fetched while the CDL recorded. Sorted by
/// producer, store, generation and start.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Ym2610ReadCoverage {
    pub ranges: Vec<Ym2610ReadRange>,
    /// Fetches the bounded capture could not record.
    pub lost: u64,
    /// Fetches past the end of the installed region.
    pub unbacked: u64,
}

/// Exact nibble events per second, including a zero Delta-N.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ym2610AdpcmRate {
    pub numerator: u64,
    pub denominator: u32,
}

/// The write's bank identifies the engine (1 for A, 0 for B). Missing
/// register values after capture loss stay unknown until reprogrammed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ym2610AdpcmEvent {
    /// Zero-based voice within the engine.
    pub channel: u8,
    pub action: Ym2610AdpcmAction,
    pub pan: Option<[bool; 2]>,
    pub level: Option<u8>,
    pub master_level: Option<u8>,
    pub repeat: Option<bool>,
    pub delta_n: Option<u16>,
    pub rate: Option<Ym2610AdpcmRate>,
    pub requested: Option<Ym2610SampleRequest>,
    /// Fetches of this key-on so far. Absent for every other action.
    pub observed: Option<Ym2610SampleReads>,
}

/// One sequence per write, even when it triggers all six voices.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ym2610AdpcmRow {
    pub source: Ym2610ProvenanceRow,
    pub voices: Vec<Ym2610AdpcmEvent>,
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
    /// Sample bytes the chip fetched while recording.
    pub sample_reads: u64,
    /// Fetches with no retained key-on, such as a voice that was already
    /// playing at the start or after a gap.
    pub unattributed_reads: u64,
    /// Fetches beyond the bounded pass.
    pub lost_reads: u64,
    pub pending: Option<Ym2610Epoch>,
    pub active: Option<Ym2610Epoch>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ym2610ProvenancePage<R = Ym2610ProvenanceRow> {
    pub cut: Time,
    pub board_name: &'static str,
    pub tick_hz: u64,
    pub available: bool,
    pub status: Ym2610ProvenanceStatus,
    pub oldest: Option<u64>,
    pub more: bool,
    pub rows: Vec<R>,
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
    /// Page decoded ADPCM controls and rates using the source write filters.
    /// Each row keeps its original sequence, command and producer.
    ///
    /// # Errors
    /// Refused under an integrity claim.
    fn ym2610_adpcm(
        &self,
        query: &Ym2610ProvenanceQuery,
    ) -> Result<Ym2610ProvenancePage<Ym2610AdpcmRow>, DebugError>;
    /// Sample bytes the chip fetched from each physical store while the CDL
    /// recorded, whether or not the sound provenance log ran.
    ///
    /// # Errors
    /// `Refused` under an integrity claim, `Unavailable` without a CDL.
    fn ym2610_read_coverage(&self) -> Result<Ym2610ReadCoverage, DebugError>;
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
