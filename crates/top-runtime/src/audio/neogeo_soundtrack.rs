// SPDX-License-Identifier: MPL-2.0
//! Neo Geo cartridge soundtrack probing, caching, and `top-sound-rig` capture
//! (F-NG-MUSIC, #956).
//!
//! # Overview
//!
//! Runs the cartridge Z80 sound driver and YM2610 directly with `M1 + V-A`
//! (and optional `V-B`) only — **no BIOS and no 68000** — by driving
//! [`top_core::neogeo::SoundPlayer`] (T-NEO-DBG5, PR #1203) and recording its
//! timed YM2610 port writes into an [`EventLog`] of [`NeoGeoWrite`] events for
//! playback through [`top_sound_rig::neogeo::NeoGeoRig`] (via
//! [`EditorEvents::NeoGeo`] and [`EditorGeneration`]).
//!
//! # Behaviour and quirks
//!
//! 1. **No BIOS, no 68000.** Only normalized `M1`, `V-A`, and optional `V-B`
//!    ROMs enter [`SoundPlayer::new_cartridge`].
//! 2. **Port mapping.** `SoundPlayer` reports YM2610 writes on Z80 ports
//!    `$04..=$07` as offsets `0..=3`, mapped to bank A/B address and data
//!    events in [`ym_port_write`].
//! 3. **Warmup writes preserved.** [`capture_track`] records writes from tick
//!    `0` (driver boot/warmup included) and sets `command_sample` so
//!    [`EditorGeneration::with_restart`] replays init register state silently
//!    before audio starts and on loop wrap.
//! 4. **Bounded probe and early exit.** [`probe_tracks`] reuses one
//!    [`SoundPlayer`] allocation via [`SoundPlayer::reset`] and caches results
//!    per set on disk under `<Cache>/neogeo-music/<set>-<audio_sha1[..16]>.json`
//!    ([`CACHE_VERSION`]). If NMI is not enabled during warmup, four
//!    [`SENTINEL_CODES`] are tested before returning [`ProbeError::NoDriver`].
//! 5. **Slow-driver tradeoff.** A driver that enables NMI after
//!    `warmup_max_samples` and ignores all sentinel codes is reported as
//!    [`ProbeError::NoDriver`].
//!
//! # Known unknowns
//!
//! None introduced by this host-side module; YM2610 and cartridge Z80 banking
//! follow their respective crate headers (`U-2415..U-2429`, `U-2465..U-2479`).
//!
//! # References
//!
//! 1. `crates/top-core/src/neogeo/sound_player.rs:74` — `SoundPlayer::new_cartridge`.
//! 2. `crates/top-core/src/neogeo/sound_player.rs:213` — `SoundPlayer::reset`.
//! 3. `crates/top-core/src/neogeo/sound_player.rs:316` — `SoundPlayer::advance`.
//! 4. `crates/top-sound-rig/src/neogeo.rs:75` — `NeoGeoWrite` and `NeoGeoRig`.
//! 5. `crates/top-runtime/src/audio/editor.rs:55` — `EditorEvents::NeoGeo`.
//! 6. `crates/top-runtime/src/audio/editor.rs:177` — `EditorGeneration::with_restart`.

use std::{
    collections::BTreeSet,
    fmt,
    fmt::Write as _,
    fs, io,
    io::Read as _,
    ops::RangeInclusive,
    path::{Path, PathBuf},
    sync::Arc,
};

use serde::{Deserialize, Serialize};
use sha1::{Digest as _, Sha1};
pub use top_core::neogeo::Board;
use top_core::neogeo::SoundPlayer;
pub use top_sound_rig::neogeo::Board as RigBoard;
use top_sound_rig::{
    EventLog, TimedWrite,
    neogeo::{NeoGeoWrite, OpnbBank},
};

use super::editor::{EditorEvents, EditorGeneration, first_sample_hz};

/// On-disk schema version for Neo Geo soundtrack probe caches.
pub const CACHE_VERSION: u32 = 1;

/// Maximum cache file size read from disk (1 MiB).
const MAX_CACHE_BYTES: u64 = 1024 * 1024;

/// Sentinel commands tested when a sound driver never enables Z80 NMI during
/// warmup, so inert or missing drivers return early instead of scanning all
/// 255 codes.
const SENTINEL_CODES: [u8; 4] = [0x02, 0x01, 0x03, 0x10];

/// Convert a core board profile to the matching `top-sound-rig` board profile.
#[must_use]
pub const fn to_rig_board(board: Board) -> RigBoard {
    match board {
        Board::Mvs => RigBoard::Mvs,
        Board::Aes => RigBoard::Aes,
    }
}

/// Stable lowercase key for a board profile in cache files.
#[must_use]
pub const fn board_key(board: Board) -> &'static str {
    match board {
        Board::Mvs => "mvs",
        Board::Aes => "aes",
    }
}

/// Lowercase hex SHA-1 digest of the normalized `M1` region alone, used for
/// optional `games`-repository track-name lookup.
#[must_use]
pub fn m1_sha1(m1: &[u8]) -> String {
    let mut hasher = Sha1::new();
    hasher.update(m1);
    hex_digest(&hasher.finalize())
}

/// Domain-separated lowercase hex SHA-1 digest of the cartridge audio inputs
/// (`board`, `M1`, `V-A`, and optional `V-B`). Used to key the per-set probe
/// cache independently of `P`, `S`, and `C`.
#[must_use]
pub fn audio_sha1(board: Board, m1: &[u8], va: &[u8], vb: Option<&[u8]>) -> String {
    let mut hasher = Sha1::new();
    hasher.update(b"top-ng-music-v1\0");
    hasher.update([match board {
        Board::Mvs => 0u8,
        Board::Aes => 1u8,
    }]);
    hasher.update((m1.len() as u64).to_le_bytes());
    hasher.update(m1);
    hasher.update((va.len() as u64).to_le_bytes());
    hasher.update(va);
    if let Some(vb_bytes) = vb {
        hasher.update([1u8]);
        hasher.update((vb_bytes.len() as u64).to_le_bytes());
        hasher.update(vb_bytes);
    } else {
        hasher.update([0u8]);
    }
    hex_digest(&hasher.finalize())
}

fn hex_digest(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

/// One sound command discovered by probing the cartridge Z80 driver.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProbedTrack {
    /// Sound command byte sent through the `$320000` latch equivalent.
    pub code: u8,
    /// Number of YM2610 port writes observed during the probe window.
    pub ym_writes: u32,
    /// Peak absolute stereo sample magnitude observed during the probe window.
    pub peak: i16,
    /// Number of stereo frames at or above the probe's amplitude threshold.
    pub audible_frames: u32,
    /// Whether the Z80 changed its port `$0C` reply byte in response.
    pub replied: bool,
}

/// Cached per-set result of probing a cartridge's sound commands.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProbeCache {
    /// Schema version ([`CACHE_VERSION`]).
    pub version: u32,
    /// Catalogue set name or image file stem.
    pub set: String,
    /// Digest returned by [`audio_sha1`].
    pub audio_sha1: String,
    /// Board profile key returned by [`board_key`].
    pub board: String,
    /// Discovered sounding commands in ascending command order.
    pub tracks: Vec<ProbedTrack>,
}

/// Bounded parameters for [`probe_tracks`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProbeConfig {
    /// Inclusive range of sound command bytes to probe (default `1..=255`).
    pub codes: RangeInclusive<u8>,
    /// Maximum 48 kHz frames spent waiting for Z80 boot and NMI enable.
    pub warmup_max_samples: usize,
    /// Extra 48 kHz frames run after NMI enable so boot writes settle.
    pub warmup_settle_samples: usize,
    /// Maximum number of frame chunks advanced per candidate command.
    pub probe_frames: usize,
    /// Number of 48 kHz stereo pairs per frame chunk.
    pub frame_samples: usize,
    /// Minimum absolute sample magnitude counted as audible.
    pub min_peak: i16,
    /// Minimum audible frames required to classify a command as a track.
    pub min_audible_frames: u32,
}

impl Default for ProbeConfig {
    fn default() -> Self {
        Self {
            codes: 1..=255,
            warmup_max_samples: 4_800,
            warmup_settle_samples: 16,
            probe_frames: 12,
            frame_samples: 800,
            min_peak: 32,
            min_audible_frames: 16,
        }
    }
}

/// Bounded parameters for [`capture_track`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CaptureConfig {
    /// Hard cap on post-command 48 kHz stereo pairs recorded (default 60 s).
    pub max_samples: usize,
    /// Trailing silent 48 kHz stereo pairs that end capture early once audio
    /// has started (default 2 s).
    pub silence_stop_samples: usize,
    /// Absolute sample magnitude at or below which a frame counts as silent.
    pub silence_threshold: i16,
    /// Chunk size (in 48 kHz stereo pairs) between cancellation checks.
    pub chunk_samples: usize,
    /// Maximum 48 kHz frames spent waiting for Z80 boot and NMI enable.
    pub warmup_max_samples: usize,
    /// Extra 48 kHz frames run after NMI enable so boot writes settle.
    pub warmup_settle_samples: usize,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            max_samples: 48_000 * 60,
            silence_stop_samples: 48_000 * 2,
            silence_threshold: 16,
            chunk_samples: 4_800,
            warmup_max_samples: 4_800,
            warmup_settle_samples: 16,
        }
    }
}

/// Why probing or capturing a cartridge soundtrack stopped without a result.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProbeError {
    /// The caller cancelled the operation.
    Cancelled,
    /// The `M1` Z80 program neither enabled NMI nor responded to sentinel commands.
    NoDriver,
    /// The captured YM2610 write log failed [`EventLog`] validation.
    InvalidEventLog(String),
}

impl fmt::Display for ProbeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("Soundtrack probe was cancelled."),
            Self::NoDriver => {
                f.write_str("This cartridge's sound driver did not respond to sound commands.")
            }
            Self::InvalidEventLog(detail) => {
                write!(f, "Could not build the YM2610 event log: {detail}")
            }
        }
    }
}

impl std::error::Error for ProbeError {}

/// Timed YM2610 write stream captured from [`SoundPlayer`] for playback in
/// [`top_sound_rig::neogeo::NeoGeoRig`].
#[derive(Clone, Debug)]
pub struct CapturedTrack {
    /// Sound command byte that was sent to the Z80 driver.
    pub code: u8,
    /// Board clock profile matching the recorded tick timestamps.
    pub board: RigBoard,
    /// Ordered YM2610 port writes starting from power-on tick `0`, including
    /// driver warmup writes so `NeoGeoRig` matches `SoundPlayer` chip state.
    pub events: Arc<EventLog<NeoGeoWrite>>,
    /// Exclusive board-tick end of the capture window.
    pub end_tick: u64,
    /// Board tick at which `code` was posted after driver warmup.
    pub command_tick: u64,
    /// 48 kHz frame cursor corresponding to `command_tick`.
    pub command_sample: u64,
    /// Total 48 kHz frames spanned by the capture (`command_sample` + playable tail).
    pub total_samples: u64,
    /// True when capture stopped early because the track decayed to silence.
    pub ended_silent: bool,
}

impl CapturedTrack {
    /// Playable length in 48 kHz stereo pairs after driver warmup.
    #[must_use]
    pub const fn playable_samples(&self) -> u64 {
        self.total_samples.saturating_sub(self.command_sample)
    }

    /// Map a playable offset (0 = right when `code` was sent) to an
    /// [`EditorGeneration`] cursor clamped to the generation end.
    #[must_use]
    pub fn play_cursor(&self, offset_samples: u64) -> u64 {
        let max = first_sample_hz(self.end_tick, self.board.ticks_per_second());
        self.command_sample.saturating_add(offset_samples).min(max)
    }

    /// Build an [`EditorGeneration`] backed by [`top_sound_rig::neogeo::NeoGeoRig`]
    /// using the cartridge's normalized `V-A` and optional `V-B` ROMs.
    ///
    /// # Errors
    /// Propagates [`EditorGeneration::from_events`] validation errors.
    pub fn to_generation(
        &self,
        va: Arc<[u8]>,
        vb: Option<Arc<[u8]>>,
    ) -> io::Result<EditorGeneration> {
        let events = EditorEvents::NeoGeo(Arc::clone(&self.events), self.board, va, vb);
        EditorGeneration::from_events(events, self.end_tick, None)?
            .with_restart(self.play_cursor(0))
    }
}

/// Sanitize a set identifier and build the per-set cache file path.
#[must_use]
pub fn cache_path(cache_dir: &Path, set: &str, digest: &str) -> PathBuf {
    let mut safe_set: String = set
        .bytes()
        .filter(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        .take(48)
        .map(|b| char::from(b.to_ascii_lowercase()))
        .collect();
    if safe_set.is_empty() {
        safe_set.push_str("set");
    }
    let short_digest = digest.get(..16).unwrap_or(digest);
    cache_dir.join(format!("{safe_set}-{short_digest}.json"))
}

/// Read a validated probe cache matching `(set, digest, board)`. Returns `None`
/// if missing, oversized, corrupt, or from a different version/identity.
#[must_use]
pub fn load_cache(path: &Path, set: &str, digest: &str, board: Board) -> Option<ProbeCache> {
    let file = fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_CACHE_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_CACHE_BYTES.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_CACHE_BYTES {
        return None;
    }
    let cache: ProbeCache = serde_json::from_slice(&bytes).ok()?;
    if cache.version != CACHE_VERSION
        || cache.set != set
        || cache.audio_sha1 != digest
        || cache.board != board_key(board)
    {
        return None;
    }
    let mut seen = BTreeSet::new();
    if cache.tracks.iter().any(|t| !seen.insert(t.code)) {
        return None;
    }
    Some(cache)
}

/// Persist a probe cache atomically under its parent directory.
///
/// # Errors
/// Returns serialization, directory creation, or atomic write errors.
pub fn save_cache(path: &Path, cache: &ProbeCache) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(cache)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    crate::atomic_replace(path, &bytes)
}

/// Map a `SoundPlayer` YM2610 port offset (`0..=3` for Z80 ports `$04..=$07`)
/// to a [`NeoGeoWrite`].
#[must_use]
pub const fn ym_port_write(port_0_to_3: u8, value: u8) -> Option<NeoGeoWrite> {
    match port_0_to_3 {
        0 => Some(NeoGeoWrite::OpnbAddress {
            bank: OpnbBank::A,
            reg: value,
        }),
        1 => Some(NeoGeoWrite::OpnbData {
            bank: OpnbBank::A,
            value,
        }),
        2 => Some(NeoGeoWrite::OpnbAddress {
            bank: OpnbBank::B,
            reg: value,
        }),
        3 => Some(NeoGeoWrite::OpnbData {
            bank: OpnbBank::B,
            value,
        }),
        _ => None,
    }
}

fn frame_peak(frame: [i16; 2]) -> i16 {
    let abs = frame[0].unsigned_abs().max(frame[1].unsigned_abs());
    i16::try_from(abs).unwrap_or(i16::MAX)
}

fn warmup_player(
    player: &mut SoundPlayer,
    pair_ticks: u64,
    max_samples: usize,
    settle_samples: usize,
    mut on_ym_write: impl FnMut(u64, u8, u8),
) -> (bool, u64) {
    const STEP: usize = 16;
    let mut emitted = 0u64;
    let mut elapsed = 0usize;
    while elapsed < max_samples {
        let count = STEP.min(max_samples - elapsed);
        let ticks = u64::try_from(count)
            .unwrap_or(u64::MAX)
            .saturating_mul(pair_ticks);
        player.advance(ticks, &mut on_ym_write, |_, _, _| emitted += 1);
        elapsed += count;
        if player.nmi_enabled() {
            let settle_ticks = u64::try_from(settle_samples)
                .unwrap_or(u64::MAX)
                .saturating_mul(pair_ticks);
            if settle_ticks > 0 {
                player.advance(settle_ticks, &mut on_ym_write, |_, _, _| emitted += 1);
            }
            return (true, emitted);
        }
    }
    (player.nmi_enabled(), emitted)
}

fn probe_one(
    player: &mut SoundPlayer,
    pair_ticks: u64,
    code: u8,
    config: &ProbeConfig,
    cancelled: &dyn Fn() -> bool,
) -> Result<(bool, ProbedTrack), ProbeError> {
    if cancelled() {
        return Err(ProbeError::Cancelled);
    }
    player.reset();
    let (nmi_ready, _) = warmup_player(
        player,
        pair_ticks,
        config.warmup_max_samples,
        config.warmup_settle_samples,
        |_, _, _| {},
    );
    let reply_before = player.reply();
    player.send_command(code);

    let mut ym_writes = 0u32;
    let mut peak = 0i16;
    let mut audible_frames = 0u32;
    let chunk_ticks = u64::try_from(config.frame_samples.max(1))
        .unwrap_or(u64::MAX)
        .saturating_mul(pair_ticks);

    for _ in 0..config.probe_frames {
        if cancelled() {
            return Err(ProbeError::Cancelled);
        }
        player.advance(
            chunk_ticks,
            |_, _, _| ym_writes = ym_writes.saturating_add(1),
            |_, canon, _| {
                let level = frame_peak(canon);
                if level > peak {
                    peak = level;
                }
                if level >= config.min_peak {
                    audible_frames = audible_frames.saturating_add(1);
                }
            },
        );
        if audible_frames >= config.min_audible_frames && ym_writes > 0 {
            break;
        }
    }

    let replied = player.reply() != reply_before;
    Ok((
        nmi_ready,
        ProbedTrack {
            code,
            ym_writes,
            peak,
            audible_frames,
            replied,
        },
    ))
}

/// Probe a cartridge's `M1 + V` sound driver for commands that produce audio.
///
/// Runs [`SoundPlayer::new_cartridge`] directly with no BIOS and no 68000,
/// reusing the single player allocation across commands via
/// [`SoundPlayer::reset`].
///
/// # Errors
/// Returns [`ProbeError::Cancelled`] if `cancelled` returns `true`, or
/// [`ProbeError::NoDriver`] if the driver neither enables NMI nor responds to
/// any sentinel command.
pub fn probe_tracks(
    board: Board,
    m1: &[u8],
    va: &[u8],
    vb: Option<&[u8]>,
    config: &ProbeConfig,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<ProbedTrack>, ProbeError> {
    if cancelled() {
        return Err(ProbeError::Cancelled);
    }
    let mut player =
        SoundPlayer::new_cartridge(board, Box::from(m1), Box::from(va), vb.map(Box::from));
    let pair_ticks = board.grid().output_pair();

    // Verify the driver boots or answers a sentinel before scanning all codes.
    let (nmi_ready, _) = warmup_player(
        &mut player,
        pair_ticks,
        config.warmup_max_samples,
        config.warmup_settle_samples,
        |_, _, _| {},
    );
    if !nmi_ready {
        let mut responsive = false;
        for sentinel in SENTINEL_CODES {
            let (_, sample) = probe_one(&mut player, pair_ticks, sentinel, config, cancelled)?;
            if sample.replied || sample.ym_writes > 0 || sample.peak >= config.min_peak {
                responsive = true;
                break;
            }
        }
        if !responsive {
            return Err(ProbeError::NoDriver);
        }
    }

    let mut tracks = Vec::new();
    for code in config.codes.clone() {
        let (_, entry) = probe_one(&mut player, pair_ticks, code, config, cancelled)?;
        if entry.audible_frames >= config.min_audible_frames && entry.ym_writes > 0 {
            tracks.push(entry);
        }
    }
    Ok(tracks)
}

/// Record one command's timed YM2610 writes from [`SoundPlayer`] into a
/// [`CapturedTrack`] suitable for [`top_sound_rig::neogeo::NeoGeoRig`] playback.
///
/// # Errors
/// Returns [`ProbeError::Cancelled`] if `cancelled` returns `true`, or
/// [`ProbeError::InvalidEventLog`] if the recorded event log is rejected.
pub fn capture_track(
    board: Board,
    m1: &[u8],
    va: &[u8],
    vb: Option<&[u8]>,
    code: u8,
    config: &CaptureConfig,
    cancelled: &dyn Fn() -> bool,
) -> Result<CapturedTrack, ProbeError> {
    if cancelled() {
        return Err(ProbeError::Cancelled);
    }
    let mut player =
        SoundPlayer::new_cartridge(board, Box::from(m1), Box::from(va), vb.map(Box::from));
    let pair_ticks = board.grid().output_pair();
    let mut events = Vec::new();
    let mut seq = 0u64;

    let (_, command_sample) = warmup_player(
        &mut player,
        pair_ticks,
        config.warmup_max_samples,
        config.warmup_settle_samples,
        |tick, port, value| {
            if let Some(write) = ym_port_write(port, value) {
                events.push(TimedWrite { tick, seq, write });
                seq += 1;
            }
        },
    );
    let command_tick = player.cut();
    player.send_command(code);

    let mut post_samples = 0usize;
    let mut heard_audio = false;
    let mut silent_run = 0usize;
    let mut ended_silent = false;
    let step = config.chunk_samples.max(1);

    while post_samples < config.max_samples {
        if cancelled() {
            return Err(ProbeError::Cancelled);
        }
        let count = step.min(config.max_samples - post_samples);
        let ticks = u64::try_from(count)
            .unwrap_or(u64::MAX)
            .saturating_mul(pair_ticks);
        let mut emitted = 0usize;
        player.advance(
            ticks,
            |tick, port, value| {
                if let Some(write) = ym_port_write(port, value) {
                    events.push(TimedWrite { tick, seq, write });
                    seq += 1;
                }
            },
            |_, canon, _| {
                emitted += 1;
                if frame_peak(canon) > config.silence_threshold {
                    heard_audio = true;
                    silent_run = 0;
                } else if heard_audio {
                    silent_run = silent_run.saturating_add(1);
                }
            },
        );
        post_samples = post_samples.saturating_add(emitted.max(1));
        if heard_audio && silent_run >= config.silence_stop_samples {
            ended_silent = true;
            break;
        }
    }

    let end_tick = player.cut();
    let total_samples =
        command_sample.saturating_add(u64::try_from(post_samples).unwrap_or(u64::MAX));
    let log = EventLog::new(events).map_err(|dup| {
        ProbeError::InvalidEventLog(format!(
            "duplicate write at tick {}, seq {}",
            dup.tick, dup.seq
        ))
    })?;
    Ok(CapturedTrack {
        code,
        board: to_rig_board(board),
        events: Arc::new(log),
        end_tick,
        command_tick,
        command_sample,
        total_samples,
        ended_silent,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_sound_rig::neogeo::NeoGeoRig;

    /// Tiny authored Z80 sound driver (no BIOS, no 68000):
    /// - `$0000`: sets SP, enables NMI (`OUT ($08), A`), loops.
    /// - `$0066` (NMI): reads command from port `$00`, echoes `cmd ^ 0x80` to
    ///   port `$0C`.
    ///   - `$02`: SSG tone A at period 4, volume 15.
    ///   - `$05`: SSG tone A at period 12, volume 15.
    ///   - `$09`: replies only (no audio, no YM writes).
    ///   - `$0A`: silences SSG tone A (writes YM, no audio).
    fn synthetic_driver() -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        let init: &[u8] = &[
            0x31, 0xfe, 0xff, // LD SP, $FFFE
            0xd3, 0x08, // OUT ($08), A
            0x18, 0xfe, // JR -2
        ];
        rom[..init.len()].copy_from_slice(init);

        // Build NMI handler with explicit patch-free relative jumps.
        let mut nmi = Vec::new();
        // IN A, ($00); LD B, A
        nmi.extend_from_slice(&[0xdb, 0x00, 0x47]);
        // CP $02; JR NZ, skip_02
        nmi.extend_from_slice(&[0xfe, 0x02, 0x20, 0x00]);
        let j_02 = nmi.len() - 1;
        // LD C, 4 (period 4)
        nmi.extend_from_slice(&[0x0e, 0x04]);
        // JR play
        nmi.extend_from_slice(&[0x18, 0x00]);
        let j_play_1 = nmi.len() - 1;
        let skip_02 = nmi.len();
        nmi[j_02] = u8::try_from(skip_02 - (j_02 + 1)).unwrap();

        // CP $05; JR NZ, skip_05
        nmi.extend_from_slice(&[0xfe, 0x05, 0x20, 0x00]);
        let j_05 = nmi.len() - 1;
        // LD C, 12 (period 12)
        nmi.extend_from_slice(&[0x0e, 0x0c]);
        // JR play
        nmi.extend_from_slice(&[0x18, 0x00]);
        let j_play_2 = nmi.len() - 1;
        let skip_05 = nmi.len();
        nmi[j_05] = u8::try_from(skip_05 - (j_05 + 1)).unwrap();

        // CP $0A; JR NZ, reply
        nmi.extend_from_slice(&[0xfe, 0x0a, 0x20, 0x00]);
        let skip_silence = nmi.len() - 1;
        // Silence SSG A: R8 = 0
        nmi.extend_from_slice(&[0x3e, 0x08, 0xd3, 0x04, 0x3e, 0x00, 0xd3, 0x05]);
        // JR reply
        nmi.extend_from_slice(&[0x18, 0x00]);
        let j_reply = nmi.len() - 1;

        let play = nmi.len();
        nmi[j_play_1] = u8::try_from(play - (j_play_1 + 1)).unwrap();
        nmi[j_play_2] = u8::try_from(play - (j_play_2 + 1)).unwrap();
        // SSG A period = C, mixer = $3E (tone A on), volume A = 15.
        nmi.extend_from_slice(&[0x3e, 0x00, 0xd3, 0x04, 0x79, 0xd3, 0x05]);
        nmi.extend_from_slice(&[0x3e, 0x07, 0xd3, 0x04, 0x3e, 0x3e, 0xd3, 0x05]);
        nmi.extend_from_slice(&[0x3e, 0x08, 0xd3, 0x04, 0x3e, 0x0f, 0xd3, 0x05]);

        let reply = nmi.len();
        nmi[skip_silence] = u8::try_from(reply - (skip_silence + 1)).unwrap();
        nmi[j_reply] = u8::try_from(reply - (j_reply + 1)).unwrap();
        // LD A, B; XOR $80; OUT ($0C), A; RETN
        nmi.extend_from_slice(&[0x78, 0xee, 0x80, 0xd3, 0x0c, 0xed, 0x45]);

        rom[0x66..0x66 + nmi.len()].copy_from_slice(&nmi);
        rom
    }

    #[test]
    fn probe_tracks_finds_sounding_commands_and_skips_silent_ones() {
        let m1 = synthetic_driver();
        let va = vec![0u8; 256];
        let config = ProbeConfig {
            codes: 1..=12,
            probe_frames: 4,
            frame_samples: 64,
            ..ProbeConfig::default()
        };
        let found = probe_tracks(Board::Mvs, &m1, &va, None, &config, &|| false).unwrap();
        let codes: Vec<u8> = found.iter().map(|t| t.code).collect();
        assert_eq!(codes, vec![0x02, 0x05]);
        assert!(found.iter().all(|t| t.replied && t.ym_writes >= 6));
    }

    #[test]
    fn probe_tracks_returns_no_driver_when_m1_is_inert() {
        let m1 = vec![0x76u8; 0x8000]; // HALT forever
        let va = vec![0u8; 64];
        let config = ProbeConfig {
            codes: 1..=4,
            warmup_max_samples: 64,
            probe_frames: 2,
            frame_samples: 32,
            ..ProbeConfig::default()
        };
        assert_eq!(
            probe_tracks(Board::Mvs, &m1, &va, None, &config, &|| false),
            Err(ProbeError::NoDriver)
        );
    }

    #[test]
    fn capture_track_records_ym_writes_and_replays_in_neogeo_rig() {
        let m1 = synthetic_driver();
        let va = vec![0u8; 256];
        let config = CaptureConfig {
            max_samples: 128,
            chunk_samples: 32,
            silence_stop_samples: 64,
            ..CaptureConfig::default()
        };
        let captured = capture_track(Board::Mvs, &m1, &va, None, 0x02, &config, &|| false).unwrap();
        assert_eq!(captured.code, 0x02);
        assert_eq!(captured.board, RigBoard::Mvs);
        assert!(!captured.events.as_slice().is_empty());

        let mut rig = NeoGeoRig::new(&*captured.events, RigBoard::Mvs, &va, None);
        let mut audible = false;
        rig.render_until(captured.end_tick, |_, frame| {
            if frame != [0, 0] {
                audible = true;
            }
        });
        assert!(audible, "captured YM2610 writes must sound in NeoGeoRig");

        let cancelled = capture_track(Board::Mvs, &m1, &va, None, 0x02, &config, &|| true);
        assert!(matches!(cancelled, Err(ProbeError::Cancelled)));
    }

    #[test]
    fn cache_round_trips_and_rejects_mismatched_identity_or_version() {
        let dir = tempfile::tempdir().unwrap();
        let digest = audio_sha1(Board::Mvs, b"m1", b"va", None);
        let path = cache_path(dir.path(), "SYN_SET/../../evil", &digest);
        assert!(path.starts_with(dir.path()));
        let file_name = path.file_name().unwrap().to_string_lossy();
        assert!(file_name.starts_with("syn_setevil-"));

        let cache = ProbeCache {
            version: CACHE_VERSION,
            set: "syn_set".into(),
            audio_sha1: digest.clone(),
            board: board_key(Board::Mvs).into(),
            tracks: vec![ProbedTrack {
                code: 0x02,
                ym_writes: 6,
                peak: 4000,
                audible_frames: 32,
                replied: true,
            }],
        };
        save_cache(&path, &cache).unwrap();
        assert_eq!(
            load_cache(&path, "syn_set", &digest, Board::Mvs),
            Some(cache.clone())
        );
        assert_eq!(load_cache(&path, "other", &digest, Board::Mvs), None);
        assert_eq!(load_cache(&path, "syn_set", "deadbeef", Board::Mvs), None);
        assert_eq!(load_cache(&path, "syn_set", &digest, Board::Aes), None);

        let mut bad = cache;
        bad.version = CACHE_VERSION + 1;
        save_cache(&path, &bad).unwrap();
        assert_eq!(load_cache(&path, "syn_set", &digest, Board::Mvs), None);
    }
}
