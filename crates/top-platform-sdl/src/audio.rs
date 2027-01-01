// SPDX-License-Identifier: MPL-2.0
#![allow(unsafe_code)]
use std::{
    ffi::c_void,
    io,
    num::NonZeroU32,
    ptr::{self, NonNull},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use sdl3::AudioSubsystem;
use sdl3_sys::everything::{
    SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK, SDL_AUDIO_S16, SDL_AudioDeviceID, SDL_AudioSpec,
    SDL_AudioStream, SDL_BindAudioStream, SDL_ClearAudioStream, SDL_CloseAudioDevice,
    SDL_CreateAudioStream, SDL_DestroyAudioStream, SDL_GetAudioDeviceFormat,
    SDL_GetAudioStreamDevice, SDL_LockAudioStream, SDL_OpenAudioDevice, SDL_PutAudioStreamData,
    SDL_ResumeAudioDevice, SDL_SetAudioStreamGetCallback, SDL_UnbindAudioStream,
    SDL_UnlockAudioStream,
};
use sdl3_sys::{
    hints::{SDL_HINT_AUDIO_DEVICE_SAMPLE_FRAMES, SDL_HINT_AUDIO_DRIVER, SDL_ResetHint},
    init::{SDL_INIT_AUDIO, SDL_InitSubSystem, SDL_QuitSubSystem, SDL_WasInit},
};
use top_activity::{activity, small_step};
use top_runtime::{
    AudioDevice, AudioOutput, MasterVolume,
    editor_audio::{EditorAudio, EditorGeneration, SAMPLE_RATE},
};

type Shared = Arc<Mutex<Option<Playback>>>;

/// SDL streams alive in this process. SDL destroys every stream when its
/// audio subsystem quits, so a driver change waits for none to be left.
static LIVE_STREAMS: AtomicUsize = AtomicUsize::new(0);
/// Logical playback devices opened here and not yet closed.
static OPEN_OUTPUTS: AtomicUsize = AtomicUsize::new(0);

/// Hint names, as SDL spells them.
const AUDIO_DRIVER_HINT: &str = "SDL_AUDIO_DRIVER";
const SAMPLE_FRAMES_HINT: &str = "SDL_AUDIO_DEVICE_SAMPLE_FRAMES";

/// SDL's own drivers that make no sound a player can hear.
const SILENT_DRIVERS: [&str; 2] = ["dummy", "disk"];

/// How the next playback device opens: which device and how large a buffer.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OutputChoice {
    /// A device name from [`playback_devices`], or empty for the system
    /// default, which SDL moves to follow the operating system's choice.
    pub device: String,
    /// The device buffer in sample frames, or 0 for SDL's own size.
    pub sample_frames: u32,
}

/// A desktop-owned output. Per-session streams share this logical device;
/// dropping either session cannot close another session's stream.
#[derive(Clone)]
pub struct SdlAudioOutput(Rc<Output>);

struct Output {
    device: SDL_AudioDeviceID,
    /// The physical device asked for, or the default-playback id.
    requested: SDL_AudioDeviceID,
    /// Keeps SDL audio initialized while the device is open.
    _subsystem: AudioSubsystem,
}

impl Drop for Output {
    fn drop(&mut self) {
        // SAFETY: this is the last main-thread owner of the opened device.
        unsafe {
            SDL_CloseAudioDevice(self.device);
        }
        OPEN_OUTPUTS.fetch_sub(1, Ordering::Relaxed);
    }
}

/// The names of the playback devices SDL can open now, in SDL's order.
/// Devices without a name are left out.
#[must_use]
pub fn playback_devices(audio: &AudioSubsystem) -> Vec<String> {
    audio
        .audio_playback_device_ids()
        .map(|ids| ids.iter().filter_map(|id| id.name().ok()).collect())
        .unwrap_or_default()
}

/// The driver SDL audio runs on, or empty while it is not running, as
/// between the two halves of a failed driver change.
#[must_use]
pub fn active_audio_driver() -> &'static str {
    // SAFETY: SDL returns null or a static NUL-terminated name.
    let name = unsafe { sdl3_sys::audio::SDL_GetCurrentAudioDriver() };
    if name.is_null() {
        return "";
    }
    // SAFETY: checked non-null above; the name lives as long as the program.
    unsafe { std::ffi::CStr::from_ptr(name) }
        .to_str()
        .unwrap_or("")
}

/// The audio drivers this SDL build has that make sound, in SDL's order.
#[must_use]
pub fn audio_drivers() -> Vec<String> {
    sdl3::audio::drivers()
        .filter(|name| !SILENT_DRIVERS.contains(name))
        .map(str::to_owned)
        .collect()
}

/// Ask SDL for `driver` when the audio subsystem next starts, or for its
/// automatic choice when empty. An `SDL_AUDIO_DRIVER` environment variable
/// still wins, as SDL gives it priority over a normal hint.
pub fn prefer_audio_driver(driver: &str) {
    if driver.is_empty() {
        // SAFETY: the name is a static NUL-terminated SDL hint name.
        unsafe {
            SDL_ResetHint(SDL_HINT_AUDIO_DRIVER);
        }
    } else {
        sdl3::hint::set(AUDIO_DRIVER_HINT, driver);
    }
}

/// Restart SDL's audio subsystem on `driver` (empty: automatic) without
/// touching video or input. Every stream and output must be gone first;
/// park game streams with [`SdlAudio::suspend`]. If the driver does not
/// start, SDL's automatic choice is started instead and the error returned.
/// # Errors
/// Returns [`io::ErrorKind::ResourceBusy`], with audio unchanged, while a
/// stream or output is still open or another owner keeps the subsystem
/// initialized; or the driver's start error after falling back to the
/// automatic driver.
pub fn switch_audio_driver(driver: &str) -> io::Result<()> {
    let streams = LIVE_STREAMS.load(Ordering::Relaxed);
    let outputs = OPEN_OUTPUTS.load(Ordering::Relaxed);
    if streams != 0 || outputs != 0 {
        return Err(io::Error::new(
            io::ErrorKind::ResourceBusy,
            format!("{streams} audio streams and {outputs} outputs are still open"),
        ));
    }
    // SAFETY: called on the main thread with no stream or device of ours
    // open, so SDL's teardown frees nothing this crate still points to.
    // The subsystem handle stays valid: it only carries SDL's init count,
    // which the matching init below restores.
    unsafe {
        SDL_QuitSubSystem(SDL_INIT_AUDIO);
        if SDL_WasInit(SDL_INIT_AUDIO).0 != 0 {
            // Another owner holds a reference: restore ours and stop.
            let _ = SDL_InitSubSystem(SDL_INIT_AUDIO);
            return Err(io::Error::new(
                io::ErrorKind::ResourceBusy,
                "another part of the program keeps SDL audio running",
            ));
        }
        prefer_audio_driver(driver);
        if SDL_InitSubSystem(SDL_INIT_AUDIO) {
            return Ok(());
        }
        let error = super::sdl_error();
        prefer_audio_driver("");
        if SDL_InitSubSystem(SDL_INIT_AUDIO) {
            Err(error)
        } else {
            Err(io::Error::other(format!(
                "{error}; the automatic audio driver did not start either: {}",
                sdl3::get_error()
            )))
        }
    }
}

impl SdlAudioOutput {
    /// Open the default device once, retaining SDL's default-device migration.
    /// # Errors
    /// Returns SDL errors opening or resuming the device.
    pub fn open(audio: AudioSubsystem) -> io::Result<Self> {
        Self::open_with(audio, &OutputChoice::default())
    }

    /// Open the chosen device with the chosen buffer length.
    /// # Errors
    /// Returns [`io::ErrorKind::NotFound`] if no playback device has the
    /// chosen name, or SDL errors opening or resuming the device.
    pub fn open_with(audio: AudioSubsystem, choice: &OutputChoice) -> io::Result<Self> {
        super::AUDIO_ATTEMPTS.fetch_add(1, Ordering::Relaxed);
        let name = if choice.device.is_empty() {
            "the default device"
        } else {
            choice.device.as_str()
        };
        let _step = small_step!(Audio, "Open the audio output: {name}");
        let requested = if choice.device.is_empty() {
            SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK
        } else {
            audio
                .audio_playback_device_ids()
                .map_err(io::Error::other)?
                .into_iter()
                .find(|id| id.name().is_ok_and(|name| name == choice.device))
                .map(|id| id.id())
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::NotFound,
                        format!("no playback device is named {:?}", choice.device),
                    )
                })?
        };
        // SDL reads the buffer size when a physical device opens.
        if choice.sample_frames == 0 {
            // SAFETY: the name is a static NUL-terminated SDL hint name.
            unsafe {
                SDL_ResetHint(SDL_HINT_AUDIO_DEVICE_SAMPLE_FRAMES);
            }
        } else {
            sdl3::hint::set(SAMPLE_FRAMES_HINT, &choice.sample_frames.to_string());
        }
        let pcm = SDL_AudioSpec {
            format: SDL_AUDIO_S16,
            channels: 2,
            freq: 48_000,
        };
        // SAFETY: SDL audio is initialized; the spec is live for this call.
        let device = unsafe { SDL_OpenAudioDevice(requested, &raw const pcm) };
        if device == 0 {
            return Err(super::sdl_error());
        }
        OPEN_OUTPUTS.fetch_add(1, Ordering::Relaxed);
        let output = Self(Rc::new(Output {
            device,
            requested,
            _subsystem: audio,
        }));
        // SAFETY: the owned device is valid. Failure drops and closes it.
        super::sdl_ok(unsafe { SDL_ResumeAudioDevice(device) })?;
        if top_activity::enabled() {
            activity!(
                Info,
                Audio,
                "Audio output: {name}, driver {}, {} frames in its buffer",
                active_audio_driver(),
                output
                    .buffer_frames()
                    .map_or_else(|| "unknown".into(), |frames| frames.to_string()),
            );
        }
        Ok(output)
    }

    /// Whether an SDL device-removed event's id names this output: its
    /// logical device, or the physical device it was opened on. The
    /// default output is never removed; SDL moves it instead.
    #[must_use]
    pub fn is_device(&self, which: u32) -> bool {
        which != 0
            && (self.0.device == which
                || (self.0.requested != SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK
                    && self.0.requested == which))
    }

    /// SDL's id for this logical device, as device events carry it.
    #[must_use]
    pub fn device_id(&self) -> u32 {
        self.0.device.0
    }

    /// The device's buffer in sample frames, as SDL opened it.
    #[must_use]
    pub fn buffer_frames(&self) -> Option<u32> {
        let mut physical = SDL_AudioSpec::default();
        let mut frames = 0;
        // SAFETY: this owner keeps the device alive; both pointers are live.
        let ok =
            unsafe { SDL_GetAudioDeviceFormat(self.0.device, &raw mut physical, &raw mut frames) };
        ok.then(|| u32::try_from(frames).ok()).flatten()
    }

    /// Bind an independent callback stream without reopening the output device.
    /// # Errors
    /// Returns format, allocation or stream-binding errors from SDL.
    pub fn stream(&self) -> io::Result<(SdlAudio, SdlAudioDevice)> {
        let (owner, rate) = self.create_stream(None)?;
        let device = SdlAudioDevice {
            playback: owner.playback.clone(),
            rate,
            buffer_frames: owner.buffer_samples,
        };
        Ok((owner, device))
    }

    /// Bind a stopped editor transport at its canonical rate. SDL handles
    /// conversion if the physical playback format differs.
    /// # Errors
    /// Returns worker startup or SDL stream setup errors.
    pub fn editor_stream(&self, volume: MasterVolume) -> io::Result<SdlEditorAudio> {
        Ok(SdlEditorAudio {
            transport: self.editor_track(volume)?,
            preview: None,
        })
    }

    /// Bind a caller-owned 48 kHz [`AudioOutput`] onto a new SDL playback
    /// stream. SDL converts to the physical device format when needed.
    ///
    /// # Errors
    /// Returns SDL stream creation or binding errors.
    pub fn attach_48khz(&self, output: AudioOutput) -> io::Result<SdlAudio> {
        let (stream, _) = self.create_stream(NonZeroU32::new(SAMPLE_RATE))?;
        stream.with_playback(|playback| {
            playback.start(output);
            Ok(())
        })?;
        Ok(stream)
    }

    fn editor_track(&self, volume: MasterVolume) -> io::Result<EditorTrack> {
        let (editor, output) = EditorAudio::spawn(volume)?;
        let (stream, _) = self.create_stream(NonZeroU32::new(SAMPLE_RATE))?;
        stream.with_playback(|playback| {
            playback.start(output);
            Ok(())
        })?;
        Ok(EditorTrack { stream, editor })
    }

    fn create_stream(&self, source_rate: Option<NonZeroU32>) -> io::Result<(SdlAudio, NonZeroU32)> {
        // SAFETY: this owner keeps the device alive, and all spec pointers are
        // live. Playback's RAII destructor owns every newly allocated stream.
        unsafe {
            let mut physical = SDL_AudioSpec::default();
            let mut frames = 0;
            super::sdl_ok(SDL_GetAudioDeviceFormat(
                self.0.device,
                &raw mut physical,
                &raw mut frames,
            ))?;
            let rate = u32::try_from(physical.freq)
                .ok()
                .and_then(NonZeroU32::new)
                .ok_or_else(|| io::Error::other("SDL returned an invalid playback rate"))?;
            let source = source_rate.unwrap_or(rate);
            let pcm = SDL_AudioSpec {
                format: SDL_AUDIO_S16,
                channels: 2,
                freq: i32::try_from(source.get()).map_err(io::Error::other)?,
            };
            let stream = SDL_CreateAudioStream(&raw const pcm, &raw const physical);
            let playback = Playback::new(NonNull::new(stream).ok_or_else(super::sdl_error)?);
            super::sdl_ok(SDL_BindAudioStream(self.0.device, stream))?;
            let playback = Arc::new(Mutex::new(Some(playback)));
            Ok((
                SdlAudio {
                    playback,
                    buffer_samples: u32::try_from(frames).ok(),
                    output: Some(self.clone()),
                    source_rate: source,
                    parked: None,
                },
                rate,
            ))
        }
    }
}

/// Keeps SDL audio alive on the main thread while the runtime owns the consumer.
pub struct SdlAudio {
    playback: Shared,
    /// Device buffer size reported by `SDL_GetAudioDeviceFormat`, in sample frames.
    buffer_samples: Option<u32>,
    /// The logical device the stream is on; `None` while suspended.
    output: Option<SdlAudioOutput>,
    /// The PCM rate fed into the stream, kept across a move to another device.
    source_rate: NonZeroU32,
    /// The runtime's consumer while suspended, with no SDL stream.
    parked: Option<Box<AudioOutput>>,
}

/// Pulls signed stereo PCM at the playback device's sample rate.
pub struct SdlAudioDevice {
    playback: Shared,
    rate: NonZeroU32,
    buffer_frames: Option<u32>,
}

/// Editor transport and its callback stream. The stream is retired before
/// the render worker is joined.
pub struct SdlEditorAudio {
    transport: EditorTrack,
    preview: Option<EditorTrack>,
}

struct EditorTrack {
    stream: SdlAudio,
    editor: EditorAudio,
}

impl SdlEditorAudio {
    /// Start or replace playback at the given canonical sample cursor.
    /// # Errors
    /// Returns an invalid cursor, an exited worker or an SDL stream error.
    pub fn play(&mut self, generation: EditorGeneration, cursor: u64) -> io::Result<()> {
        let track = &mut self.transport;
        track
            .stream
            .flush_after(|| track.editor.play(generation, cursor))
    }

    /// Start a headless cartridge preview on the transport stream.
    ///
    /// # Errors
    /// Returns preview startup, worker or SDL stream errors.
    pub fn play_hardware(
        &mut self,
        generation: top_runtime::editor_audio::HardwarePreview,
    ) -> io::Result<()> {
        let track = &mut self.transport;
        track
            .stream
            .flush_after(|| track.editor.play_hardware(generation))
    }

    /// Take an asynchronous transport failure, if any.
    #[must_use]
    pub fn take_error(&self) -> Option<io::Error> {
        self.transport.editor.take_error()
    }

    /// Play a one-shot audition on a second stream on the same logical device.
    /// # Errors
    /// Returns worker startup or SDL stream setup errors.
    pub fn audition(
        &mut self,
        generation: EditorGeneration,
        volume: MasterVolume,
    ) -> io::Result<()> {
        if self.preview.is_none() {
            let output = self
                .transport
                .stream
                .output
                .clone()
                .ok_or_else(|| io::Error::other("the editor's audio output is closed"))?;
            self.preview = Some(output.editor_track(volume)?);
        }
        if let Some(track) = &mut self.preview {
            track
                .stream
                .flush_after(|| track.editor.play(generation, 0))?;
        }
        Ok(())
    }

    /// Stop the audition stream and discard its queued PCM.
    /// # Errors
    /// Returns an exited worker or an SDL stream error.
    pub fn release_audition(&mut self) -> io::Result<()> {
        if let Some(preview) = &mut self.preview {
            preview.stream.flush_after(|| preview.editor.stop())?;
        }
        Ok(())
    }

    /// Discard pending PCM and replay the current generation to the cursor.
    /// # Errors
    /// Returns an invalid cursor, an exited worker or an SDL stream error.
    pub fn seek(&mut self, cursor: u64) -> io::Result<()> {
        let track = &mut self.transport;
        track.stream.flush_after(|| track.editor.seek(cursor))
    }

    /// Stop playback and clear both the producer and SDL queues.
    /// # Errors
    /// Returns an exited worker or an SDL stream error.
    pub fn stop(&mut self) -> io::Result<()> {
        let track = &mut self.transport;
        let transport = track.stream.flush_after(|| track.editor.stop());
        transport.and(self.release_audition())
    }

    /// Repeat the generation loop window at its exclusive end.
    /// # Errors
    /// Returns an error if the worker has exited.
    pub fn set_loop(&mut self, enabled: bool) -> io::Result<()> {
        self.transport.editor.set_loop(enabled)
    }

    #[must_use]
    pub fn frames_delivered(&self) -> u64 {
        self.transport.editor.frames_delivered()
    }

    #[must_use]
    pub fn drained(&self) -> bool {
        self.transport.editor.drained()
    }

    pub fn set_master_volume(&self, volume: MasterVolume) {
        self.transport.editor.set_master_volume(volume);
        if let Some(preview) = &self.preview {
            preview.editor.set_master_volume(volume);
        }
    }
}

struct Playback {
    stream: NonNull<SDL_AudioStream>,
    output: *mut AudioOutput,
}

impl Playback {
    /// Own a stream SDL just created. Counted until dropped.
    fn new(stream: NonNull<SDL_AudioStream>) -> Self {
        LIVE_STREAMS.fetch_add(1, Ordering::Relaxed);
        Self {
            stream,
            output: ptr::null_mut(),
        }
    }

    /// Detach the callback and hand back its consumer, if one is installed.
    fn take_output(&mut self) -> Option<Box<AudioOutput>> {
        // SAFETY: detaching waits for a running callback to return, after
        // which no SDL thread uses the pointer, which came from Box::into_raw.
        unsafe {
            SDL_SetAudioStreamGetCallback(self.stream.as_ptr(), None, ptr::null_mut());
            let output = std::mem::replace(&mut self.output, ptr::null_mut());
            (!output.is_null()).then(|| Box::from_raw(output))
        }
    }
}

// SAFETY: SDL's stream APIs used after opening are thread-safe. SDL serializes
// access to the callback, which alone uses the boxed output while installed.
unsafe impl Send for Playback {}

impl SdlAudio {
    /// SDL's active driver for this playback stream.
    #[must_use]
    #[allow(clippy::unused_self)] // One driver serves every stream; kept per stream for callers.
    pub fn driver(&self) -> &'static str {
        active_audio_driver()
    }

    /// Device buffer size reported by SDL, in sample frames despite the legacy name.
    #[must_use]
    pub const fn buffer_samples(&self) -> Option<u32> {
        self.buffer_samples
    }

    /// Retain the logical device that owns this stream, including while
    /// paused. `None` while suspended.
    #[must_use]
    pub fn retained_output(&self) -> Option<SdlAudioOutput> {
        self.output.clone()
    }

    /// Whether the stream is parked with no SDL stream or device.
    #[must_use]
    pub const fn is_suspended(&self) -> bool {
        self.output.is_none()
    }

    /// Park the runtime's consumer and destroy the SDL stream, releasing
    /// the device, so the device or SDL's driver can be replaced while the
    /// game keeps running. Samples the game produces meanwhile are dropped
    /// by its ring, as when paused. Idempotent.
    pub fn suspend(&mut self) {
        let playback = self
            .playback
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(mut playback) = playback
            && let Some(output) = playback.take_output()
        {
            self.parked = Some(output);
        }
        self.output = None;
    }

    /// Give a suspended stream a new SDL stream on `output`, at the source
    /// rate the runtime already produces, with the parked consumer. SDL
    /// converts if the new device runs at another rate. A live stream is
    /// moved: it is suspended first.
    /// # Errors
    /// Returns SDL stream creation or binding errors; the stream stays
    /// suspended and can be restored again.
    pub fn restore_on(&mut self, output: &SdlAudioOutput) -> io::Result<()> {
        if !self.is_suspended() {
            self.suspend();
        }
        let (fresh, _) = output.create_stream(Some(self.source_rate))?;
        let mut playback = fresh
            .playback
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .ok_or_else(|| io::Error::other("audio stream is closed"))?;
        if let Some(mut consumer) = self.parked.take() {
            consumer.discard_pending();
            playback.start(*consumer);
        }
        *self
            .playback
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(playback);
        self.buffer_samples = fresh.buffer_samples;
        self.output = Some(output.clone());
        Ok(())
    }

    /// Open the default playback device on the SDL main thread.
    ///
    /// # Errors
    /// Returns SDL errors opening the stream or configuring the PCM format.
    pub fn open(audio: AudioSubsystem) -> io::Result<(Self, SdlAudioDevice)> {
        SdlAudioOutput::open(audio)?.stream()
    }

    /// Unbind this stream and discard SDL's buffered PCM. Other streams and
    /// the device remain live.
    /// # Errors
    /// Returns an error if SDL cannot clear the stream.
    pub fn pause(&self) -> io::Result<()> {
        let mut guard = self
            .playback
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(playback) = guard.as_mut() {
            let stream = playback.stream.as_ptr();
            // SAFETY: the live stream is exclusively controlled by the guard.
            unsafe {
                SDL_UnbindAudioStream(stream);
                super::sdl_ok(SDL_ClearAudioStream(stream))?;
            }
        }
        Ok(())
    }

    /// Whether this live stream is unbound from its playback device.
    #[must_use]
    pub fn is_paused(&self) -> bool {
        let guard = self
            .playback
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.as_ref().is_some_and(|playback| {
            // SAFETY: the guard keeps the stream live.
            unsafe { SDL_GetAudioStreamDevice(playback.stream.as_ptr()) == 0 }
        })
    }

    /// Restore a paused stream on a retained or reopened device, dropping
    /// game PCM accumulated while it was unbound.
    /// # Errors
    /// Returns a rebind error or an error if still bound to another device.
    pub fn resume_on(&mut self, output: &SdlAudioOutput) -> io::Result<()> {
        let mut guard = self
            .playback
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(playback) = guard.as_mut() {
            let stream = playback.stream.as_ptr();
            // SAFETY: when unbound, this stream has no callback user and
            // the guard excludes callback registration and stream teardown.
            unsafe {
                let bound = SDL_GetAudioStreamDevice(stream);
                if bound == output.0.device {
                    super::sdl_ok(SDL_LockAudioStream(stream))?;
                    let _lock = StreamLock(playback.stream);
                    if let Some(consumer) = playback.output.as_mut() {
                        consumer.discard_pending();
                    }
                    super::sdl_ok(SDL_ClearAudioStream(stream))?;
                } else {
                    if bound != 0 {
                        return Err(io::Error::other("pause the audio stream before moving it"));
                    }
                    if let Some(consumer) = playback.output.as_mut() {
                        consumer.discard_pending();
                    }
                    super::sdl_ok(SDL_BindAudioStream(output.0.device, stream))?;
                }
            }
        }
        self.output = Some(output.clone());
        Ok(())
    }

    fn with_playback<T>(
        &self,
        action: impl FnOnce(&mut Playback) -> io::Result<T>,
    ) -> io::Result<T> {
        let mut guard = self
            .playback
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        action(
            guard
                .as_mut()
                .ok_or_else(|| io::Error::other("audio stream is closed"))?,
        )
    }

    fn flush_after(&self, action: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
        self.with_playback(|playback| {
            let stream = playback.stream;
            // SAFETY: the guard keeps the stream live. The SDL lock excludes
            // a callback between invalidating the runtime ring and clearing
            // SDL's own queue. The worker does not need the callback to run.
            super::sdl_ok(unsafe { SDL_LockAudioStream(stream.as_ptr()) })?;
            let _lock = StreamLock(stream);
            action()?;
            super::sdl_ok(unsafe { SDL_ClearAudioStream(stream.as_ptr()) })
        })
    }
}

impl AudioDevice for SdlAudioDevice {
    fn sample_rate(&self) -> NonZeroU32 {
        self.rate
    }

    fn buffer_frames(&self) -> Option<u32> {
        self.buffer_frames
    }

    fn start(&mut self, output: AudioOutput) {
        let mut guard = self
            .playback
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(playback) = guard.as_mut() else {
            return;
        };
        playback.start(output);
    }
}

struct StreamLock(NonNull<SDL_AudioStream>);

impl Drop for StreamLock {
    fn drop(&mut self) {
        // SAFETY: the caller holds this live stream's SDL lock.
        unsafe { SDL_UnlockAudioStream(self.0.as_ptr()) };
    }
}

impl Playback {
    fn start(&mut self, output: AudioOutput) {
        let output = Box::into_raw(Box::new(output));
        // SAFETY: the pointer remains owned by playback. SDL waits for any old
        // callback to finish before replacing it, so the old box can be freed.
        unsafe {
            if SDL_SetAudioStreamGetCallback(self.stream.as_ptr(), Some(pull), output.cast()) {
                self.drop_output();
                self.output = output;
            } else {
                // SDL rejects only a null stream, which NonNull excludes.
                drop(Box::from_raw(output));
                unreachable!("SDL rejected a non-null stream");
            }
        }
    }
}

impl Drop for SdlAudio {
    fn drop(&mut self) {
        // Close before the subsystem can shut down and destroy its streams.
        self.playback
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
    }
}

impl Drop for SdlAudioDevice {
    fn drop(&mut self) {
        self.playback
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
    }
}

impl Playback {
    /// The caller has already detached or replaced the callback.
    unsafe fn drop_output(&mut self) {
        let output = std::mem::replace(&mut self.output, ptr::null_mut());
        if !output.is_null() {
            // SAFETY: the pointer came from Box::into_raw and has no users.
            drop(unsafe { Box::from_raw(output) });
        }
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        // SAFETY: this is the unique owner. Detach first, which waits for any
        // callback still using the output. Destroy unbinds this stream.
        unsafe {
            SDL_SetAudioStreamGetCallback(self.stream.as_ptr(), None, ptr::null_mut());
            SDL_DestroyAudioStream(self.stream.as_ptr());
            self.drop_output();
        }
        LIVE_STREAMS.fetch_sub(1, Ordering::Relaxed);
    }
}

unsafe extern "C" fn pull(
    data: *mut c_void,
    stream: *mut SDL_AudioStream,
    additional: i32,
    _: i32,
) {
    const FRAME_BYTES: usize = size_of::<[i16; 2]>();
    // SDL requests time-critical scheduling on its CoreAudio playback
    // thread. This QoS request can help if that policy was unavailable.
    top_runtime::thread_priority::interactive();
    // SAFETY: SDL serializes the calls with the live pointer installed in start.
    let output = unsafe { &mut *data.cast::<AudioOutput>() };
    let mut buffer = [[0_i16; 2]; 256];
    let mut frames = usize::try_from(additional)
        .unwrap_or_default()
        .div_ceil(FRAME_BYTES);
    while frames != 0 {
        let count = frames.min(buffer.len());
        let pcm = &mut buffer[..count];
        output.pull(pcm);
        // SAFETY: SDL copies count complete frames from the live stack buffer.
        let bytes = i32::try_from(size_of_val(pcm)).unwrap();
        if !unsafe { SDL_PutAudioStreamData(stream, pcm.as_ptr().cast(), bytes) } {
            break;
        }
        frames -= count;
    }
}

/// Main-thread push stream for normalized CD audio. SDL resamples to the device.
pub struct CddaStream(SdlAudio);

impl SdlAudioOutput {
    /// # Errors
    /// Returns SDL stream creation or binding errors.
    pub fn cdda_stream(&self) -> io::Result<CddaStream> {
        self.create_stream(NonZeroU32::new(44_100))
            .map(|(stream, _)| CddaStream(stream))
    }
}

impl CddaStream {
    /// # Errors
    /// Returns SDL playback errors. The last sector flushes resampler lookahead.
    pub fn put(&self, raw: &[u8; 2352], last: bool) -> io::Result<()> {
        #[cfg(target_endian = "big")]
        let swapped = {
            let mut bytes = *raw;
            for pair in bytes.chunks_exact_mut(2) {
                pair.swap(0, 1);
            }
            bytes
        };
        #[cfg(target_endian = "big")]
        let raw = &swapped;
        self.0.with_playback(|p| {
            // SAFETY: the playback lock keeps the bound stream live. SDL copies
            // exactly one sector from the fixed-size buffer before returning.
            unsafe {
                super::sdl_ok(SDL_PutAudioStreamData(
                    p.stream.as_ptr(),
                    raw.as_ptr().cast(),
                    2352,
                ))?;
                if last {
                    super::sdl_ok(sdl3_sys::audio::SDL_FlushAudioStream(p.stream.as_ptr()))?;
                }
            }
            Ok(())
        })
    }

    /// # Errors
    /// Returns SDL errors querying unconsumed source bytes.
    pub fn queued_sectors(&self) -> io::Result<u32> {
        self.0.with_playback(|p| {
            // SAFETY: the guard keeps the stream alive during this query.
            let bytes = unsafe { sdl3_sys::audio::SDL_GetAudioStreamQueued(p.stream.as_ptr()) };
            u32::try_from(bytes)
                .map(|n| n.div_ceil(2352))
                .map_err(|_| super::sdl_error())
        })
    }

    /// # Errors
    /// Returns SDL gain errors.
    pub fn set_volume(&self, master: MasterVolume, level: u8) -> io::Result<()> {
        let gain = if master.muted {
            0.
        } else {
            f32::from(master.percent()) * f32::from(level.min(100)) / 10_000.
        };
        self.0.with_playback(|p| {
            // SAFETY: the guard keeps the stream alive and gain is finite.
            super::sdl_ok(unsafe {
                sdl3_sys::audio::SDL_SetAudioStreamGain(p.stream.as_ptr(), gain)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdl3_sys::everything::{
        SDL_GetAudioStreamAvailable, SDL_GetAudioStreamData, SDL_PauseAudioDevice,
    };
    use std::time::{Duration, Instant};
    use top_runtime::editor_audio::{EventLog, sample_tick};
    use top_sound_rig::{MdWrite, TimedWrite};

    fn tone() -> EditorGeneration {
        let events = [0x85, 0x03, 0x90]
            .into_iter()
            .enumerate()
            .map(|(seq, value)| TimedWrite {
                tick: seq as u64 * 32,
                seq: seq as u64,
                write: MdWrite::PsgWrite { value },
            })
            .collect();
        EditorGeneration::from_ticks(
            Arc::new(EventLog::new(events).unwrap()),
            false,
            sample_tick(2048, false),
            Some(sample_tick(512, false)),
        )
        .unwrap()
    }

    fn pcm(editor: &SdlEditorAudio) -> [i16; 512] {
        let mut pcm = [0; 512];
        editor
            .transport
            .stream
            .with_playback(|playback| {
                let bytes = i32::try_from(size_of_val(&pcm)).unwrap();
                // SAFETY: the paused device keeps this test the sole consumer.
                // SDL invokes the installed stream callback to supply this buffer.
                let read = unsafe {
                    SDL_GetAudioStreamData(playback.stream.as_ptr(), pcm.as_mut_ptr().cast(), bytes)
                };
                assert_eq!(read, bytes);
                Ok(())
            })
            .unwrap();
        pcm
    }

    fn wait_for(editor: &SdlEditorAudio, predicate: impl Fn(&[i16]) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let frames = pcm(editor);
            if predicate(&frames) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "SDL audio callback did not reach expected state"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn suspended_stream_moves_to_a_reopened_output_with_its_consumer(sdl: &sdl3::Sdl) {
        let audio = sdl.audio().unwrap();
        let first = SdlAudioOutput::open(audio.clone()).unwrap();
        assert!(first.is_device(first.0.device.0));
        assert!(!first.is_device(0));
        let mut editor = first.editor_stream(MasterVolume::default()).unwrap();
        editor.set_loop(true).unwrap();

        editor.transport.stream.suspend();
        assert!(editor.transport.stream.is_suspended());
        assert!(editor.transport.stream.parked.is_some());
        assert!(editor.transport.stream.retained_output().is_none());
        editor.transport.stream.suspend(); // Idempotent.
        drop(first);

        let choice = OutputChoice {
            device: String::new(),
            sample_frames: 512,
        };
        let second = SdlAudioOutput::open_with(audio.clone(), &choice).unwrap();
        editor.transport.stream.restore_on(&second).unwrap();
        assert!(!editor.transport.stream.is_suspended());
        assert!(editor.transport.stream.parked.is_none());
        editor
            .transport
            .stream
            .with_playback(|playback| {
                assert!(!playback.output.is_null());
                Ok(())
            })
            .unwrap();
        // SAFETY: this test owns the live device; reads below are the only consumer.
        assert!(unsafe { SDL_PauseAudioDevice(second.0.device) });
        editor.play(tone(), 0).unwrap();
        wait_for(&editor, |frames| frames.iter().any(|&v| v != 0));

        let missing = OutputChoice {
            device: "No such playback device".into(),
            sample_frames: 0,
        };
        assert!(matches!(
            SdlAudioOutput::open_with(audio, &missing),
            Err(error) if error.kind() == io::ErrorKind::NotFound
        ));
        assert!(!audio_drivers().iter().any(|name| name == "dummy"));
    }

    #[test]
    fn dummy_callback_flushes_generations_and_unmutes_after_loop_wrap() {
        let headless = crate::init_headless().unwrap();
        let sdl = crate::init().unwrap();
        let device = SdlAudioOutput::open(sdl.audio().unwrap()).unwrap();
        // SAFETY: this test owns the live device. Demand reads exercise the same
        // callback path without a race against the dummy device's consumer.
        assert!(unsafe { SDL_PauseAudioDevice(device.0.device) });
        let mut editor = device.editor_stream(MasterVolume::default()).unwrap();
        editor.set_loop(true).unwrap();
        editor.play(tone(), 0).unwrap();
        wait_for(&editor, |frames| frames.iter().any(|&v| v != 0));

        editor
            .transport
            .stream
            .with_playback(|playback| {
                // SAFETY: the paused device cannot call back. These pointers are
                // the live stream and its exact registered callback data.
                unsafe {
                    pull(playback.output.cast(), playback.stream.as_ptr(), 1024, 1024);
                    assert!(SDL_GetAudioStreamAvailable(playback.stream.as_ptr()) > 0);
                }
                Ok(())
            })
            .unwrap();
        let silent = EditorGeneration::new(Arc::new(EventLog::default()), false, 4096).unwrap();
        editor.play(silent, 0).unwrap();
        assert!(pcm(&editor).iter().all(|&v| v == 0));

        editor.set_master_volume(MasterVolume::new(100, true));
        editor.play(tone(), 0).unwrap();
        wait_for(&editor, |frames| {
            editor.frames_delivered() > 4096 && frames.iter().all(|&v| v == 0)
        });
        editor.set_master_volume(MasterVolume::default());
        wait_for(&editor, |frames| frames.iter().any(|&v| v != 0));
        drop(editor);
        drop(device);
        // Keep both SDL audio tests on one thread: sdl3 checks init thread identity.
        suspended_stream_moves_to_a_reopened_output_with_its_consumer(&sdl);
        assert_eq!(headless.open_windows(), 0);
    }
}
