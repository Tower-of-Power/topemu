// SPDX-License-Identifier: MPL-2.0
#![allow(unsafe_code)]
use std::{
    ffi::c_void,
    io,
    num::NonZeroU32,
    ptr::{self, NonNull},
    rc::Rc,
    sync::{Arc, Mutex},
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
use top_runtime::{
    AudioDevice, AudioOutput, MasterVolume,
    editor_audio::{EditorAudio, EditorGeneration, SAMPLE_RATE},
};

type Shared = Arc<Mutex<Option<Playback>>>;

/// A desktop-owned default output. Per-session streams share this logical
/// device; dropping either session cannot close another session's stream.
#[derive(Clone)]
pub struct SdlAudioOutput(Rc<Output>);

struct Output {
    device: SDL_AudioDeviceID,
    subsystem: AudioSubsystem,
}

impl Drop for Output {
    fn drop(&mut self) {
        // SAFETY: this is the last main-thread owner of the opened device.
        unsafe {
            SDL_CloseAudioDevice(self.device);
        }
    }
}

impl SdlAudioOutput {
    /// Open the default device once, retaining SDL's default-device migration.
    /// # Errors
    /// Returns SDL errors opening or resuming the device.
    pub fn open(audio: AudioSubsystem) -> io::Result<Self> {
        super::AUDIO_ATTEMPTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let pcm = SDL_AudioSpec {
            format: SDL_AUDIO_S16,
            channels: 2,
            freq: 48_000,
        };
        // SAFETY: SDL audio is initialized; the spec is live for this call.
        let device =
            unsafe { SDL_OpenAudioDevice(SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK, &raw const pcm) };
        if device == 0 {
            return Err(super::sdl_error());
        }
        let output = Self(Rc::new(Output {
            device,
            subsystem: audio,
        }));
        // SAFETY: the owned device is valid. Failure drops and closes it.
        super::sdl_ok(unsafe { SDL_ResumeAudioDevice(device) })?;
        Ok(output)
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
            let pcm = SDL_AudioSpec {
                format: SDL_AUDIO_S16,
                channels: 2,
                freq: i32::try_from(source_rate.unwrap_or(rate).get()).map_err(io::Error::other)?,
            };
            let stream = SDL_CreateAudioStream(&raw const pcm, &raw const physical);
            let playback = Playback {
                stream: NonNull::new(stream).ok_or_else(super::sdl_error)?,
                output: ptr::null_mut(),
            };
            super::sdl_ok(SDL_BindAudioStream(self.0.device, stream))?;
            let playback = Arc::new(Mutex::new(Some(playback)));
            Ok((
                SdlAudio {
                    playback,
                    buffer_samples: u32::try_from(frames).ok(),
                    output: self.clone(),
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
    output: SdlAudioOutput,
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
            self.preview = Some(self.transport.stream.output.editor_track(volume)?);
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

// SAFETY: SDL's stream APIs used after opening are thread-safe. SDL serializes
// access to the callback, which alone uses the boxed output while installed.
unsafe impl Send for Playback {}

impl SdlAudio {
    /// SDL's active driver for this default playback stream.
    #[must_use]
    pub fn driver(&self) -> &str {
        self.output.0.subsystem.current_audio_driver()
    }

    /// Device buffer size reported by SDL, in sample frames despite the legacy name.
    #[must_use]
    pub const fn buffer_samples(&self) -> Option<u32> {
        self.buffer_samples
    }

    /// Retain the logical device that owns this stream, including while paused.
    #[must_use]
    pub fn retained_output(&self) -> SdlAudioOutput {
        self.output.clone()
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
        self.output = output.clone();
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
        assert_eq!(headless.open_windows(), 0);
    }
}
