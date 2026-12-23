// SPDX-License-Identifier: MPL-2.0
//! Full native Matsushita/MEI CD-ROM drive implementation on XBUS unit 0
//! (`TDRV` chunk v2, path `[5, 1, 0, 0]`; staged 32 KiB sector ring buffer in
//! companion `MemBlock` at `([5, 1, 0, 0], key = 1)`).
//!
//! Hardware specification and provenance live in [`super::drive`].

use core::fmt;

use sha2::{Digest as _, Sha256};
use top_state::{MemBlock, Pod, StateError};
use top_time::TdoTimebase;

use super::config::TdoCdSpeed;
use top_core::{CdMedia, CdTrack, Frame, MediaFault};

/// Savestate chunk tag for the MEI CD-ROM drive.
pub const DRIVE_CHUNK: [u8; 4] = *b"TDRV";
/// Savestate chunk version for `TDRV` (v3 adds bounded-buffer overrun counter for Fast CD).
pub const DRIVE_VERSION: u16 = 3;

/// Companion `MemBlock` key under path `[5, 1, 0, 0]` for the 32 KiB staged
/// sector ring buffer (ADR-0026).
pub const DRIVE_BUF_KEY: u8 = 1;
/// Hardware internal buffer capacity of the FZ-1 / FZ-10 MEI drive (32 KiB).
pub const DRIVE_BUF_LEN: usize = 32 * 1024;
const DRIVE_BUF_LEN_U16: u16 = 32_768;
const DRIVE_BUF_MASK: usize = DRIVE_BUF_LEN - 1;

/// Timing context passed to MEI drive operations for deterministic scheduling.
#[derive(Clone, Copy, Debug)]
pub struct DriveTiming {
    /// Current `TdoTimebase` tick edge.
    pub now: u64,
    /// Effective MADAM/CLIO B-clock period in `TdoTimebase` ticks.
    pub bus_period: u64,
    /// Resolved NTSC/PAL 3DO timebase grid.
    pub timebase: TdoTimebase,
}

/// Maximum addressable Red Book timeline length (100:00:00 at 75 frames/s).
pub const MAX_DISC_FRAMES: u32 = 450_000;
/// Program-area origin (`00:02:00` = LBA 0).
pub const PREGAP_FRAMES: u32 = 150;

/// Pending host tray operation: none scheduled.
pub const TRAY_OP_NONE: u8 = 0;
/// Pending host tray operation: open / eject tray.
pub const TRAY_OP_OPEN: u8 = 1;
/// Pending host tray operation: close tray (retaining staged disc if present).
pub const TRAY_OP_CLOSE: u8 = 2;
/// Pending host tray operation: close tray empty (removing disc presence).
pub const TRAY_OP_CLOSE_EMPTY: u8 = 3;

const POLL_STAT_EN: u8 = 1 << 0;
const POLL_DATA_EN: u8 = 1 << 1;
const POLL_RESET_CTL: u8 = 1 << 3;
const POLL_STAT_VALID: u8 = 1 << 4;
const POLL_DATA_VALID: u8 = 1 << 5;
const POLL_MEDIA_ACCESS: u8 = 1 << 7;
const DEFAULT_MODE_PAGES: [[u8; 5]; 6] =
    [[0; 5], [0; 5], [0; 5], [0x80, 0, 0, 0, 0], [0; 5], [0; 5]];

const MEI_DOOR_CLOSED: u8 = 0x80;
const MEI_DISC_PRESENT: u8 = 0x40;
const MEI_SPINDLE_UP: u8 = 0x20;
const MEI_ERROR: u8 = 0x10;
const MEI_DOUBLE_SPEED: u8 = 0x02;
const MEI_READY: u8 = 0x01;

/// MEI sense code: command succeeded.
pub const SENSE_OK: u8 = 0x00;
/// MEI sense code: drive not ready (e.g. spindle stopped).
pub const SENSE_NOT_READY: u8 = 0x03;
/// MEI sense code: TOC unreadable.
pub const SENSE_TOC_UNREADABLE: u8 = 0x04;
/// MEI sense code: unrecovered sector read error.
pub const SENSE_UNRECOVERED_READ: u8 = 0x05;
/// MEI sense code: invalid MSF / LBA / track address.
pub const SENSE_ADDRESS: u8 = 0x0D;
/// MEI sense code: invalid command parameter field.
pub const SENSE_CMD_FIELD: u8 = 0x0E;
/// MEI sense code: end of addressable range / past lead-out.
pub const SENSE_END_OF_RANGE: u8 = 0x0F;
/// MEI sense code: media changed.
pub const SENSE_MEDIA_CHANGED: u8 = 0x11;
/// MEI sense code: drive reset occurred.
pub const SENSE_RESET: u8 = 0x12;
/// MEI sense code: unknown command opcode.
pub const SENSE_CMD_ERR: u8 = 0x14;
/// MEI sense code: disc absent or door open.
pub const SENSE_DISC_ABSENT: u8 = 0x15;
/// MEI sense code: illegal or unsupported request.
pub const SENSE_ILLEGAL_REQ: u8 = 0x17;

/// Validation error when admitting disc media for `System<Tdo>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TdoDiscError {
    /// Disc TOC contains zero tracks.
    EmptyToc,
    /// Disc TOC exceeds the 99-track Red Book ceiling.
    TooManyTracks(usize),
    /// Lead-out frame is at or before `00:02:00` or reaches/exceeds `100:00:00`.
    InvalidLeadOut(u32),
    /// Track entry at the given 0-based index violates ascending pregap/index bounds.
    InvalidTrackLayout(usize),
    /// Admitted timeline lacks readable sector backing for its program extent.
    MissingSectorBacking,
}

impl fmt::Display for TdoDiscError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::EmptyToc => f.write_str("3DO disc TOC is empty"),
            Self::TooManyTracks(count) => {
                write!(f, "3DO disc TOC has {count} tracks (maximum 99)")
            }
            Self::InvalidLeadOut(frame) => {
                write!(
                    f,
                    "3DO disc lead-out frame {frame} is out of Red Book range"
                )
            }
            Self::InvalidTrackLayout(index) => {
                write!(f, "3DO disc track index {index} has invalid bounds")
            }
            Self::MissingSectorBacking => {
                f.write_str("3DO disc lacks readable sector backing across its timeline")
            }
        }
    }
}

impl core::error::Error for TdoDiscError {}

/// Validated, immutable 3DO optical disc backed by [`CdMedia`].
#[derive(Clone)]
pub struct TdoDisc {
    media: CdMedia,
    manifest_digest: [u8; 32],
}

impl TdoDisc {
    /// Validates TOC geometry and sector backing before admitting `media` to a
    /// 3DO drive.
    ///
    /// # Errors
    /// Returns [`TdoDiscError`] if the TOC is empty, exceeds 99 tracks, has an
    /// invalid lead-out or non-monotonic track extents, or has no readable
    /// backing covering `0..lead_out`.
    pub fn from_media(media: CdMedia) -> Result<Self, TdoDiscError> {
        let tracks = media.tracks();
        if tracks.is_empty() {
            return Err(TdoDiscError::EmptyToc);
        }
        if tracks.len() > 99 {
            return Err(TdoDiscError::TooManyTracks(tracks.len()));
        }
        let lead_out = media.lead_out();
        if lead_out <= PREGAP_FRAMES || lead_out >= MAX_DISC_FRAMES {
            return Err(TdoDiscError::InvalidLeadOut(lead_out));
        }
        if tracks[0].start != 0 || tracks[0].index_one != PREGAP_FRAMES {
            return Err(TdoDiscError::InvalidTrackLayout(0));
        }
        for (idx, track) in tracks.iter().enumerate() {
            let next_start = tracks.get(idx + 1).map_or(lead_out, |next| next.start);
            if track.start > track.index_one
                || track.index_one >= next_start
                || next_start > lead_out
            {
                return Err(TdoDiscError::InvalidTrackLayout(idx));
            }
        }
        if !media.contains_frame(0) || !media.contains_frame(lead_out - 1) {
            return Err(TdoDiscError::MissingSectorBacking);
        }

        let manifest_digest = compute_manifest_digest(&media);
        Ok(Self {
            media,
            manifest_digest,
        })
    }

    /// Underlying normalized [`CdMedia`].
    #[must_use]
    pub const fn media(&self) -> &CdMedia {
        &self.media
    }

    /// Canonical SHA-256 manifest digest covering TOC layout and media digests.
    #[must_use]
    pub const fn manifest_digest(&self) -> [u8; 32] {
        self.manifest_digest
    }

    /// Absolute frame number where the lead-out area starts.
    #[must_use]
    pub const fn lead_out(&self) -> u32 {
        self.media.lead_out()
    }

    /// Validated track table in ascending track-number order.
    #[must_use]
    pub fn tracks(&self) -> &[CdTrack] {
        self.media.tracks()
    }

    /// Number of tracks on the disc (`1..=99`).
    #[must_use]
    pub fn track_count(&self) -> u8 {
        u8::try_from(self.media.tracks().len()).unwrap_or(99)
    }

    /// Returns `true` when every track on the disc is Red Book CD-DA audio.
    #[must_use]
    pub fn is_audio_only(&self) -> bool {
        self.media.tracks().iter().all(|track| !track.data)
    }

    /// Resolves the 1-based track number and descriptor containing `frame`.
    #[must_use]
    pub fn track_for_frame(&self, frame: u32) -> Option<(u8, &CdTrack)> {
        if frame >= self.media.lead_out() {
            return None;
        }
        let tracks = self.media.tracks();
        let pos = tracks.partition_point(|track| track.start <= frame);
        let idx = pos.checked_sub(1)?;
        let num = u8::try_from(idx + 1).ok()?;
        tracks.get(idx).map(|track| (num, track))
    }

    /// Reads one normalized 2,352-byte sector + 96-byte packed subcode.
    ///
    /// # Errors
    /// Propagates [`MediaFault`] if the frame is out of bounds or the backing
    /// source fails.
    pub fn read_frame(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        self.media.read_normalized(frame, out)
    }
}

fn compute_manifest_digest(media: &CdMedia) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"tdo-disc-v1\0");
    hash.update(media.lead_out().to_le_bytes());
    let track_len = u32::try_from(media.tracks().len()).unwrap_or(0);
    hash.update(track_len.to_le_bytes());
    for track in media.tracks() {
        hash.update(track.start.to_le_bytes());
        hash.update(track.index_one.to_le_bytes());
        hash.update([u8::from(track.data)]);
    }
    hash.update(media.media_digest());
    hash.update(media.fingerprint().unwrap_or([0; 32]));
    hash.finalize().into()
}

/// Converts binary MSF (`00:00:00..=99:59:74`) to an absolute Red Book frame
/// number (`(60*m + s)*75 + f`). Returns `None` on out-of-range fields.
#[must_use]
pub const fn msf_to_frame(m: u8, s: u8, f: u8) -> Option<u32> {
    if m >= 100 || s >= 60 || f >= 75 {
        return None;
    }
    let minutes = u32::from_le_bytes([m, 0, 0, 0]);
    let seconds = u32::from_le_bytes([s, 0, 0, 0]);
    let frames = u32::from_le_bytes([f, 0, 0, 0]);
    Some((minutes * 60 + seconds) * 75 + frames)
}

/// Converts an absolute Red Book frame number to binary `(M, S, F)`, clamping
/// at `99:59:74` so conversion never overflows.
#[must_use]
pub const fn frame_to_msf(frame: u32) -> (u8, u8, u8) {
    let clamped = if frame >= MAX_DISC_FRAMES {
        MAX_DISC_FRAMES - 1
    } else {
        frame
    };
    let f = (clamped % 75).to_le_bytes()[0];
    let total_secs = clamped / 75;
    let s = (total_secs % 60).to_le_bytes()[0];
    let m = (total_secs / 60).to_le_bytes()[0];
    (m, s, f)
}

const fn to_bcd(value: u8) -> u8 {
    let clamped = if value > 99 { 99 } else { value };
    ((clamped / 10) << 4) | (clamped % 10)
}

const fn valid_wire_sector_len(len: u16) -> bool {
    matches!(len, 2048 | 2336 | 2340 | 2352 | 2448)
}

/// Mechanism motion state of the MEI CD-ROM drive (`drive.rs` register map).
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum DriveMotion {
    /// Tray open; no disc or spindle active.
    Open = 0,
    /// Tray closed with no disc present.
    ClosedEmpty = 1,
    /// Tray closed with disc retained, spindle stopped (`0x03`).
    Stopped = 2,
    /// Tray closed, disc present, spindle up, idle/ready.
    Ready = 3,
    /// Active addressed sector read (`0x10`) staging into the 32 KiB buffer.
    Reading = 4,
    /// Active CD-DA audio position transport (`0x0E` / `0x0F`) at 75 frames/s.
    Playing = 5,
    /// Paused CD-DA audio position transport (`0x0D` pause), holding resume point.
    Paused = 6,
}

/// Scalar continuation for the native MEI CD-ROM drive (`TDRV` v3, path
/// `[5, 1, 0, 0]`).
///
/// Staged read sector bytes live in the companion 32 KiB `MemBlock` at
/// `([5, 1, 0, 0], key = 1)` (ADR-0026).
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "Independent hardware mechanism, poll, and transport latches"
)]
pub struct MeiDriveState {
    #[id(1)]
    pub door_closed: bool,
    #[id(2)]
    pub double_speed: bool,
    #[id(3)]
    pub poll_ctrl: u8,
    #[id(4)]
    pub attention: bool,
    #[id(5)]
    pub media_access: bool,
    #[id(6)]
    pub last_sense: u8,
    #[id(7)]
    pub cmd_buf: [u8; 7],
    #[id(8)]
    pub cmd_len: u8,
    #[id(9)]
    pub status_fifo: [u8; 32],
    #[id(10)]
    pub status_head: u8,
    #[id(11)]
    pub status_len: u8,
    #[id(12)]
    pub mode_pages: [[u8; 5]; 6],
    #[id(13)]
    pub media_generation: u32,
    #[id(14)]
    pub reply_ready_at: u64,
    #[id(15)]
    pub status_published: bool,
    #[id(16)]
    pub motion: DriveMotion,
    #[id(17)]
    pub disc_present: bool,
    #[id(18)]
    pub spindle_up: bool,
    #[id(19)]
    pub tray_locked: bool,
    #[id(20)]
    pub head_frame: u32,
    #[id(21)]
    pub data_head: u16,
    #[id(22)]
    pub data_len: u16,
    #[id(23)]
    pub data_generation: u32,
    #[id(24)]
    pub read_active: bool,
    #[id(25)]
    pub read_stalled: bool,
    #[id(26)]
    pub read_completion_pending: bool,
    #[id(27)]
    pub read_is_audio: bool,
    #[id(28)]
    pub read_next_frame: u32,
    #[id(29)]
    pub read_remaining: u32,
    #[id(30)]
    pub read_wire_sector_len: u16,
    #[id(31)]
    pub read_generation: u32,
    #[id(32)]
    pub next_sector_at: u64,
    #[id(33)]
    pub play_end_frame: u32,
    #[id(34)]
    pub play_next_sector_at: u64,
    #[id(35)]
    pub play_generation: u32,
    #[id(36)]
    pub pending_tray_op: u8,
    #[id(37)]
    pub pending_tray_at: u64,
    #[id(38)]
    pub read_overruns: u32,
}

impl MeiDriveState {
    /// Cold power-on state: closed drawer, native 2× speed capability (`mode_pages[3][0] = 0x80`),
    /// empty command/status/data FIFOs, and optional loaded spinning disc.
    #[must_use]
    pub const fn power_on(disc_present: bool) -> Self {
        let motion = if disc_present {
            DriveMotion::Ready
        } else {
            DriveMotion::ClosedEmpty
        };
        Self {
            door_closed: true,
            double_speed: true,
            poll_ctrl: 0,
            attention: false,
            media_access: true,
            last_sense: SENSE_OK,
            cmd_buf: [0; 7],
            cmd_len: 0,
            status_fifo: [0; 32],
            status_head: 0,
            status_len: 0,
            mode_pages: DEFAULT_MODE_PAGES,
            media_generation: 0,
            reply_ready_at: 0,
            status_published: false,
            motion,
            disc_present,
            spindle_up: disc_present,
            tray_locked: false,
            head_frame: PREGAP_FRAMES,
            data_head: 0,
            data_len: 0,
            data_generation: 0,
            read_active: false,
            read_stalled: false,
            read_completion_pending: false,
            read_is_audio: false,
            read_next_frame: 0,
            read_remaining: 0,
            read_wire_sector_len: 2048,
            read_generation: 0,
            next_sector_at: 0,
            play_end_frame: 0,
            play_next_sector_at: 0,
            play_generation: 0,
            pending_tray_op: TRAY_OP_NONE,
            pending_tray_at: 0,
            read_overruns: 0,
        }
    }

    /// Validates queue cursors, mechanism state coherence, speed consistency,
    /// buffer bounds, and generation fencing invariants.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if any cursor, motion combination,
    /// generation fence, or deadline is malformed.
    pub const fn validate(&self) -> Result<(), StateError> {
        if self.poll_ctrl > 0x0F
            || self.cmd_len > 7
            || self.status_head >= 32
            || self.status_len > 32
            || (self.status_published && self.status_len == 0)
            || (self.status_len > 0 && !self.status_published && self.reply_ready_at == u64::MAX)
            || self.double_speed != ((self.mode_pages[3][0] & 0x80) != 0)
            || self.head_frame >= MAX_DISC_FRAMES
            || self.data_head >= DRIVE_BUF_LEN_U16
            || self.data_len > DRIVE_BUF_LEN_U16
            || (self.data_len > 0 && self.data_generation != self.media_generation)
            || self.pending_tray_op > TRAY_OP_CLOSE_EMPTY
            || (self.pending_tray_op != TRAY_OP_NONE && self.pending_tray_at == u64::MAX)
        {
            return Err(StateError::InvalidScalar);
        }

        if let Err(err) = self.validate_motion() {
            return Err(err);
        }
        self.validate_transport()
    }

    const fn validate_motion(&self) -> Result<(), StateError> {
        let ok = match self.motion {
            DriveMotion::Open => !self.door_closed && !self.disc_present && !self.spindle_up,
            DriveMotion::ClosedEmpty => self.door_closed && !self.disc_present && !self.spindle_up,
            DriveMotion::Stopped => self.door_closed && self.disc_present && !self.spindle_up,
            DriveMotion::Ready
            | DriveMotion::Reading
            | DriveMotion::Playing
            | DriveMotion::Paused => self.door_closed && self.disc_present && self.spindle_up,
        };
        if !ok {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    const fn validate_transport(&self) -> Result<(), StateError> {
        if self.read_active {
            let valid_range = match self.read_next_frame.checked_add(self.read_remaining) {
                Some(end) => end <= MAX_DISC_FRAMES,
                None => false,
            };
            let valid_deadline =
                self.read_remaining == 0 || self.read_stalled || self.next_sector_at < u64::MAX;
            if !matches!(self.motion, DriveMotion::Reading)
                || self.read_generation != self.media_generation
                || !valid_wire_sector_len(self.read_wire_sector_len)
                || !valid_range
                || !valid_deadline
                || (self.read_stalled && self.read_remaining == 0)
                || (self.read_remaining == 0 && self.data_len == 0)
            {
                return Err(StateError::InvalidScalar);
            }
        } else if matches!(self.motion, DriveMotion::Reading)
            || self.read_stalled
            || self.read_completion_pending
            || self.read_remaining != 0
        {
            return Err(StateError::InvalidScalar);
        }

        if matches!(self.motion, DriveMotion::Playing | DriveMotion::Paused) {
            if self.play_generation != self.media_generation
                || self.play_end_frame > MAX_DISC_FRAMES
                || self.head_frame > self.play_end_frame
            {
                return Err(StateError::InvalidScalar);
            }
            if matches!(self.motion, DriveMotion::Playing) && self.play_next_sector_at == u64::MAX {
                return Err(StateError::InvalidScalar);
            }
        }
        Ok(())
    }

    /// Validates drive state against the mounted disc's presence and lead-out.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `disc_present` disagrees with
    /// mounted media or any frame cursor exceeds `lead_out`.
    pub const fn validate_with_disc(
        &self,
        has_disc: bool,
        lead_out: u32,
    ) -> Result<(), StateError> {
        if let Err(err) = self.validate() {
            return Err(err);
        }
        if !self.disc_present {
            return Ok(());
        }
        if !has_disc || lead_out <= PREGAP_FRAMES || lead_out >= MAX_DISC_FRAMES {
            return Err(StateError::InvalidScalar);
        }
        if self.head_frame >= lead_out {
            return Err(StateError::InvalidScalar);
        }
        if self.read_active {
            let valid_end = match self.read_next_frame.checked_add(self.read_remaining) {
                Some(end) => end <= lead_out,
                None => false,
            };
            if !valid_end {
                return Err(StateError::InvalidScalar);
            }
        }
        if matches!(self.motion, DriveMotion::Playing | DriveMotion::Paused)
            && self.play_end_frame > lead_out
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Native MEI CD-ROM drive attached at XBUS unit 0 (`drive.rs` notes 1–9).
pub struct MeiDrive {
    state: MeiDriveState,
    disc: Option<TdoDisc>,
    cd_speed: TdoCdSpeed,
}

impl MeiDrive {
    /// Initializes a cold closed, empty MEI drive at native speed.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            state: MeiDriveState::power_on(false),
            disc: None,
            cd_speed: TdoCdSpeed::Native,
        }
    }

    /// Initializes a cold closed MEI drive with `disc` loaded and spinning at native speed.
    #[must_use]
    pub fn power_on_with_disc(disc: TdoDisc) -> Self {
        Self {
            state: MeiDriveState::power_on(true),
            disc: Some(disc),
            cd_speed: TdoCdSpeed::Native,
        }
    }

    /// Initializes a cold closed MEI drive with optional `disc` and `cd_speed`.
    #[must_use]
    pub fn power_on_with_speed(disc: Option<TdoDisc>, cd_speed: TdoCdSpeed) -> Self {
        Self {
            state: MeiDriveState::power_on(disc.is_some()),
            disc,
            cd_speed,
        }
    }

    /// Constructs a drive from validated scalar state and optional disc backing at native speed.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `state` violates queue, cursor,
    /// generation, or disc-extent invariants.
    pub fn from_state(state: MeiDriveState, disc: Option<TdoDisc>) -> Result<Self, StateError> {
        Self::from_state_with_speed(state, disc, TdoCdSpeed::Native)
    }

    /// Constructs a drive from validated scalar state, optional disc backing, and `cd_speed`.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `state` violates queue, cursor,
    /// generation, or disc-extent invariants.
    pub fn from_state_with_speed(
        state: MeiDriveState,
        disc: Option<TdoDisc>,
        cd_speed: TdoCdSpeed,
    ) -> Result<Self, StateError> {
        let (has_disc, lead_out) = disc
            .as_ref()
            .map_or((false, 0), |mounted| (true, mounted.lead_out()));
        state.validate_with_disc(has_disc, lead_out)?;
        Ok(Self {
            state,
            disc,
            cd_speed,
        })
    }

    /// Returns the construction-bound CD-ROM data speed policy.
    #[must_use]
    pub const fn cd_speed(&self) -> TdoCdSpeed {
        self.cd_speed
    }

    /// Passive read of whether bounded 32 KiB buffer backpressure is currently active.
    #[must_use]
    pub const fn peek_read_stalled(&self) -> bool {
        self.state.read_stalled
    }

    /// Passive read of cumulative bounded-buffer overrun / backpressure stall events.
    #[must_use]
    pub const fn peek_read_overruns(&self) -> u32 {
        self.state.read_overruns
    }

    /// Replaces drive scalar state after validating against the current disc.
    ///
    /// # Errors
    /// Propagates [`StateError::InvalidScalar`] if `state` is invalid.
    pub fn load_state(&mut self, state: MeiDriveState) -> Result<(), StateError> {
        let (has_disc, lead_out) = self
            .disc
            .as_ref()
            .map_or((false, 0), |mounted| (true, mounted.lead_out()));
        state.validate_with_disc(has_disc, lead_out)?;
        self.state = state;
        Ok(())
    }

    /// Returns the complete drive scalar state.
    #[must_use]
    pub const fn state(&self) -> &MeiDriveState {
        &self.state
    }

    /// Returns the mounted disc, if any.
    #[must_use]
    pub const fn disc(&self) -> Option<&TdoDisc> {
        self.disc.as_ref()
    }

    /// Passive read of unread status FIFO byte count.
    #[must_use]
    pub const fn peek_status_len(&self) -> u8 {
        self.state.status_len
    }

    /// Passive read of unread staged data FIFO byte count.
    #[must_use]
    pub const fn peek_data_len(&self) -> u16 {
        self.state.data_len
    }

    /// Passive read of the current media generation counter.
    #[must_use]
    pub const fn peek_media_generation(&self) -> u32 {
        self.state.media_generation
    }

    /// Passive read of the current optical head frame.
    #[must_use]
    pub const fn peek_head_frame(&self) -> u32 {
        self.state.head_frame
    }

    /// Passive read of the current mechanism motion state.
    #[must_use]
    pub const fn peek_motion(&self) -> DriveMotion {
        self.state.motion
    }

    /// Passive read of the active speed mode (`true` = 2×, `false` = 1×).
    #[must_use]
    pub const fn peek_double_speed(&self) -> bool {
        self.state.double_speed
    }

    /// Passive read of whether the door is closed.
    #[must_use]
    pub const fn peek_door_closed(&self) -> bool {
        self.state.door_closed
    }

    /// Passive read of whether a disc is present in the closed tray.
    #[must_use]
    pub const fn peek_disc_present(&self) -> bool {
        self.state.disc_present
    }

    /// Passive read of whether the spindle is up to speed.
    #[must_use]
    pub const fn peek_spindle_up(&self) -> bool {
        self.state.spindle_up
    }

    /// Passive read of the latched sense code without consuming it.
    #[must_use]
    pub const fn peek_last_sense(&self) -> u8 {
        self.state.last_sense
    }

    /// Passive read of the drive's media-access (`MDAFF`) latch without side effects.
    #[must_use]
    pub const fn peek_media_access(&self) -> bool {
        self.state.media_access
    }

    /// Schedules a host tray operation (`TRAY_OP_OPEN`, `TRAY_OP_CLOSE`, or
    /// `TRAY_OP_CLOSE_EMPTY`) to apply in ADR-0026 Step 1 at tick `at`.
    pub fn schedule_tray_op(&mut self, op: u8, at: u64) {
        if op <= TRAY_OP_CLOSE_EMPTY && at < u64::MAX {
            self.state.pending_tray_op = op;
            self.state.pending_tray_at = at;
        }
    }

    /// Replaces the staged disc while the tray is physically open. Returns
    /// `false` without mutating state if the tray is currently closed.
    #[must_use]
    pub fn replace_disc_while_open(&mut self, disc: Option<TdoDisc>) -> bool {
        if self.state.door_closed {
            return false;
        }
        self.disc = disc;
        true
    }

    /// Opens the tray immediately, incrementing `media_generation` and
    /// invalidating all unread data, pending optical acquisition, and playback.
    pub fn open_tray_now(&mut self) {
        self.cancel_transfer();
        self.state.media_generation = self.state.media_generation.wrapping_add(1);
        self.state.door_closed = false;
        self.state.disc_present = false;
        self.state.spindle_up = false;
        self.state.tray_locked = false;
        self.state.motion = DriveMotion::Open;
        self.state.media_access = true;
        self.state.attention = true;
        self.state.last_sense = SENSE_DISC_ABSENT;
    }

    /// Closes the tray immediately, incrementing `media_generation` and
    /// cancelling any old transfer. When `force_empty` is `true` or no disc is
    /// staged, disc presence and spindle stay clear (`drive.rs` note 9).
    pub fn close_tray_now(&mut self, force_empty: bool) {
        self.cancel_transfer();
        self.state.media_generation = self.state.media_generation.wrapping_add(1);
        self.state.door_closed = true;
        self.state.media_access = true;
        self.state.attention = true;
        self.state.head_frame = PREGAP_FRAMES;
        if !force_empty && self.disc.is_some() {
            self.state.disc_present = true;
            self.state.spindle_up = true;
            self.state.motion = DriveMotion::Ready;
            self.state.last_sense = SENSE_MEDIA_CHANGED;
        } else {
            self.state.disc_present = false;
            self.state.spindle_up = false;
            self.state.motion = DriveMotion::ClosedEmpty;
            self.state.last_sense = SENSE_DISC_ABSENT;
        }
    }

    /// Resets the drive's transport on CLIO `EXPRST` assertion while preserving
    /// physical door and mounted media state.
    pub fn bus_reset(&mut self) {
        self.reset_transport();
        self.state.last_sense = SENSE_RESET;
    }

    fn reset_transport(&mut self) {
        self.cancel_transfer();
        self.clear_status();
        self.state.cmd_len = 0;
        self.state.attention = false;
        self.state.last_sense = SENSE_OK;
        self.state.mode_pages = DEFAULT_MODE_PAGES;
        self.state.double_speed = true;
        self.state.read_overruns = 0;
    }

    /// Latches media access when XBUS or local reset releases the drive.
    pub fn latch_media_access(&mut self) {
        self.state.media_access = true;
    }

    /// Deadline of the next scheduled host tray event, if any (ADR-0026 step 1).
    #[must_use]
    pub const fn next_tray_event(&self) -> Option<u64> {
        if self.state.pending_tray_op == TRAY_OP_NONE {
            None
        } else {
            Some(self.state.pending_tray_at)
        }
    }

    /// Applies any scheduled host tray change due at `at` (ADR-0026 step 1).
    /// Returns `true` when a tray transition fired.
    pub fn apply_due_tray(&mut self, at: u64) -> bool {
        let op = self.state.pending_tray_op;
        if op == TRAY_OP_NONE || self.state.pending_tray_at > at {
            return false;
        }
        self.state.pending_tray_op = TRAY_OP_NONE;
        self.state.pending_tray_at = 0;
        match op {
            TRAY_OP_OPEN => self.open_tray_now(),
            TRAY_OP_CLOSE => self.close_tray_now(false),
            TRAY_OP_CLOSE_EMPTY => self.close_tray_now(true),
            _ => return false,
        }
        true
    }

    /// Earliest deadline among unpublished status replies, optical sector
    /// arrivals, and CD-DA playback position ticks (ADR-0026 step 3).
    #[must_use]
    pub const fn next_publication(&self) -> Option<u64> {
        let mut earliest: Option<u64> = None;
        if self.state.status_len > 0 && !self.state.status_published {
            earliest = Some(self.state.reply_ready_at);
        }
        if self.state.read_active && !self.state.read_stalled && self.state.read_remaining > 0 {
            earliest = Some(min_deadline(earliest, self.state.next_sector_at));
        }
        if matches!(self.state.motion, DriveMotion::Playing) {
            earliest = Some(min_deadline(earliest, self.state.play_next_sector_at));
        }
        earliest
    }

    /// Publishes due status replies, acquires due optical sectors into the
    /// 32 KiB buffer (respecting backpressure and generation fencing), and
    /// advances CD-DA playback on the exact 75 sectors/s grid (ADR-0026 step 3).
    pub fn publish_due(&mut self, at: u64, buf: &mut MemBlock, timebase: TdoTimebase) {
        if self.state.status_len > 0
            && !self.state.status_published
            && self.state.reply_ready_at <= at
        {
            self.state.status_published = true;
        }

        if self.state.read_active
            && !self.state.read_stalled
            && self.state.read_remaining > 0
            && self.state.next_sector_at <= at
        {
            self.acquire_one_sector(at, buf, timebase);
        }

        if matches!(self.state.motion, DriveMotion::Playing) && self.state.play_next_sector_at <= at
        {
            self.advance_play_sector(at, timebase);
        }
    }

    fn acquire_one_sector(&mut self, at: u64, buf: &mut MemBlock, timebase: TdoTimebase) {
        if self.state.read_generation != self.state.media_generation
            || !self.state.door_closed
            || !self.state.disc_present
            || !self.state.spindle_up
        {
            self.cancel_transfer();
            return;
        }
        let wire_len = usize::from(self.state.read_wire_sector_len);
        let free = DRIVE_BUF_LEN.saturating_sub(usize::from(self.state.data_len));
        if free < wire_len {
            // Bounded backpressure: retain unread sectors without overwrite and record overrun.
            self.state.read_stalled = true;
            self.state.read_overruns = self.state.read_overruns.saturating_add(1);
            return;
        }
        let frame_idx = self.state.read_next_frame;
        let mut frame = Frame::default();
        let Some(disc) = self.disc.as_ref() else {
            self.fail_active_read(at, SENSE_DISC_ABSENT);
            return;
        };
        if disc.read_frame(frame_idx, &mut frame).is_err() {
            self.fail_active_read(at, SENSE_UNRECOVERED_READ);
            return;
        }
        let is_data_track = disc
            .track_for_frame(frame_idx)
            .is_some_and(|(_, track)| track.data);
        self.push_sector_bytes(buf, &frame, wire_len, is_data_track);
        self.state.data_generation = self.state.media_generation;
        self.state.head_frame = frame_idx;
        self.state.read_next_frame = frame_idx.saturating_add(1);
        self.state.read_remaining -= 1;

        if self.state.read_remaining > 0 {
            let next_is_audio = self
                .disc
                .as_ref()
                .and_then(|d| d.track_for_frame(self.state.read_next_frame))
                .is_some_and(|(_, track)| !track.data);
            self.state.read_is_audio = next_is_audio;
            let period = self.optical_sector_period(next_is_audio, timebase);
            self.state.next_sector_at = at.saturating_add(period);
        } else {
            self.state.next_sector_at = 0;
        }
    }

    fn fail_active_read(&mut self, at: u64, sense: u8) {
        self.cancel_transfer();
        self.state.last_sense = sense;
        let s = self.status_byte(true);
        self.stage_reply(&[0x10, s], at);
        self.state.status_published = true;
    }

    fn push_sector_bytes(
        &mut self,
        buf: &mut MemBlock,
        frame: &Frame,
        wire_len: usize,
        is_data_track: bool,
    ) {
        match wire_len {
            2048 => {
                let slice = if is_data_track {
                    &frame.raw[16..2064]
                } else {
                    &frame.raw[..2048]
                };
                self.push_ring(buf, slice);
            }
            2336 => self.push_ring(buf, &frame.raw[16..2352]),
            2340 => self.push_ring(buf, &frame.raw[12..2352]),
            2352 => self.push_ring(buf, &frame.raw),
            2448 => {
                self.push_ring(buf, &frame.raw);
                self.push_ring(buf, &frame.subcode);
            }
            _ => {}
        }
    }

    fn push_ring(&mut self, buf: &mut MemBlock, src: &[u8]) {
        let len = src.len();
        if len == 0 {
            return;
        }
        let tail =
            (usize::from(self.state.data_head) + usize::from(self.state.data_len)) & DRIVE_BUF_MASK;
        let first = len.min(DRIVE_BUF_LEN - tail);
        assert!(buf.write(tail, &src[..first]));
        if first < len {
            assert!(buf.write(0, &src[first..]));
        }
        let next_len = usize::from(self.state.data_len) + len;
        self.state.data_len = u16::try_from(next_len).unwrap_or(u16::MAX);
    }

    fn advance_play_sector(&mut self, at: u64, timebase: TdoTimebase) {
        if self.state.play_generation != self.state.media_generation
            || !self.state.door_closed
            || !self.state.disc_present
            || !self.state.spindle_up
        {
            self.cancel_transfer();
            return;
        }
        let next = self.state.head_frame.saturating_add(1);
        let lead_out = self
            .disc
            .as_ref()
            .map_or(PREGAP_FRAMES + 1, TdoDisc::lead_out);
        if next >= self.state.play_end_frame || next >= lead_out {
            self.state.head_frame = self.state.play_end_frame.min(lead_out).saturating_sub(1);
            self.state.motion = DriveMotion::Ready;
            self.state.play_next_sector_at = 0;
        } else {
            self.state.head_frame = next;
            self.state.play_next_sector_at = at.saturating_add(timebase.sector_75());
        }
    }

    /// Returns whether valid data bytes for the active media generation are
    /// ready for host consumption (PIO or XBUS DMA).
    #[must_use]
    pub const fn data_valid(&self) -> bool {
        if self.state.data_len == 0 || self.state.data_generation != self.state.media_generation {
            return false;
        }
        let chunk_sectors = self.state.mode_pages[4][0];
        if chunk_sectors == 0 || self.state.read_remaining == 0 || self.state.read_stalled {
            return true;
        }
        let [w_lo, w_hi] = self.state.read_wire_sector_len.to_le_bytes();
        let [d_lo, d_hi] = self.state.data_len.to_le_bytes();
        let sectors = u32::from_le_bytes([chunk_sectors, 0, 0, 0]);
        let wire_len = u32::from_le_bytes([w_lo, w_hi, 0, 0]);
        let data_len = u32::from_le_bytes([d_lo, d_hi, 0, 0]);
        let threshold = sectors.saturating_mul(wire_len);
        data_len >= threshold
    }

    /// Number of staged unread bytes currently eligible for XBUS DMA under
    /// `expected_gen`. Returns `0` if `expected_gen` was fenced by a media change.
    #[must_use]
    pub const fn dma_ready_bytes(&self, expected_gen: u32) -> u16 {
        if self.local_reset_held()
            || expected_gen != self.state.media_generation
            || self.state.data_generation != self.state.media_generation
        {
            return 0;
        }
        self.state.data_len
    }

    /// Side-effect-free peek of the drive's poll register byte.
    #[must_use]
    pub const fn peek_poll(&self) -> u8 {
        let mut poll = self.state.poll_ctrl & 0x0F;
        if self.state.status_published && self.state.status_len > 0 {
            poll |= POLL_STAT_VALID;
        }
        if self.data_valid() {
            poll |= POLL_DATA_VALID;
        }
        if self.state.media_access {
            poll |= POLL_MEDIA_ACCESS;
        }
        poll
    }

    /// Reads the poll byte without altering flags (`drive.rs` note 2).
    #[must_use]
    pub const fn read_poll(&self) -> u8 {
        self.peek_poll()
    }

    /// Writes poll enables and the local reset level. Bit 7 acknowledges
    /// the prior media-access latch before a falling edge on bit 3 latches
    /// a fresh media-access event, even when both occur in one write.
    pub fn write_poll(&mut self, value: u8) {
        let was_in_reset = self.local_reset_held();
        self.state.poll_ctrl = value & 0x0F;
        if value & POLL_MEDIA_ACCESS != 0 {
            self.state.media_access = false;
        }
        match (was_in_reset, self.local_reset_held()) {
            (false, true) => self.reset_transport(),
            (true, false) => self.latch_media_access(),
            _ => {}
        }
    }

    /// Whether the host holds the drive in local reset, which discards commands.
    pub(super) const fn local_reset_held(&self) -> bool {
        self.state.poll_ctrl & POLL_RESET_CTL != 0
    }

    /// Returns whether the drive asserts XBUS `EXINT`.
    #[must_use]
    pub const fn irq_asserted(&self) -> bool {
        let stat_ready = self.state.status_published && self.state.status_len > 0;
        let stat_irq = (self.state.poll_ctrl & POLL_STAT_EN != 0) && stat_ready;
        let data_irq = (self.state.poll_ctrl & POLL_DATA_EN != 0) && self.data_valid();
        !self.local_reset_held() && (stat_irq || data_irq)
    }

    /// Pops one published reply byte from the status FIFO (`drive.rs` note 2).
    /// Empty FIFO reads return `0` and leave device state unchanged.
    #[must_use]
    pub fn read_status(&mut self) -> u8 {
        if self.local_reset_held() || !self.state.status_published || self.state.status_len == 0 {
            return 0;
        }
        let head = usize::from(self.state.status_head);
        let byte = self.state.status_fifo[head];
        self.state.status_head = (self.state.status_head + 1) & 31;
        self.state.status_len -= 1;
        if self.state.status_len == 0 {
            self.state.status_published = false;
        }
        byte
    }

    /// Pops one data byte from the 32 KiB sector FIFO via programmed I/O
    /// (`0x05C0..=0x05FF`), sharing the exact same byte stream as XBUS DMA.
    /// Empty FIFO reads return `0` and leave device state unchanged.
    #[must_use]
    pub fn read_data_pio(&mut self, buf: &MemBlock, timing: DriveTiming) -> u8 {
        if self.dma_ready_bytes(self.state.media_generation) == 0 {
            return 0;
        }
        let head = usize::from(self.state.data_head);
        let byte = buf.bytes()[head];
        self.state.data_head = u16::try_from((head + 1) & DRIVE_BUF_MASK).unwrap_or(0);
        self.state.data_len -= 1;
        self.on_data_drained(timing);
        byte
    }

    /// Pops up to `max_bytes` (`1..=4`) from the 32 KiB sector FIFO for one
    /// XBUS DMA beat, fenced by `expected_gen`. Returns `None` if fenced or if
    /// fewer than `max_bytes` are currently ready while optical acquisition is
    /// still in progress.
    pub fn pop_dma_beat(
        &mut self,
        buf: &MemBlock,
        max_bytes: usize,
        expected_gen: u32,
        timing: DriveTiming,
    ) -> Option<([u8; 4], usize)> {
        let avail = usize::from(self.dma_ready_bytes(expected_gen));
        let want = max_bytes.min(4);
        if want == 0 || avail == 0 {
            return None;
        }
        if avail < want && self.state.read_remaining > 0 {
            return None;
        }
        let take = avail.min(want);
        let mut out = [0u8; 4];
        let mut head = usize::from(self.state.data_head);
        let bytes = buf.bytes();
        for slot in &mut out[..take] {
            *slot = bytes[head];
            head = (head + 1) & DRIVE_BUF_MASK;
        }
        self.state.data_head = u16::try_from(head).unwrap_or(0);
        self.state.data_len -= u16::try_from(take).unwrap_or(0);
        self.on_data_drained(timing);
        Some((out, take))
    }

    fn on_data_drained(&mut self, timing: DriveTiming) {
        if self.state.read_active && self.state.read_stalled && self.state.read_remaining > 0 {
            let free = DRIVE_BUF_LEN.saturating_sub(usize::from(self.state.data_len));
            if free >= usize::from(self.state.read_wire_sector_len) {
                self.state.read_stalled = false;
                let period = self.optical_sector_period(self.state.read_is_audio, timing.timebase);
                self.state.next_sector_at = timing.now.saturating_add(period);
            }
        }
        if self.state.read_active
            && self.state.read_remaining == 0
            && self.state.data_len == 0
            && self.state.read_completion_pending
        {
            self.state.read_active = false;
            self.state.read_completion_pending = false;
            self.state.motion = DriveMotion::Ready;
            let s = self.status_byte(false);
            self.stage_reply(&[0x10, s], timing.now.saturating_add(timing.bus_period));
        }
    }

    /// Pushes one command byte from CLIO's `CMDSTAT` write window.
    ///
    /// Single-byte abort (`0x08`) executes immediately; all other MEI commands
    /// execute once 7 bytes (opcode + 6 arguments) have been collected.
    pub fn write_command(&mut self, byte: u8, timing: DriveTiming) {
        if self.local_reset_held() {
            return;
        }
        if self.state.cmd_len == 0 && byte == 0x08 {
            self.cancel_transfer();
            self.clear_status();
            let status = self.status_byte(false);
            self.stage_reply(
                &[0x08, status],
                timing.now.saturating_add(timing.bus_period),
            );
            return;
        }
        let idx = usize::from(self.state.cmd_len);
        if idx < 7 {
            self.state.cmd_buf[idx] = byte;
            self.state.cmd_len += 1;
        }
        if self.state.cmd_len == 7 {
            let cmd = self.state.cmd_buf;
            self.state.cmd_len = 0;
            self.execute_command(cmd, timing);
        }
    }

    fn execute_command(&mut self, cmd: [u8; 7], timing: DriveTiming) {
        self.clear_status();
        let ready_at = timing.now.saturating_add(timing.bus_period);
        match cmd[0] {
            0x01 => self.exec_seek(cmd, ready_at),
            0x02..=0x07 | 0x09..=0x0C => self.exec_control(cmd, ready_at),
            0x0D..=0x0F => self.exec_audio_play(cmd, timing, ready_at),
            0x10 => self.exec_read(cmd, timing, ready_at),
            0x80 | 0x82..=0x8E => self.exec_query(cmd, ready_at),
            0x11 => self.stage_error(0x11, SENSE_ILLEGAL_REQ, ready_at),
            op => self.stage_error(op, SENSE_CMD_ERR, ready_at),
        }
    }

    fn exec_control(&mut self, cmd: [u8; 7], ready_at: u64) {
        let op = cmd[0];
        match op {
            0x02 => {
                if !self.state.door_closed || !self.state.disc_present {
                    self.stage_error(0x02, SENSE_DISC_ABSENT, ready_at);
                    return;
                }
                self.state.spindle_up = true;
                if matches!(self.state.motion, DriveMotion::Stopped) {
                    self.state.motion = DriveMotion::Ready;
                }
                let s = self.status_byte(false);
                self.stage_reply(&[0x02, s], ready_at);
            }
            0x03 => {
                if !self.state.door_closed || !self.state.disc_present {
                    self.stage_error(0x03, SENSE_DISC_ABSENT, ready_at);
                    return;
                }
                self.cancel_transfer();
                self.state.spindle_up = false;
                self.state.motion = DriveMotion::Stopped;
                let s = self.status_byte(false);
                self.stage_reply(&[0x03, s], ready_at);
            }
            0x04 | 0x05 => {
                let s = self.status_byte(false);
                self.stage_reply(&[op, s], ready_at);
            }
            0x06 => {
                // Provisional choice tied to U-1062/U-1064: reject software eject while 0x0C lock is active.
                if self.state.tray_locked {
                    self.stage_error(0x06, SENSE_ILLEGAL_REQ, ready_at);
                    return;
                }
                self.open_tray_now();
                let s = self.status_byte(false);
                self.stage_reply(&[0x06, s], ready_at);
            }
            0x07 => {
                self.close_tray_now(false);
                let s = self.status_byte(false);
                self.stage_reply(&[0x07, s], ready_at);
            }
            0x09 => self.exec_set_mode_page(cmd, ready_at),
            0x0A => {
                self.cancel_transfer();
                self.state.cmd_len = 0;
                self.state.last_sense = SENSE_RESET;
                self.state.attention = false;
                let s = self.status_byte(false);
                self.stage_reply(&[0x0A, s], ready_at);
            }
            0x0B => {
                self.cancel_transfer();
                let s = self.status_byte(false);
                self.stage_reply(&[0x0B, s], ready_at);
            }
            0x0C => {
                if cmd[1] > 1 {
                    self.stage_error(0x0C, SENSE_CMD_FIELD, ready_at);
                    return;
                }
                self.state.tray_locked = cmd[1] != 0;
                let s = self.status_byte(false);
                self.stage_reply(&[0x0C, s], ready_at);
            }
            _ => self.stage_error(op, SENSE_CMD_ERR, ready_at),
        }
    }

    fn exec_set_mode_page(&mut self, cmd: [u8; 7], ready_at: u64) {
        let page = usize::from(cmd[1]);
        if page >= 6 {
            self.stage_error(0x09, SENSE_ILLEGAL_REQ, ready_at);
            return;
        }
        if page == 0 {
            let requested = u16::from_be_bytes([cmd[3], cmd[4]]);
            if requested != 0 && !valid_wire_sector_len(requested) {
                self.stage_error(0x09, SENSE_CMD_FIELD, ready_at);
                return;
            }
        }
        let streaming_cdda = self.state.motion == DriveMotion::Playing
            || (self.state.read_active && self.state.read_is_audio);
        if page != 3 || !streaming_cdda {
            self.cancel_transfer();
        }
        self.state.mode_pages[page].copy_from_slice(&cmd[2..7]);
        if page == 3 {
            self.state.double_speed = (cmd[2] & 0x80) != 0;
        }
        let s = self.status_byte(false);
        self.stage_reply(&[0x09, s], ready_at);
    }

    fn exec_seek(&mut self, cmd: [u8; 7], ready_at: u64) {
        let Some(lead_out) = self.require_spinning_lead_out(0x01, ready_at) else {
            return;
        };
        let target = match cmd[1] {
            0x00 => {
                let lba = (u32::from(cmd[2]) << 16) | (u32::from(cmd[3]) << 8) | u32::from(cmd[4]);
                lba.checked_add(PREGAP_FRAMES)
            }
            0x02 => msf_to_frame(cmd[2], cmd[3], cmd[4]),
            _ => {
                self.stage_error(0x01, SENSE_CMD_FIELD, ready_at);
                return;
            }
        };
        let Some(frame) = target else {
            self.stage_error(0x01, SENSE_ADDRESS, ready_at);
            return;
        };
        if frame >= lead_out {
            self.stage_error(0x01, SENSE_END_OF_RANGE, ready_at);
            return;
        }
        self.cancel_transfer();
        self.state.head_frame = frame;
        let s = self.status_byte(false);
        self.stage_reply(&[0x01, s], ready_at);
    }

    fn exec_audio_play(&mut self, cmd: [u8; 7], timing: DriveTiming, ready_at: u64) {
        let op = cmd[0];
        let Some(lead_out) = self.require_spinning_lead_out(op, ready_at) else {
            return;
        };
        match op {
            0x0D => match cmd[1] {
                0x00 => {
                    if matches!(self.state.motion, DriveMotion::Playing) {
                        self.state.motion = DriveMotion::Paused;
                        self.state.play_next_sector_at = 0;
                    }
                    let s = self.status_byte(false);
                    self.stage_reply(&[0x0D, s], ready_at);
                }
                0x80 => {
                    if matches!(self.state.motion, DriveMotion::Paused) {
                        self.state.motion = DriveMotion::Playing;
                        self.state.play_next_sector_at =
                            timing.now.saturating_add(timing.timebase.sector_75());
                    }
                    let s = self.status_byte(false);
                    self.stage_reply(&[0x0D, s], ready_at);
                }
                _ => self.stage_error(0x0D, SENSE_CMD_FIELD, ready_at),
            },
            0x0E => {
                if cmd[1..7] == [0; 6] {
                    self.cancel_transfer();
                    let s = self.status_byte(false);
                    self.stage_reply(&[0x0E, s], ready_at);
                    return;
                }
                let Some(start) = msf_to_frame(cmd[1], cmd[2], cmd[3]) else {
                    self.stage_error(0x0E, SENSE_ADDRESS, ready_at);
                    return;
                };
                let end = if cmd[4..7] == [0xFF, 0xFF, 0xFF] {
                    lead_out
                } else {
                    let Some(parsed) = msf_to_frame(cmd[4], cmd[5], cmd[6]) else {
                        self.stage_error(0x0E, SENSE_ADDRESS, ready_at);
                        return;
                    };
                    parsed
                };
                if start >= lead_out || end > lead_out || start > end {
                    self.stage_error(0x0E, SENSE_END_OF_RANGE, ready_at);
                    return;
                }
                self.start_play_range(start, end, timing);
                let s = self.status_byte(false);
                self.stage_reply(&[0x0E, s], ready_at);
            }
            0x0F => {
                let Some(disc) = self.disc.as_ref() else {
                    self.stage_error(0x0F, SENSE_DISC_ABSENT, ready_at);
                    return;
                };
                let start_trk = cmd[1];
                let end_trk = cmd[3];
                let count = disc.track_count();
                if start_trk == 0 || end_trk == 0 || start_trk > end_trk || end_trk > count {
                    self.stage_error(0x0F, SENSE_ADDRESS, ready_at);
                    return;
                }
                let start = disc.tracks()[usize::from(start_trk - 1)].index_one;
                let end = disc
                    .tracks()
                    .get(usize::from(end_trk))
                    .map_or(lead_out, |next| next.start);
                self.start_play_range(start, end, timing);
                let s = self.status_byte(false);
                self.stage_reply(&[0x0F, s], ready_at);
            }
            _ => self.stage_error(op, SENSE_CMD_ERR, ready_at),
        }
    }

    fn start_play_range(&mut self, start: u32, end: u32, timing: DriveTiming) {
        self.cancel_transfer();
        self.state.head_frame = start;
        if start == end {
            self.state.motion = DriveMotion::Ready;
            return;
        }
        self.state.play_end_frame = end;
        self.state.play_generation = self.state.media_generation;
        self.state.play_next_sector_at = timing.now.saturating_add(timing.timebase.sector_75());
        self.state.motion = DriveMotion::Playing;
    }

    fn exec_read(&mut self, cmd: [u8; 7], timing: DriveTiming, ready_at: u64) {
        let Some(lead_out) = self.require_spinning_lead_out(0x10, ready_at) else {
            return;
        };
        let Some(start) = msf_to_frame(cmd[1], cmd[2], cmd[3]) else {
            self.stage_error(0x10, SENSE_ADDRESS, ready_at);
            return;
        };
        let count = (u32::from(cmd[4]) << 16) | (u32::from(cmd[5]) << 8) | u32::from(cmd[6]);
        if count == 0 {
            if start >= lead_out {
                self.stage_error(0x10, SENSE_END_OF_RANGE, ready_at);
                return;
            }
            self.cancel_transfer();
            self.state.head_frame = start;
            let s = self.status_byte(false);
            self.stage_reply(&[0x10, s], ready_at);
            return;
        }
        let end_ok = start.checked_add(count).is_some_and(|end| end <= lead_out);
        if !end_ok {
            self.stage_error(0x10, SENSE_END_OF_RANGE, ready_at);
            return;
        }
        let is_audio = self
            .disc
            .as_ref()
            .and_then(|disc| disc.track_for_frame(start))
            .is_some_and(|(_, track)| !track.data);
        let wire_len = self.effective_wire_sector_len(is_audio);

        self.cancel_transfer();
        self.state.motion = DriveMotion::Reading;
        self.state.read_active = true;
        self.state.read_stalled = false;
        self.state.read_completion_pending = true;
        self.state.read_is_audio = is_audio;
        self.state.read_next_frame = start;
        self.state.read_remaining = count;
        self.state.read_wire_sector_len = wire_len;
        self.state.read_generation = self.state.media_generation;
        self.state.data_generation = self.state.media_generation;
        let period = self.optical_sector_period(is_audio, timing.timebase);
        self.state.next_sector_at = timing.now.saturating_add(period);
    }

    fn exec_query(&mut self, cmd: [u8; 7], ready_at: u64) {
        match cmd[0] {
            0x80 => {
                let s = self.status_byte(false);
                self.stage_reply(&[0x80, 0xAA, 0x55, s], ready_at);
            }
            0x82 => {
                let sense = self.state.last_sense;
                self.state.last_sense = SENSE_OK;
                let s = self.status_byte(false);
                self.stage_reply(
                    &[
                        0x82, sense, sense, sense, sense, sense, sense, sense, sense, s,
                    ],
                    ready_at,
                );
            }
            0x83 => {
                let s = self.status_byte(false);
                self.stage_reply(
                    &[
                        0x83, 0x00, 0x10, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, s,
                    ],
                    ready_at,
                );
            }
            0x84 => {
                let page = usize::from(cmd[1]);
                if page < 6 {
                    let p = self.state.mode_pages[page];
                    let s = self.status_byte(false);
                    self.stage_reply(&[0x84, p[0], p[1], p[2], s], ready_at);
                } else {
                    self.stage_error(0x84, SENSE_ILLEGAL_REQ, ready_at);
                }
            }
            0x85 => self.exec_capacity(ready_at),
            0x87 => self.exec_sub_q(ready_at),
            0x8A => {
                if self.require_spinning_lead_out(0x8A, ready_at).is_none() {
                    return;
                }
                let s = self.status_byte(false);
                self.stage_reply(&[0x8A, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, s], ready_at);
            }
            0x8B => self.exec_disc_data(ready_at),
            0x8C => self.exec_toc_entry(cmd[2], ready_at),
            0x8D => self.exec_session_info(ready_at),
            op @ (0x86 | 0x88 | 0x89) => {
                if self.require_spinning_lead_out(op, ready_at).is_none() {
                    return;
                }
                self.stage_error(op, SENSE_ILLEGAL_REQ, ready_at);
            }
            0x8E => self.stage_error(0x8E, SENSE_ILLEGAL_REQ, ready_at),
            op => self.stage_error(op, SENSE_CMD_ERR, ready_at),
        }
    }

    fn exec_capacity(&mut self, ready_at: u64) {
        let Some(lead_out) = self.require_spinning_lead_out(0x85, ready_at) else {
            return;
        };
        let (m, s_sec, f) = frame_to_msf(lead_out);
        let status = self.status_byte(false);
        self.stage_reply(&[0x85, 0x00, m, s_sec, f, 0x00, 0x00, status], ready_at);
    }

    fn exec_sub_q(&mut self, ready_at: u64) {
        if self.require_spinning_lead_out(0x87, ready_at).is_none() {
            return;
        }
        let Some(disc) = self.disc.as_ref() else {
            self.stage_error(0x87, SENSE_DISC_ABSENT, ready_at);
            return;
        };
        let head = self.state.head_frame;
        let Some((trk_num, track)) = disc.track_for_frame(head) else {
            self.stage_error(0x87, SENSE_TOC_UNREADABLE, ready_at);
            return;
        };
        // drive.rs note 6: tagged 12-byte position Q reply with control/ADR
        // (`0x41` data / `0x01` audio), BCD track, BCD index, binary abs MSF,
        // binary rel MSF (pregap countdown under index 0), and status S.
        let ctrl_adr = if track.data { 0x41 } else { 0x01 };
        let (bcd_index, rel_frames) = if head < track.index_one {
            (0x00, track.index_one - head)
        } else {
            (0x01, head - track.index_one)
        };
        let (abs_m, abs_s, abs_f) = frame_to_msf(head);
        let (rel_m, rel_s, rel_f) = frame_to_msf(rel_frames);
        let status = self.status_byte(false);
        self.stage_reply(
            &[
                0x87,
                0x00,
                ctrl_adr,
                to_bcd(trk_num),
                bcd_index,
                abs_m,
                abs_s,
                abs_f,
                rel_m,
                rel_s,
                rel_f,
                status,
            ],
            ready_at,
        );
    }

    fn exec_disc_data(&mut self, ready_at: u64) {
        let Some(lead_out) = self.require_spinning_lead_out(0x8B, ready_at) else {
            return;
        };
        let Some(disc) = self.disc.as_ref() else {
            self.stage_error(0x8B, SENSE_DISC_ABSENT, ready_at);
            return;
        };
        let last_track = disc.track_count();
        let (m, s_sec, f) = frame_to_msf(lead_out);
        let status = self.status_byte(false);
        self.stage_reply(&[0x8B, 0x00, 1, last_track, m, s_sec, f, status], ready_at);
    }

    fn exec_toc_entry(&mut self, track_sel: u8, ready_at: u64) {
        let Some(lead_out) = self.require_spinning_lead_out(0x8C, ready_at) else {
            return;
        };
        let Some(disc) = self.disc.as_ref() else {
            self.stage_error(0x8C, SENSE_DISC_ABSENT, ready_at);
            return;
        };
        let (adr_ctrl, track_byte, start_frame) = if track_sel == 0xAA {
            let last_data = disc.tracks().last().is_some_and(|track| track.data);
            let ac = if last_data { 0x14 } else { 0x10 };
            (ac, 0xAA, lead_out)
        } else if (1..=disc.track_count()).contains(&track_sel) {
            let track = &disc.tracks()[usize::from(track_sel - 1)];
            let ac = if track.data { 0x14 } else { 0x10 };
            (ac, track_sel, track.index_one)
        } else {
            self.stage_error(0x8C, SENSE_ADDRESS, ready_at);
            return;
        };
        let (m, s_sec, f) = frame_to_msf(start_frame);
        let status = self.status_byte(false);
        self.stage_reply(
            &[
                0x8C, 0x00, adr_ctrl, track_byte, 0x00, m, s_sec, f, 0x00, status,
            ],
            ready_at,
        );
    }

    fn exec_session_info(&mut self, ready_at: u64) {
        if self.require_spinning_lead_out(0x8D, ready_at).is_none() {
            return;
        }
        let status = self.status_byte(false);
        self.stage_reply(&[0x8D, 0, 0, 0, 0, 0, 0, status], ready_at);
    }

    fn require_spinning_lead_out(&mut self, op: u8, ready_at: u64) -> Option<u32> {
        if !self.state.door_closed || !self.state.disc_present {
            self.stage_error(op, SENSE_DISC_ABSENT, ready_at);
            return None;
        }
        if !self.state.spindle_up {
            self.stage_error(op, SENSE_NOT_READY, ready_at);
            return None;
        }
        let Some(disc) = self.disc.as_ref() else {
            self.stage_error(op, SENSE_DISC_ABSENT, ready_at);
            return None;
        };
        Some(disc.lead_out())
    }

    const fn effective_wire_sector_len(&self, is_audio: bool) -> u16 {
        let p0 = self.state.mode_pages[0];
        let requested = u16::from_be_bytes([p0[1], p0[2]]);
        let base = if requested != 0 && valid_wire_sector_len(requested) {
            requested
        } else if is_audio || p0[0] == 0x82 {
            2352
        } else {
            2048
        };
        if base == 2352 && (p0[3] & 0x40) != 0 {
            2448
        } else {
            base
        }
    }

    const fn optical_sector_period(&self, is_audio: bool, timebase: TdoTimebase) -> u64 {
        if is_audio {
            timebase.sector_75()
        } else {
            self.cd_speed
                .data_sector_period(self.state.double_speed, timebase)
        }
    }

    const fn status_byte(&self, error: bool) -> u8 {
        let mut s = 0;
        if self.state.door_closed {
            s |= MEI_DOOR_CLOSED;
        }
        if self.state.disc_present {
            s |= MEI_DISC_PRESENT;
        }
        if self.state.spindle_up {
            s |= MEI_SPINDLE_UP;
        }
        if self.state.double_speed {
            s |= MEI_DOUBLE_SPEED;
        }
        if error {
            s |= MEI_ERROR;
        } else {
            s |= MEI_READY;
        }
        s
    }

    fn cancel_transfer(&mut self) {
        self.state.data_head = 0;
        self.state.data_len = 0;
        self.state.read_active = false;
        self.state.read_stalled = false;
        self.state.read_completion_pending = false;
        self.state.read_is_audio = false;
        self.state.read_next_frame = 0;
        self.state.read_remaining = 0;
        self.state.next_sector_at = 0;
        self.state.play_end_frame = 0;
        self.state.play_next_sector_at = 0;
        if matches!(
            self.state.motion,
            DriveMotion::Reading | DriveMotion::Playing | DriveMotion::Paused
        ) {
            self.state.motion = DriveMotion::Ready;
        }
    }

    fn clear_status(&mut self) {
        self.state.status_head = 0;
        self.state.status_len = 0;
        self.state.status_published = false;
        self.state.reply_ready_at = 0;
    }

    fn stage_error(&mut self, op: u8, sense: u8, ready_at: u64) {
        self.state.last_sense = sense;
        let s = self.status_byte(true);
        self.stage_reply(&[op, s], ready_at);
    }

    fn stage_reply(&mut self, bytes: &[u8], ready_at: u64) {
        self.clear_status();
        let count = bytes.len().min(32);
        self.state.status_fifo[..count].copy_from_slice(&bytes[..count]);
        self.state.status_len = u8::try_from(count).unwrap_or(32);
        self.state.reply_ready_at = ready_at;
        self.state.status_published = false;
    }
}

const fn min_deadline(current: Option<u64>, candidate: u64) -> u64 {
    match current {
        Some(existing) if existing <= candidate => existing,
        Some(_) | None => candidate,
    }
}
