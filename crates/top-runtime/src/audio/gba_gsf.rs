// SPDX-License-Identifier: MPL-2.0
//! Headless GSF / miniGSF player and threaded `48,000 Hz` host audio worker
//! (M-GBA, `#629`).
//!
//! # Overview
//!
//! `top_content::gsf` resolves the container into a program image. The player
//! mounts it on a private [`System<Gba>`] with the open BIOS and a direct
//! boot identity (cartridge or multiboot), runs it field by field and keeps
//! only the PCM. Nothing is saved, no input is fed and no picture is taken,
//! so a track is a pure function of its files. A restart mounts a fresh
//! machine. Tracks end by the `length` and `fade` tags.
//!
//! # References
//!
//! - `crates/top-content/src/gsf.rs` (container specification).
//! - `crates/top-core/src/gba/firmware.rs` (direct boot presets).
//! - `crates/top-runtime/src/audio/nes_nsf.rs` (transport precedent).

use std::{
    collections::VecDeque,
    fmt, io,
    num::{NonZeroU32, NonZeroU64},
    path::Path,
    sync::{
        Arc,
        atomic::Ordering::Relaxed,
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use sha2::{Digest, Sha256};
use top_content::gsf::{self, GsfError, GsfImage, GsfTags, GsfTarget};
use top_core::{
    System,
    av::{FrameSink, PcmBatch, PixelCode, Span},
    gba::{
        GBA_BEHAVIOR_EPOCH, Gba, GbaBoot, GbaCartConfig, GbaConfig, GbaConsole, GbaContent, GbaCut,
        GbaEntry, GbaFirmwareSource, GbaIdentity, GbaTimebase, MediaId, cart, layout_identity,
        resolve_gba_firmware,
    },
};

use super::{
    AudioFamily, AudioOutput, MasterVolume, StereoFrame,
    ring::{DRAINING, PRIMING, QUIET, Ring},
};

/// Canonical output sample rate in Hz.
pub const OUTPUT_SAMPLE_RATE: u32 = 48_000;

/// Non-zero `48,000 Hz` output rate constructed without panicking.
const OUTPUT_RATE: NonZeroU32 = NonZeroU32::MIN.saturating_add(OUTPUT_SAMPLE_RATE - 1);

/// Play time of a track with no `length` tag.
pub const DEFAULT_PLAY_MS: u32 = 150_000;
/// Fade of a track with neither `length` nor `fade` tags.
pub const DEFAULT_FADE_MS: u32 = 10_000;

/// Scheduler ticks per machine step: one LCD field.
const STEP: u64 = 280_896 * GbaTimebase::MASTER_CYCLE;

const BLOCK_FRAMES: usize = 256;
const PRIME_FRAMES: usize = 16 * BLOCK_FRAMES;
const CAPACITY: usize = 2 * PRIME_FRAMES;
const REFILL_WAIT: Duration = Duration::from_millis(2);

const STATE_PLAYING: u8 = 1 << 0;
const STATE_PAUSED: u8 = 1 << 1;
const STATE_REPEAT: u8 = 1 << 2;
const STATE_FINISHED: u8 = 1 << 3;

/// Errors returned when loading or mounting a GSF file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GsfFileError {
    /// Container or library chain rejected.
    Container(GsfError),
    /// The core refused the program image.
    Machine(String),
}

impl fmt::Display for GsfFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Container(err) => err.fmt(f),
            Self::Machine(detail) => write!(f, "GSF player machine error: {detail}"),
        }
    }
}

impl std::error::Error for GsfFileError {}

impl From<GsfError> for GsfFileError {
    fn from(value: GsfError) -> Self {
        Self::Container(value)
    }
}

/// Track metadata from a file's own tags.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GsfTrackMetadata {
    pub title: Option<String>,
    pub game: Option<String>,
    pub artist: Option<String>,
    pub play_ms: u32,
    pub fade_ms: u32,
}

impl GsfTrackMetadata {
    fn from_tags(tags: &GsfTags) -> Self {
        let text = |name| tags.get(name).map(str::to_owned);
        let length = tags.length_ms().filter(|&ms| ms > 0);
        let fade = tags
            .fade_ms()
            .unwrap_or(if length.is_some() { 0 } else { DEFAULT_FADE_MS });
        Self {
            title: text("title"),
            game: text("game"),
            artist: text("artist"),
            play_ms: length.unwrap_or(DEFAULT_PLAY_MS),
            fade_ms: fade,
        }
    }

    /// Read the tags of `path` without loading its program.
    ///
    /// # Errors
    /// Rejects files that are not GSF containers.
    pub fn from_file(path: &Path) -> Result<Self, GsfFileError> {
        Ok(Self::from_tags(&gsf::read_gsf_tags(path)?))
    }

    /// Play time plus fade in milliseconds.
    #[must_use]
    pub const fn total_duration_ms(&self) -> u32 {
        self.play_ms.saturating_add(self.fade_ms)
    }

    /// Game and artist, when the file names either.
    #[must_use]
    pub fn subtitle(&self) -> Option<String> {
        match (self.game.as_deref(), self.artist.as_deref()) {
            (Some(game), Some(artist)) => Some(format!("{game} · {artist}")),
            (Some(one), None) | (None, Some(one)) => Some(one.to_owned()),
            (None, None) => None,
        }
    }
}

/// A resolved GSF track ready to mount.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GsfFile {
    image: GsfImage,
    metadata: GsfTrackMetadata,
}

impl GsfFile {
    /// Wrap a resolved program image.
    #[must_use]
    pub fn new(image: GsfImage) -> Self {
        let metadata = GsfTrackMetadata::from_tags(&image.tags);
        Self { image, metadata }
    }

    /// Load a `.gsf` or `.minigsf` file and its libraries.
    ///
    /// # Errors
    /// As [`gsf::load_gsf_file`].
    pub fn from_file(path: &Path) -> Result<Self, GsfFileError> {
        Ok(Self::new(gsf::load_gsf_file(path)?))
    }

    #[must_use]
    pub const fn metadata(&self) -> &GsfTrackMetadata {
        &self.metadata
    }

    fn mount(&self) -> Result<System<Gba>, GsfFileError> {
        let machine = |detail: String| GsfFileError::Machine(detail);
        let rom: Box<[u8]> = self.image.rom.clone().into();
        let media = MediaId {
            len: rom.len() as u64,
            sha256: Sha256::digest(&rom).into(),
        };
        let (entry, content) = match self.image.target {
            GsfTarget::Cartridge => (GbaEntry::DirectCart, GbaContent::Cartridge(media)),
            GsfTarget::Multiboot => (GbaEntry::DirectMultiboot, GbaContent::Multiboot(media)),
        };
        let (boot, bios): (GbaBoot, _) = resolve_gba_firmware(GbaFirmwareSource::Open, entry, None)
            .map_err(|error| machine(format!("{error:?}")))?;
        let cartridge = GbaCartConfig::default();
        let save = cart::SaveHardware::None;
        System::new_gba(GbaConfig {
            identity: GbaIdentity {
                console: GbaConsole::Agb001,
                boot,
                content,
                wiring_sha256: GbaConfig::wiring_digest(save, &cartridge),
                save_hardware: save,
                extensions_sha256: [0; 32],
                clock_rev: 1,
                tie_rev: 1,
                frame_cut_rev: 1,
                audio_rev: 1,
                behavior_epoch: GBA_BEHAVIOR_EPOCH,
                schema_sha256: layout_identity(),
            },
            instance: NonZeroU64::MIN,
            bios,
            rom,
            cartridge,
        })
        .map_err(|error| machine(format!("{error:?}")))
    }
}

struct PcmSink<'a>(&'a mut VecDeque<StereoFrame>);

impl FrameSink for PcmSink<'_> {
    fn wants_pixels(&self) -> bool {
        false
    }

    fn span(&mut self, _: Span, _: &[PixelCode]) {}

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.0.extend(batch.frames.iter().copied());
    }
}

fn ms_to_frames(ms: u32) -> u64 {
    u64::from(ms) * u64::from(OUTPUT_SAMPLE_RATE) / 1_000
}

fn apply_fade(frame: StereoFrame, pos: u64, play_frames: u64, fade_frames: u64) -> StereoFrame {
    let remaining = fade_frames.saturating_sub(pos.saturating_sub(play_frames));
    if remaining == 0 {
        return [0, 0];
    }
    frame.map(|sample| {
        let scaled = i128::from(sample) * i128::from(remaining) / i128::from(fade_frames);
        i16::try_from(scaled).unwrap_or(0)
    })
}

/// One GSF track rendered to canonical PCM, with duration, fade, repeat,
/// pause and stop.
pub struct GsfPlayer {
    file: GsfFile,
    system: System<Gba>,
    pending: VecDeque<StereoFrame>,
    play_frames: u64,
    fade_frames: u64,
    total_frames: u64,
    track_frame: u64,
    rendered_frames: u64,
    state: u8,
}

impl GsfPlayer {
    /// Mount `file` at its start.
    ///
    /// # Errors
    /// Returns [`GsfFileError::Machine`] if the core refuses the image.
    pub fn new(file: GsfFile) -> Result<Self, GsfFileError> {
        let system = file.mount()?;
        let play_frames = ms_to_frames(file.metadata.play_ms);
        let fade_frames = ms_to_frames(file.metadata.fade_ms);
        Ok(Self {
            file,
            system,
            pending: VecDeque::new(),
            play_frames,
            fade_frames,
            total_frames: play_frames.saturating_add(fade_frames),
            track_frame: 0,
            rendered_frames: 0,
            state: STATE_PLAYING,
        })
    }

    /// Restart the track on a freshly mounted machine.
    pub fn reset(&mut self) {
        // The same image mounted when the player was built.
        if let Ok(system) = self.file.mount() {
            self.system = system;
        }
        self.pending.clear();
        self.track_frame = 0;
        self.rendered_frames = 0;
        self.set_flag(STATE_FINISHED, false);
    }

    /// Run fields until `wanted` frames are queued or the machine stops
    /// producing them.
    fn fill(&mut self, wanted: usize) {
        while self.pending.len() < wanted {
            let before = self.pending.len();
            let target = GbaCut::new(self.system.gba_cut().edge().saturating_add(STEP));
            if self
                .system
                .run_to(target, &mut PcmSink(&mut self.pending))
                .is_err()
                || self.pending.len() == before
            {
                break;
            }
        }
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

    /// Metadata of the loaded track.
    #[must_use]
    pub const fn metadata(&self) -> &GsfTrackMetadata {
        &self.file.metadata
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
        let wanted = if repeat {
            output.len()
        } else {
            let remaining = self.total_frames.saturating_sub(self.track_frame);
            output
                .len()
                .min(usize::try_from(remaining).unwrap_or(output.len()))
        };
        self.fill(wanted);
        let rendered = wanted.min(self.pending.len());
        for (slot, mut frame) in output.iter_mut().zip(self.pending.drain(..rendered)) {
            if !repeat && self.track_frame >= self.play_frames {
                frame = apply_fade(frame, self.track_frame, self.play_frames, self.fade_frames);
            }
            *slot = frame;
            self.rendered_frames = self.rendered_frames.saturating_add(1);
            self.track_frame = self.track_frame.saturating_add(1);
            if repeat && self.play_frames > 0 && self.track_frame >= self.play_frames {
                self.track_frame = 0;
            }
        }
        // A machine that stops producing audio ends the track.
        if rendered < wanted || (!repeat && self.track_frame >= self.total_frames) {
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

/// Threaded `48,000 Hz` playback controller for [`GsfPlayer`], paired with a
/// pull-based [`AudioOutput`] ring for host audio devices.
pub struct GsfAudio {
    ring: Arc<Ring>,
    sender: Option<SyncSender<Request>>,
    worker: Option<JoinHandle<Box<GsfPlayer>>>,
}

impl GsfAudio {
    /// Spawn a background GSF playback worker for `file`.
    ///
    /// # Errors
    /// Returns an error if the machine fails to mount or the thread cannot spawn.
    pub fn spawn(
        file: NsfFile,
        playlist_index: usize,
        repeat: bool,
        volume: MasterVolume,
    ) -> io::Result<(Self, AudioOutput)> {
        let player = Box::new(GsfPlayer::new(file).map_err(io::Error::other)?);
        Self::spawn_player(player, repeat, volume)
    }

    /// Spawn a background GSF playback worker resuming an existing [`GsfPlayer`].
    ///
    /// # Errors
    /// Returns an error if the background audio worker thread cannot be spawned.
    pub fn spawn_player(
        mut player: Box<GsfPlayer>,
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
            .name("gba-gsf-audio".into())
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

    /// Stop the worker thread and return the paused [`GsfPlayer`] so playback
    /// can be resumed later without keeping a thread or audio stream open.
    #[must_use]
    pub fn pause_and_take(mut self) -> Option<Box<GsfPlayer>> {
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
        let disconnected = || io::Error::new(io::ErrorKind::BrokenPipe, "GSF audio worker exited");
        let (ack, reply) = mpsc::sync_channel(0);
        self.sender
            .as_ref()
            .ok_or_else(disconnected)?
            .send(Request { command, ack })
            .map_err(|_| disconnected())?;
        reply.recv().map_err(|_| disconnected())
    }
}

impl Drop for GsfAudio {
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
    mut player: Box<GsfPlayer>,
    receiver: &Receiver<Request>,
    ring: &Ring,
) -> Box<GsfPlayer> {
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
    use std::io::Write as _;

    /// ARM code that starts PSG channel 1 (about 512 Hz) and spins.
    const TONE: [u32; 15] = [
        0xe3a0_0301, // mov r0, #0x04000000
        0xe3a0_1080, // mov r1, #0x80
        0xe1c0_18b4, // strh r1, [r0, #0x84]  SOUNDCNT_X
        0xe3a0_1c11, // mov r1, #0x1100
        0xe381_1077, // orr r1, r1, #0x77
        0xe1c0_18b0, // strh r1, [r0, #0x80]  SOUNDCNT_L
        0xe3a0_1002, // mov r1, #2
        0xe1c0_18b2, // strh r1, [r0, #0x82]  SOUNDCNT_H
        0xe3a0_1a0f, // mov r1, #0xf000
        0xe381_1080, // orr r1, r1, #0x80
        0xe1c0_16b2, // strh r1, [r0, #0x62]  SOUND1CNT_H
        0xe3a0_1c87, // mov r1, #0x8700
        0xe1c0_16b4, // strh r1, [r0, #0x64]  SOUND1CNT_X
        0xeaff_fffe, // b .
        0,
    ];

    fn container(tags: &str) -> Vec<u8> {
        let code: Vec<u8> = TONE.iter().flat_map(|word| word.to_le_bytes()).collect();
        let mut section = Vec::new();
        for value in [0x0800_0000, 0x0800_0000, u32::try_from(code.len()).unwrap()] {
            section.extend_from_slice(&value.to_le_bytes());
        }
        section.extend_from_slice(&code);
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&section).unwrap();
        let packed = encoder.finish().unwrap();
        let mut out = b"PSF\x22".to_vec();
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&u32::try_from(packed.len()).unwrap().to_le_bytes());
        out.extend_from_slice(&crc32fast::hash(&packed).to_le_bytes());
        out.extend_from_slice(&packed);
        out.extend_from_slice(b"[TAG]");
        out.extend_from_slice(tags.as_bytes());
        out
    }

    fn file(tags: &str) -> GsfFile {
        let image = gsf::load_gsf(&container(tags), &mut |name| Err(name.to_owned())).unwrap();
        GsfFile::new(image)
    }

    fn swing(frames: &[StereoFrame]) -> i32 {
        let left = frames.iter().map(|frame| i32::from(frame[0]));
        left.clone().max().unwrap_or(0) - left.min().unwrap_or(0)
    }

    #[test]
    fn untagged_tracks_get_the_default_window() {
        let metadata = file("title=Tone").metadata().clone();
        assert_eq!(metadata.play_ms, DEFAULT_PLAY_MS);
        assert_eq!(metadata.fade_ms, DEFAULT_FADE_MS);
        assert_eq!(metadata.title.as_deref(), Some("Tone"));
        assert_eq!(file("length=2").metadata().fade_ms, 0);
    }

    #[test]
    fn a_tone_is_audible_ends_at_its_fade_and_restarts_identically() {
        let mut player = GsfPlayer::new(file("length=0.1\nfade=0.1")).unwrap();
        let mut first = vec![[0i16; 2]; 4_800];
        assert_eq!(player.render(&mut first), 4_800);
        assert!(swing(&first[2_400..]) > 1_000);
        let mut tail = vec![[0i16; 2]; 6_000];
        assert_eq!(player.render(&mut tail), 4_800);
        assert!(player.is_finished());
        assert!(swing(&tail[..1_000]) > swing(&tail[3_800..4_800]));
        player.play();
        let mut again = vec![[0i16; 2]; 4_800];
        assert_eq!(player.render(&mut again), 4_800);
        assert_eq!(first, again);
    }
}
