// SPDX-License-Identifier: MPL-2.0
//! Standalone NES / Famicom `NSF` / `NSF2` / `NSFe` player and threaded
//! `48,000 Hz` host audio worker (`M-NES` C13, `#860`).
//!
//! # Overview
//!
//! Loads validated [`NsfContainer`] images through `top_content::nsf`,
//! drives [`NsfPlayerBoard`] in `top_core::nes::nsf` completely independently
//! of `NesMachine`/`NesBoard` savestates, applies integer track-duration and
//! linear fade-out envelopes, and streams canonical `48,000 Hz` stereo PCM
//! through the lock-free runtime [`Ring`] + [`AudioOutput`].
//!
//! # References
//!
//! - `crates/top-music/src/nsf.rs` (`S-NES-NSF`, Stage 1 clean-room spec).
//! - `crates/top-core/src/nes/nsf.rs` (standalone deterministic NSF player board).
//! - `crates/top-runtime/src/audio/snes_spc.rs` (standalone SNES `.spc` Music tab precedent).

use std::{
    fmt, fs,
    io::{self, Read as _},
    num::NonZeroU32,
    path::Path,
    sync::{
        Arc,
        atomic::Ordering::Relaxed,
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use top_content::nsf::{
    NsfContainer, NsfError, NsfExpansion, NsfFormat, NsfPlayCadence, NsfRegion, NsfVrc7Device,
};
use top_core::nes::{
    NesTimingProfile, Nsf2FeatureMask, NsfBoardCadence, NsfBoardConfig, NsfBoardError,
    NsfExpansionMask, NsfMixLevels, NsfPlayerBoard, NsfVrc7Chip, NsfVrc7Config,
};

use super::{
    AudioFamily, AudioOutput, MasterVolume, StereoFrame,
    ring::{DRAINING, PRIMING, QUIET, Ring},
};

/// Maximum `.nsf` / `.nsf2` / `.nsfe` file size read from disk (4 MiB).
pub const MAX_NSF_FILE_BYTES: u64 = 4 * 1024 * 1024;

/// Canonical output sample rate in Hz (`top_apu::Resampler` fixed output grid).
pub const OUTPUT_SAMPLE_RATE: u32 = 48_000;

/// Non-zero `48,000 Hz` output rate constructed without panicking.
const OUTPUT_RATE: NonZeroU32 = NonZeroU32::MIN.saturating_add(OUTPUT_SAMPLE_RATE - 1);

const BLOCK_FRAMES: usize = 256;
const PRIME_FRAMES: usize = 16 * BLOCK_FRAMES;
const CAPACITY: usize = 2 * PRIME_FRAMES;
const REFILL_WAIT: Duration = Duration::from_millis(2);

const STATE_PLAYING: u8 = 1 << 0;
const STATE_PAUSED: u8 = 1 << 1;
const STATE_REPEAT: u8 = 1 << 2;
const STATE_FINISHED: u8 = 1 << 3;

/// Errors returned when loading or initializing an `NSF` / `NSF2` / `NSFe` file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NsfFileError {
    /// Container parsing or validation failed.
    Parse(NsfError),
    /// Player board rejected the resolved hardware configuration.
    Board(NsfBoardError),
    /// On-disk file exceeded [`MAX_NSF_FILE_BYTES`].
    FileTooLarge { limit: u64, actual: u64 },
    /// Filesystem read error.
    Io(String),
}

impl fmt::Display for NsfFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(err) => err.fmt(f),
            Self::Board(err) => write!(f, "NSF player board error: {err}"),
            Self::FileTooLarge { limit, actual } => write!(
                f,
                "NSF file is too large ({actual} bytes; maximum supported is {limit} bytes)."
            ),
            Self::Io(detail) => write!(f, "Could not read NSF file: {detail}"),
        }
    }
}

impl std::error::Error for NsfFileError {}

impl From<NsfError> for NsfFileError {
    fn from(value: NsfError) -> Self {
        Self::Parse(value)
    }
}

impl From<NsfBoardError> for NsfFileError {
    fn from(value: NsfBoardError) -> Self {
        Self::Board(value)
    }
}

/// Resolved playlist track entry for Music tab display and playback timing.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NsfTrackInfo {
    /// Physical zero-based song index passed in CPU `A` to `INIT`.
    pub physical_index: u8,
    /// One-based display number shown in the track list.
    pub display_number: u8,
    /// Optional `NSFe` `tlbl` track name (`None` falls back to `"Track NN"`).
    pub title: Option<String>,
    /// Optional `NSFe` `taut` per-track author.
    pub author: Option<String>,
    /// Effective play duration before fade-out in milliseconds (`0` preserved).
    pub play_ms: u32,
    /// Effective fade-out duration in milliseconds (`0` preserved).
    pub fade_ms: u32,
}

impl NsfTrackInfo {
    /// Total track duration (`play_ms + fade_ms`) in milliseconds.
    #[must_use]
    pub const fn total_duration_ms(&self) -> u32 {
        self.play_ms.saturating_add(self.fade_ms)
    }

    /// Combined subtitle pairing per-track author with collection credits when available.
    #[must_use]
    pub fn subtitle(
        &self,
        album_title: Option<&str>,
        album_artist: Option<&str>,
    ) -> Option<String> {
        let artist = self.author.as_deref().or(album_artist);
        match (album_title, artist) {
            (Some(album), Some(who)) => Some(format!("{album} · {who}")),
            (Some(album), None) => Some(album.to_owned()),
            (None, Some(who)) => Some(who.to_owned()),
            (None, None) => None,
        }
    }
}

/// Normalized album-level metadata for library scanning and the Music tab.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NsfAlbumMetadata {
    /// Original container format (`NSF`, `NSF2`, or `NSFe`).
    pub format: NsfFormat,
    /// Collection title (`auth` or header `$00E`).
    pub title: Option<String>,
    /// Collection artist / composer (`auth` or header `$02E`).
    pub artist: Option<String>,
    /// Collection copyright (`auth` or header `$04E`).
    pub copyright: Option<String>,
    /// Optional ripper credit (`auth`).
    pub ripper: Option<String>,
    /// Default resolved playback region.
    pub region: NsfRegion,
    /// Requested expansion audio chips.
    pub expansion: NsfExpansion,
    /// Soundtrack source label (e.g. `"NSFe · RP2A03 + VRC6"`).
    pub source_label: String,
    /// Effective ordered track list (`plst` order when present, else physical `0..song_count`).
    pub tracks: Vec<NsfTrackInfo>,
    /// Initial selected index into `tracks`.
    pub initial_track: usize,
}

impl NsfAlbumMetadata {
    /// Short console badge label (`"NSF"`, `"NSF2"`, or `"NSFe"`).
    #[must_use]
    pub const fn badge_label(&self) -> &'static str {
        self.format.badge()
    }

    /// Short board/chip summary for library sidebar details.
    #[must_use]
    pub fn board_summary(&self) -> String {
        self.source_label.clone()
    }
}

/// Validated `NSF` / `NSF2` / `NSFe` container paired with resolved album metadata.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NsfFile {
    container: NsfContainer,
    metadata: NsfAlbumMetadata,
}

impl NsfFile {
    /// Parse and validate an `NSF`, `NSF2`, or `NSFe` byte slice.
    ///
    /// # Errors
    /// Returns [`NsfFileError::Parse`] if the container is malformed or requests
    /// unsupported hardware.
    pub fn parse(bytes: &[u8]) -> Result<Self, NsfFileError> {
        let container = NsfContainer::parse(bytes)?;
        let metadata = build_album_metadata(&container);
        Ok(Self {
            container,
            metadata,
        })
    }

    /// Read and parse an `NSF` / `NSF2` / `NSFe` file from disk, bounded to
    /// [`MAX_NSF_FILE_BYTES`].
    ///
    /// # Errors
    /// Returns [`NsfFileError::Io`], [`NsfFileError::FileTooLarge`], or parse errors.
    pub fn from_file(path: &Path) -> Result<Self, NsfFileError> {
        let bytes = read_nsf_bytes(path)?;
        Self::parse(&bytes)
    }

    /// Read and validate only the album metadata of an `NSF` / `NSF2` / `NSFe` file.
    ///
    /// # Errors
    /// Returns [`NsfFileError::Io`], [`NsfFileError::FileTooLarge`], or parse errors.
    pub fn metadata_from_file(path: &Path) -> Result<NsfAlbumMetadata, NsfFileError> {
        Ok(Self::from_file(path)?.metadata)
    }

    /// Access the underlying parsed [`NsfContainer`].
    #[must_use]
    pub const fn container(&self) -> &NsfContainer {
        &self.container
    }

    /// Access normalized album and playlist metadata.
    #[must_use]
    pub const fn metadata(&self) -> &NsfAlbumMetadata {
        &self.metadata
    }

    /// Construct a fresh deterministic [`NsfPlayerBoard`] for this file.
    ///
    /// # Errors
    /// Returns [`NsfFileError::Board`] if board construction rejects the config.
    pub fn build_board(
        &self,
        requested_region: Option<NsfRegion>,
    ) -> Result<NsfPlayerBoard, NsfFileError> {
        let region = self.container.resolve_region(requested_region);
        let timing = match region {
            NsfRegion::Ntsc => NesTimingProfile::Ntsc,
            NsfRegion::Pal => NesTimingProfile::Pal,
            NsfRegion::Dendy => NesTimingProfile::Dendy,
        };
        let cadence = match self.container.resolve_cadence(region) {
            NsfPlayCadence::NominalFrame => NsfBoardCadence::NominalFrame,
            NsfPlayCadence::Microseconds(us) => NsfBoardCadence::Microseconds(us),
        };
        let vrc7 = NsfVrc7Config {
            chip: match self.container.vrc7.device {
                NsfVrc7Device::Vrc7 => NsfVrc7Chip::Vrc7,
                NsfVrc7Device::Ym2413 => NsfVrc7Chip::Ym2413,
            },
            custom_patches: self.container.vrc7.custom_patches,
        };
        let cfg = NsfBoardConfig {
            timing,
            load_addr: self.container.load_addr,
            init_addr: self.container.init_addr,
            play_addr: self.container.play_addr,
            banked: self.container.banked,
            init_banks: self.container.init_banks,
            expansion: NsfExpansionMask::from_bits(self.container.expansion.bits()),
            features: Nsf2FeatureMask::from_bits(self.container.features.bits()),
            cadence,
            vrc7,
            mix: NsfMixLevels {
                levels_mb: self.container.metadata.mix.levels_mb,
            },
        };
        Ok(NsfPlayerBoard::new(cfg, &self.container.program)?)
    }
}

fn read_nsf_bytes(path: &Path) -> Result<Vec<u8>, NsfFileError> {
    let file = fs::File::open(path).map_err(|err| NsfFileError::Io(err.to_string()))?;
    let meta = file
        .metadata()
        .map_err(|err| NsfFileError::Io(err.to_string()))?;
    if !meta.is_file() {
        return Err(NsfFileError::Io("Path is not a regular file.".into()));
    }
    if meta.len() > MAX_NSF_FILE_BYTES {
        return Err(NsfFileError::FileTooLarge {
            limit: MAX_NSF_FILE_BYTES,
            actual: meta.len(),
        });
    }
    let cap = usize::try_from(meta.len()).unwrap_or(1024);
    let mut bytes = Vec::with_capacity(cap);
    file.take(MAX_NSF_FILE_BYTES.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|err| NsfFileError::Io(err.to_string()))?;
    let actual = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if actual > MAX_NSF_FILE_BYTES {
        return Err(NsfFileError::FileTooLarge {
            limit: MAX_NSF_FILE_BYTES,
            actual,
        });
    }
    Ok(bytes)
}

fn build_album_metadata(container: &NsfContainer) -> NsfAlbumMetadata {
    let region = container.resolve_region(None);
    let playlist = container.effective_playlist();
    let initial_track = container
        .initial_playlist_index()
        .min(playlist.len().saturating_sub(1));
    let mut tracks = Vec::with_capacity(playlist.len());
    for (pos, physical) in playlist.into_iter().enumerate() {
        let meta = container
            .metadata
            .tracks
            .get(usize::from(physical))
            .cloned()
            .unwrap_or_default();
        let play_ms = meta.effective_time_ms();
        let fade_ms = meta.effective_fade_ms();
        tracks.push(NsfTrackInfo {
            physical_index: physical,
            display_number: u8::try_from(pos + 1).unwrap_or(u8::MAX),
            title: meta.label,
            author: meta.author,
            play_ms,
            fade_ms,
        });
    }
    NsfAlbumMetadata {
        format: container.format,
        title: container.metadata.title.clone(),
        artist: container.metadata.artist.clone(),
        copyright: container.metadata.copyright.clone(),
        ripper: container.metadata.ripper.clone(),
        region,
        expansion: container.expansion,
        source_label: container.source_label(region),
        tracks,
        initial_track,
    }
}

fn ms_to_frames(ms: u32) -> u64 {
    u64::from(ms) * u64::from(OUTPUT_SAMPLE_RATE) / 1_000
}

fn apply_fade(frame: StereoFrame, pos: u64, play_frames: u64, fade_frames: u64) -> StereoFrame {
    if fade_frames == 0 {
        return [0, 0];
    }
    let into_fade = pos.saturating_sub(play_frames);
    let remaining = fade_frames.saturating_sub(into_fade);
    if remaining == 0 {
        return [0, 0];
    }
    let num = i128::from(remaining);
    let den = i128::from(fade_frames);
    frame.map(|ch| {
        let scaled = (i128::from(ch) * num) / den;
        i16::try_from(scaled).unwrap_or(0)
    })
}

/// Standalone `NSF` / `NSF2` / `NSFe` player rendering canonical `48,000 Hz`
/// stereo PCM with integer duration/fade-out and repeat/pause/stop transport.
pub struct NsfPlayer {
    file: NsfFile,
    board: NsfPlayerBoard,
    playlist_index: usize,
    play_frames: u64,
    fade_frames: u64,
    total_frames: u64,
    track_frame: u64,
    rendered_frames: u64,
    state: u8,
}

impl NsfPlayer {
    /// Construct a player starting at `playlist_index` using the container's default region.
    ///
    /// # Errors
    /// Returns [`NsfFileError::Board`] if the player board rejects the config.
    pub fn new(file: NsfFile, playlist_index: usize) -> Result<Self, NsfFileError> {
        Self::new_with_region(file, playlist_index, None)
    }

    /// Construct a player starting at `playlist_index` with an optional region preference.
    ///
    /// # Errors
    /// Returns [`NsfFileError::Board`] if the player board rejects the config.
    pub fn new_with_region(
        file: NsfFile,
        playlist_index: usize,
        region: Option<NsfRegion>,
    ) -> Result<Self, NsfFileError> {
        let board = file.build_board(region)?;
        let mut player = Self {
            file,
            board,
            playlist_index: 0,
            play_frames: 0,
            fade_frames: 0,
            total_frames: 0,
            track_frame: 0,
            rendered_frames: 0,
            state: STATE_PLAYING,
        };
        player.select_track(playlist_index);
        Ok(player)
    }

    /// Switch to `playlist_index` (clamped to the effective playlist) and reset board state.
    pub fn select_track(&mut self, playlist_index: usize) {
        let count = self.file.metadata.tracks.len();
        let clamped = if count == 0 {
            0
        } else {
            playlist_index.min(count - 1)
        };
        self.playlist_index = clamped;
        let (physical, play_ms, fade_ms) = self
            .file
            .metadata
            .tracks
            .get(clamped)
            .map_or((0, 0, 0), |t| (t.physical_index, t.play_ms, t.fade_ms));
        self.play_frames = ms_to_frames(play_ms);
        self.fade_frames = ms_to_frames(fade_ms);
        self.total_frames = self.play_frames.saturating_add(self.fade_frames);
        self.track_frame = 0;
        self.rendered_frames = 0;
        self.set_flag(STATE_FINISHED, false);
        self.board.start_track(physical);
    }

    /// Reset the current track back to its initial `INIT` state and frame 0.
    pub fn reset(&mut self) {
        let index = self.playlist_index;
        self.select_track(index);
    }

    /// Start or resume playback (restarting from frame 0 if stopped or finished).
    pub fn play(&mut self) {
        if !self.is_playing() || self.is_finished() {
            self.reset();
        }
        self.set_flag(STATE_PLAYING, true);
        self.set_flag(STATE_PAUSED, false);
    }

    /// Pause or resume playback while preserving exact board state.
    pub fn set_paused(&mut self, paused: bool) {
        self.set_flag(STATE_PAUSED, paused);
    }

    /// Whether playback is currently paused.
    #[must_use]
    pub const fn paused(&self) -> bool {
        (self.state & STATE_PAUSED) != 0
    }

    /// Toggle repeat mode (suppresses fade-out so looping music continues seamlessly).
    pub fn set_repeat(&mut self, repeat: bool) {
        self.set_flag(STATE_REPEAT, repeat);
        if repeat {
            self.set_flag(STATE_FINISHED, false);
        }
    }

    /// Whether repeat mode is enabled.
    #[must_use]
    pub const fn repeat(&self) -> bool {
        (self.state & STATE_REPEAT) != 0
    }

    /// Stop playback and reset the current track back to frame 0.
    pub fn stop(&mut self) {
        self.reset();
        self.set_flag(STATE_PLAYING, false);
        self.set_flag(STATE_PAUSED, false);
    }

    /// Whether playback is active (even if currently paused).
    #[must_use]
    pub const fn is_playing(&self) -> bool {
        (self.state & STATE_PLAYING) != 0
    }

    /// Whether non-repeating playback has completed its duration and fade-out.
    #[must_use]
    pub const fn is_finished(&self) -> bool {
        (self.state & STATE_FINISHED) != 0
    }

    /// Active index in the effective playlist.
    #[must_use]
    pub const fn playlist_index(&self) -> usize {
        self.playlist_index
    }

    /// Current playback position within the track window, in `48,000 Hz` frames.
    #[must_use]
    pub const fn position_frames(&self) -> u64 {
        self.track_frame
    }

    /// Monotonic total `48,000 Hz` frames rendered since start or reset.
    #[must_use]
    pub const fn rendered_frames(&self) -> u64 {
        self.rendered_frames
    }

    /// Frames rendered at unity gain before fade-out begins.
    #[must_use]
    pub const fn play_frames(&self) -> u64 {
        self.play_frames
    }

    /// Frames in the integer linear fade-out tail.
    #[must_use]
    pub const fn fade_frames(&self) -> u64 {
        self.fade_frames
    }

    /// Total frames (`play_frames + fade_frames`).
    #[must_use]
    pub const fn total_frames(&self) -> u64 {
        self.total_frames
    }

    /// Album metadata of the loaded NSF file.
    #[must_use]
    pub const fn metadata(&self) -> &NsfAlbumMetadata {
        self.file.metadata()
    }

    /// Read-only access to the underlying deterministic player board.
    #[must_use]
    pub const fn board(&self) -> &NsfPlayerBoard {
        &self.board
    }

    /// Render up to `output.len()` canonical `48,000 Hz` stereo frames.
    ///
    /// Returns the number of active frames rendered; remaining elements are zeroed.
    #[must_use]
    pub fn render(&mut self, output: &mut [StereoFrame]) -> usize {
        if !self.is_playing() || self.paused() || self.is_finished() {
            output.fill([0, 0]);
            return 0;
        }
        let repeat = self.repeat();
        if !repeat && self.track_frame >= self.total_frames {
            self.set_flag(STATE_FINISHED, true);
            output.fill([0, 0]);
            return 0;
        }
        let to_render = if repeat {
            output.len()
        } else {
            let remaining = self.total_frames.saturating_sub(self.track_frame);
            let limit = usize::try_from(remaining).unwrap_or(output.len());
            output.len().min(limit)
        };
        let rendered = self.board.render(&mut output[..to_render]);
        for slot in &mut output[..rendered] {
            if !repeat && self.track_frame >= self.play_frames {
                *slot = apply_fade(*slot, self.track_frame, self.play_frames, self.fade_frames);
            }
            self.rendered_frames = self.rendered_frames.saturating_add(1);
            self.track_frame = self.track_frame.saturating_add(1);
            if repeat && self.play_frames > 0 && self.track_frame >= self.play_frames {
                self.track_frame = 0;
            }
        }
        if !repeat && self.track_frame >= self.total_frames {
            self.set_flag(STATE_FINISHED, true);
        }
        output[rendered..].fill([0, 0]);
        rendered
    }

    fn set_flag(&mut self, bit: u8, on: bool) {
        if on {
            self.state |= bit;
        } else {
            self.state &= !bit;
        }
    }
}

/// Threaded `48,000 Hz` playback controller for [`NsfPlayer`], paired with a
/// pull-based [`AudioOutput`] ring for host audio devices.
pub struct NsfAudio {
    ring: Arc<Ring>,
    sender: Option<SyncSender<Request>>,
    worker: Option<JoinHandle<Box<NsfPlayer>>>,
}

impl NsfAudio {
    /// Spawn a background NSF playback worker for `file` at `playlist_index`.
    ///
    /// # Errors
    /// Returns an error if the player board fails to initialize or the thread cannot spawn.
    pub fn spawn(
        file: NsfFile,
        playlist_index: usize,
        repeat: bool,
        volume: MasterVolume,
    ) -> io::Result<(Self, AudioOutput)> {
        let player = Box::new(NsfPlayer::new(file, playlist_index).map_err(io::Error::other)?);
        Self::spawn_player(player, repeat, volume)
    }

    /// Spawn a background NSF playback worker resuming an existing [`NsfPlayer`].
    ///
    /// # Errors
    /// Returns an error if the background audio worker thread cannot be spawned.
    pub fn spawn_player(
        mut player: Box<NsfPlayer>,
        repeat: bool,
        volume: MasterVolume,
    ) -> io::Result<(Self, AudioOutput)> {
        player.set_repeat(repeat);
        player.play();
        let ring = Arc::new(Ring::new(CAPACITY));
        let output = AudioOutput::new(ring.clone(), OUTPUT_RATE, volume, AudioFamily::MegaDrive);
        let (sender, receiver) = mpsc::sync_channel(0);
        let worker_ring = ring.clone();
        let worker = thread::Builder::new()
            .name("nes-nsf-audio".into())
            .spawn(move || run_worker(player, &receiver, &worker_ring))?;
        Ok((
            Self {
                ring,
                sender: Some(sender),
                worker: Some(worker),
            },
            output,
        ))
    }

    /// Update repeat mode live on the worker thread.
    ///
    /// # Errors
    /// Returns an error if the worker thread has exited.
    pub fn set_repeat(&mut self, repeat: bool) -> io::Result<()> {
        self.request(WorkerCommand::SetRepeat(repeat))
    }

    /// Pause or resume rendering on the worker thread.
    ///
    /// # Errors
    /// Returns an error if the worker thread has exited.
    pub fn set_paused(&mut self, paused: bool) -> io::Result<()> {
        self.request(WorkerCommand::SetPaused(paused))
    }

    /// Stop playback, reset the player to frame 0, and discard queued PCM.
    ///
    /// # Errors
    /// Returns an error if the worker thread has exited.
    pub fn stop(&mut self) -> io::Result<()> {
        self.request(WorkerCommand::Stop)
    }

    /// Stop the worker thread and return the paused [`NsfPlayer`] so playback
    /// can be resumed later without keeping a thread or audio stream open.
    #[must_use]
    pub fn pause_and_take(mut self) -> Option<Box<NsfPlayer>> {
        self.sender.take();
        let player = self.worker.take().and_then(|handle| handle.join().ok());
        self.ring.flush(QUIET);
        player.map(|mut p| {
            p.set_paused(true);
            p
        })
    }

    /// Update output gain immediately without interrupting rendering.
    pub fn set_master_volume(&self, volume: MasterVolume) {
        self.ring.volume.store(volume.packed(), Relaxed);
    }

    /// Canonical `48,000 Hz` stereo frames delivered to the consumer since start.
    #[must_use]
    pub fn frames_delivered(&self) -> u64 {
        self.ring.frames_delivered()
    }

    /// Whether the track has finished rendering and drained its queued audio.
    #[must_use]
    pub fn drained(&self) -> bool {
        Ring::mode(self.ring.gate()) == DRAINING && self.ring.observed_fill() == 0
    }

    fn request(&mut self, command: WorkerCommand) -> io::Result<()> {
        let disconnected = || io::Error::new(io::ErrorKind::BrokenPipe, "NSF audio worker exited");
        let (ack, reply) = mpsc::sync_channel(0);
        self.sender
            .as_ref()
            .ok_or_else(disconnected)?
            .send(Request { command, ack })
            .map_err(|_| disconnected())?;
        reply.recv().map_err(|_| disconnected())
    }
}

impl Drop for NsfAudio {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        self.ring.flush(QUIET);
    }
}

struct Request {
    command: WorkerCommand,
    ack: SyncSender<()>,
}

enum WorkerCommand {
    SetRepeat(bool),
    SetPaused(bool),
    Stop,
}

fn run_worker(
    mut player: Box<NsfPlayer>,
    receiver: &Receiver<Request>,
    ring: &Ring,
) -> Box<NsfPlayer> {
    ring.flush(PRIMING);
    let mut block = [[0i16; 2]; BLOCK_FRAMES];
    loop {
        let active = player.is_playing() && !player.paused() && !player.is_finished();
        let request = if active {
            if CAPACITY - ring.fill() >= BLOCK_FRAMES {
                match receiver.try_recv() {
                    Ok(request) => request,
                    Err(TryRecvError::Disconnected) => break,
                    Err(TryRecvError::Empty) => {
                        let rendered = player.render(&mut block);
                        if rendered > 0 {
                            let mut writer = ring.writer();
                            for &frame in &block[..rendered] {
                                if !writer.push(frame) {
                                    break;
                                }
                            }
                        }
                        if player.is_finished() {
                            ring.set_mode(DRAINING);
                        } else if matches!(Ring::mode(ring.gate()), PRIMING | DRAINING)
                            && ring.fill() >= PRIME_FRAMES
                        {
                            ring.unmute();
                        }
                        continue;
                    }
                }
            } else {
                match receiver.recv_timeout(REFILL_WAIT) {
                    Ok(request) => request,
                    Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => continue,
                }
            }
        } else {
            let Ok(request) = receiver.recv() else { break };
            request
        };

        match request.command {
            WorkerCommand::SetRepeat(enabled) => {
                player.set_repeat(enabled);
                if enabled && Ring::mode(ring.gate()) == DRAINING {
                    if ring.observed_fill() >= PRIME_FRAMES {
                        ring.unmute();
                    } else {
                        ring.set_mode(PRIMING);
                    }
                }
            }
            WorkerCommand::SetPaused(paused) => {
                player.set_paused(paused);
                if paused {
                    ring.flush(QUIET);
                } else if player.is_playing() && !player.is_finished() {
                    ring.flush(PRIMING);
                }
            }
            WorkerCommand::Stop => {
                player.stop();
                ring.flush(QUIET);
            }
        }
        let _ = request.ack.send(());
    }
    player
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_content::nsf::{NSF_HEADER_LEN, NSF_MAGIC, NSFE_MAGIC};

    fn push_chunk(dst: &mut Vec<u8>, id: &[u8; 4], payload: &[u8]) {
        dst.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_le_bytes());
        dst.extend_from_slice(id);
        dst.extend_from_slice(payload);
    }

    fn pulse_tone_program() -> Vec<u8> {
        let mut prg = vec![0xea; 0x30];
        let init = [
            0xa9, 0x01, 0x8d, 0x15, 0x40, // enable pulse 1
            0xa9, 0xbf, 0x8d, 0x00, 0x40, // duty 50%, const vol 15
            0xa9, 0x80, 0x8d, 0x02, 0x40, // period lo
            0xa9, 0x08, 0x8d, 0x03, 0x40, // period hi + length reload
            0x60,
        ];
        prg[..init.len()].copy_from_slice(&init);
        prg[0x20] = 0x60; // PLAY: RTS
        prg
    }

    fn synthetic_nsfe_fixture(play_ms: i32, fade_ms: i32) -> Vec<u8> {
        let mut raw = NSFE_MAGIC.to_vec();
        let mut info = Vec::new();
        info.extend_from_slice(&0x8000u16.to_le_bytes());
        info.extend_from_slice(&0x8000u16.to_le_bytes());
        info.extend_from_slice(&0x8020u16.to_le_bytes());
        info.push(0x00); // NTSC
        info.push(0x00); // APU only
        info.push(2); // 2 songs
        info.push(0);
        push_chunk(&mut raw, b"INFO", &info);
        push_chunk(&mut raw, b"DATA", &pulse_tone_program());
        push_chunk(&mut raw, b"tlbl", b"Overworld\0Boss Theme\0");
        push_chunk(&mut raw, b"taut", b"Composer A\0Composer B\0");
        push_chunk(&mut raw, b"auth", b"Test Quest\0Studio\01988\0Unit\0");
        let mut times = Vec::new();
        times.extend_from_slice(&play_ms.to_le_bytes());
        times.extend_from_slice(&120_000i32.to_le_bytes());
        push_chunk(&mut raw, b"time", &times);
        let mut fades = Vec::new();
        fades.extend_from_slice(&fade_ms.to_le_bytes());
        fades.extend_from_slice(&2_000i32.to_le_bytes());
        push_chunk(&mut raw, b"fade", &fades);
        push_chunk(&mut raw, b"NEND", &[]);
        raw
    }

    fn peak_abs(frames: &[StereoFrame]) -> i32 {
        frames.iter().fold(0, |acc, &[l, r]| {
            acc.max(i32::from(l).abs()).max(i32::from(r).abs())
        })
    }

    #[test]
    fn nsfe_player_enforces_duration_fade_out_repeat_pause_and_threaded_audio() {
        let raw = synthetic_nsfe_fixture(50, 50); // 2,400 play + 2,400 fade = 4,800 frames
        let file = NsfFile::parse(&raw).unwrap();
        assert_eq!(file.metadata().title.as_deref(), Some("Test Quest"));
        assert_eq!(file.metadata().tracks.len(), 2);
        assert_eq!(
            file.metadata().tracks[0].title.as_deref(),
            Some("Overworld")
        );
        assert_eq!(
            file.metadata().tracks[1].title.as_deref(),
            Some("Boss Theme")
        );
        assert_eq!(file.metadata().tracks[0].play_ms, 50);
        assert_eq!(file.metadata().tracks[0].fade_ms, 50);

        let mut player = NsfPlayer::new(file.clone(), 0).unwrap();
        assert_eq!(player.play_frames(), 2_400);
        assert_eq!(player.fade_frames(), 2_400);
        assert_eq!(player.total_frames(), 4_800);

        let mut body = vec![[0i16; 2]; 2_400];
        assert_eq!(player.render(&mut body), 2_400);
        assert!(peak_abs(&body[512..]) > 1_500);

        // Pause outputs silence and keeps exact position.
        player.set_paused(true);
        let mut silent = vec![[99i16; 2]; 64];
        assert_eq!(player.render(&mut silent), 0);
        assert!(silent.iter().all(|&f| f == [0, 0]));
        assert_eq!(player.position_frames(), 2_400);
        player.set_paused(false);

        // Fade-out attenuates cleanly and terminates at total_frames.
        let mut fade = vec![[0i16; 2]; 3_000];
        let rendered = player.render(&mut fade);
        assert_eq!(rendered, 2_400);
        assert!(player.is_finished());
        assert!(peak_abs(&fade[..400]) > peak_abs(&fade[2_000..2_400]));
        assert!(fade[2_400..].iter().all(|&f| f == [0, 0]));

        // Repeat keeps playing continuously past total_frames.
        let mut repeating = NsfPlayer::new(file.clone(), 0).unwrap();
        repeating.set_repeat(true);
        let mut chunk = vec![[0i16; 2]; 1_000];
        for _ in 0..7 {
            assert_eq!(repeating.render(&mut chunk), 1_000);
            assert!(!repeating.is_finished());
        }
        assert!(peak_abs(&chunk) > 1_500);
        repeating.stop();
        assert!(!repeating.is_playing());
        assert_eq!(repeating.position_frames(), 0);

        // Threaded NsfAudio streams audible 48 kHz PCM and supports pause_and_take.
        let (mut audio, mut output) =
            NsfAudio::spawn(file, 0, false, MasterVolume::default()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let mut pulled = vec![[0i16; 2]; 256];
        let mut audible = false;
        while std::time::Instant::now() < deadline {
            output.pull(&mut pulled);
            if peak_abs(&pulled) > 1_000 {
                audible = true;
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert!(audible, "NsfAudio worker must deliver audible 48 kHz PCM");
        audio.set_repeat(true).unwrap();
        let paused = audio.pause_and_take().expect("worker returned player");
        assert!(paused.paused());
        assert!(paused.repeat());
    }

    #[test]
    fn nsf1_header_parses_and_renders_via_nsf_file() {
        let mut raw = vec![0u8; NSF_HEADER_LEN];
        raw[..5].copy_from_slice(NSF_MAGIC);
        raw[5] = 1;
        raw[6] = 1;
        raw[7] = 1;
        raw[8..10].copy_from_slice(&0x8000u16.to_le_bytes());
        raw[10..12].copy_from_slice(&0x8000u16.to_le_bytes());
        raw[12..14].copy_from_slice(&0x8020u16.to_le_bytes());
        raw[0x0e..0x17].copy_from_slice(b"Chip Tune");
        raw.extend_from_slice(&pulse_tone_program());

        let file = NsfFile::parse(&raw).unwrap();
        assert_eq!(file.metadata().badge_label(), "NSF");
        assert_eq!(file.metadata().source_label, "NSF · RP2A03");
        let mut player = NsfPlayer::new(file, 0).unwrap();
        let mut pcm = vec![[0i16; 2]; 1_024];
        assert_eq!(player.render(&mut pcm), 1_024);
        assert!(peak_abs(&pcm[256..]) > 1_500);
    }
}
