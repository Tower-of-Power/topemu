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
    SDL_AudioStream, SDL_BindAudioStream, SDL_CloseAudioDevice, SDL_CreateAudioStream,
    SDL_DestroyAudioStream, SDL_GetAudioDeviceFormat, SDL_OpenAudioDevice, SDL_PutAudioStreamData,
    SDL_ResumeAudioDevice, SDL_SetAudioStreamGetCallback,
};
use top_runtime::{AudioDevice, AudioOutput};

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
                freq: physical.freq,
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
                    playback: playback.clone(),
                    buffer_samples: u32::try_from(frames).ok(),
                    output: self.clone(),
                },
                SdlAudioDevice { playback, rate },
            ))
        }
    }
}

/// Keeps SDL audio alive on the main thread while the runtime owns the consumer.
pub struct SdlAudio {
    playback: Shared,
    buffer_samples: Option<u32>,
    output: SdlAudioOutput,
}

/// Pulls signed stereo PCM at the playback device's sample rate.
pub struct SdlAudioDevice {
    playback: Shared,
    rate: NonZeroU32,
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

    #[must_use]
    pub const fn buffer_samples(&self) -> Option<u32> {
        self.buffer_samples
    }

    /// Open the default playback device on the SDL main thread.
    ///
    /// # Errors
    /// Returns SDL errors opening the stream or configuring the PCM format.
    pub fn open(audio: AudioSubsystem) -> io::Result<(Self, SdlAudioDevice)> {
        SdlAudioOutput::open(audio)?.stream()
    }
}

impl AudioDevice for SdlAudioDevice {
    fn sample_rate(&self) -> NonZeroU32 {
        self.rate
    }

    fn start(&mut self, output: AudioOutput) {
        let mut guard = self
            .playback
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(playback) = guard.as_mut() else {
            return;
        };
        let output = Box::into_raw(Box::new(output));
        // SAFETY: the pointer remains owned by playback. SDL waits for any old
        // callback to finish before replacing it, so the old box can be freed.
        unsafe {
            if SDL_SetAudioStreamGetCallback(playback.stream.as_ptr(), Some(pull), output.cast()) {
                playback.drop_output();
                playback.output = output;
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
        // callback still using the output. Destroy also closes the device.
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
