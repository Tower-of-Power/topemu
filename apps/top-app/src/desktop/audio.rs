// SPDX-License-Identifier: MPL-2.0
//! The desktop's audio output: one logical device that game, editor and
//! library streams share. The global Audio page chooses its driver, device
//! and buffer (UX-A9, #1224); a change reopens the output while a game keeps
//! running, by parking the game's stream and giving it a new one.
use std::io;

use top_i18n::t;
use top_platform_sdl::{
    AudioSubsystem, OutputChoice, SdlAudio, SdlAudioOutput, SdlEditorAudio, active_audio_driver,
    audio_drivers, playback_devices, switch_audio_driver,
};
use top_runtime::{MasterVolume, RuntimeOptions, config::Config};
use top_ui::settings::AudioOutputPage;

use super::Desktop;

/// The sample rate a latency in milliseconds is converted at. SDL scales
/// the buffer if the device runs at another rate.
const LATENCY_RATE: u32 = 48_000;

/// Latency choices on the Audio page, in milliseconds; 0 is automatic.
pub(super) const LATENCY_CHOICES: [u16; 6] = [0, 10, 20, 40, 80, 160];

/// The output the config asks for: SDL driver and device choice.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct Wanted {
    pub(super) driver: String,
    pub(super) choice: OutputChoice,
}

impl Wanted {
    pub(super) fn from_config(config: &Config) -> Self {
        Self {
            driver: config.audio_driver.clone(),
            choice: OutputChoice {
                device: config.audio_device.clone(),
                sample_frames: u32::from(config.audio_latency_ms) * LATENCY_RATE / 1000,
            },
        }
    }
}

pub(super) struct DesktopAudio {
    editor: Option<SdlEditorAudio>,
    output: Option<SdlAudioOutput>,
    subsystem: Result<AudioSubsystem, String>,
    /// The driver SDL audio was last started with ("" automatic).
    driver: String,
    /// How the output opens. The device is cleared for the session when
    /// the chosen one is missing or unplugged.
    choice: OutputChoice,
    /// A change made while Music owns the output, applied on leaving it.
    pending: Option<Wanted>,
    /// Player-facing messages for the shell to show.
    notices: Vec<String>,
}

impl DesktopAudio {
    pub(super) const fn new(subsystem: Result<AudioSubsystem, String>) -> Self {
        Self {
            editor: None,
            output: None,
            subsystem,
            driver: String::new(),
            choice: OutputChoice {
                device: String::new(),
                sample_frames: 0,
            },
            pending: None,
            notices: Vec::new(),
        }
    }

    /// Start from what the config asks for, before the first output opens.
    /// The driver was already applied when SDL audio started.
    pub(super) fn configure(&mut self, wanted: Wanted) {
        self.driver = wanted.driver;
        self.choice = wanted.choice;
    }

    /// SDL's audio subsystem, if it started.
    pub(super) fn subsystem(&self) -> Option<&AudioSubsystem> {
        self.subsystem.as_ref().ok()
    }

    /// The open output, if any stream has needed one.
    pub(super) const fn output(&self) -> Option<&SdlAudioOutput> {
        self.output.as_ref()
    }

    /// Player-facing messages since the last call.
    pub(super) fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    pub(super) fn set_master_volume(&self, volume: MasterVolume) {
        if let Some(editor) = &self.editor {
            editor.set_master_volume(volume);
        }
    }

    pub(super) fn shutdown(&mut self) {
        self.editor = None;
        self.output = None;
    }

    /// Open the chosen output if none is open. A chosen device that is
    /// missing or fails falls back to the system default for the session,
    /// with a notice.
    pub(super) fn ensure_output(&mut self) -> io::Result<&SdlAudioOutput> {
        if self.output.is_none() {
            let audio = self.subsystem.clone().map_err(io::Error::other)?;
            let output = match SdlAudioOutput::open_with(audio.clone(), &self.choice) {
                Ok(output) => output,
                Err(error) if !self.choice.device.is_empty() => {
                    let lost = std::mem::take(&mut self.choice.device);
                    // Say so only once the default output is open.
                    let output = SdlAudioOutput::open_with(audio, &self.choice)?;
                    self.notices.push(t!(
                        "shell-audio-device-fallback",
                        device = lost,
                        error = error.to_string()
                    ));
                    output
                }
                Err(error) => return Err(error),
            };
            self.output = Some(output);
        }
        Ok(self.output.as_ref().unwrap())
    }

    /// Reopen the output for `wanted` while `streams` (the running games)
    /// keep their runtimes: each is parked, the old output closes, SDL's
    /// driver restarts if it changed, and each stream resumes on the new
    /// output. With no stream, the output only closes, and the next stream
    /// opens the new one. While Music owns the output, the change waits
    /// for it to close. The caller stops library playback first.
    /// # Errors
    /// Returns the first error opening the output or restoring a stream.
    /// Streams that could not be restored stay parked, silent, and are
    /// tried again on the next reopen.
    pub(super) fn reopen(
        &mut self,
        streams: &mut [&mut SdlAudio],
        wanted: Wanted,
    ) -> io::Result<()> {
        if self.editor.is_some() {
            self.pending = Some(wanted);
            self.notices.push(t!("shell-audio-change-after-music"));
            return Ok(());
        }
        self.pending = None;
        for stream in streams.iter_mut() {
            stream.suspend();
        }
        self.output = None;
        if wanted.driver != self.driver && self.subsystem.is_ok() {
            match switch_audio_driver(&wanted.driver) {
                Ok(()) => self.driver.clone_from(&wanted.driver),
                Err(error) => {
                    // Busy: the old driver still runs. Otherwise SDL fell
                    // back to its automatic driver.
                    if error.kind() != io::ErrorKind::ResourceBusy {
                        self.driver.clear();
                    }
                    self.notices.push(t!(
                        "shell-audio-driver-failed",
                        driver = wanted.driver.clone(),
                        error = error.to_string()
                    ));
                }
            }
        }
        self.choice = wanted.choice;
        if streams.is_empty() {
            // Nothing plays: the next stream opens the new output.
            return Ok(());
        }
        let output = self.ensure_output()?.clone();
        let mut result = Ok(());
        for stream in streams.iter_mut() {
            let restored = stream.restore_on(&output);
            if result.is_ok() {
                result = restored;
            }
        }
        result
    }

    /// The chosen output device was removed: fall back to the system
    /// default and move `streams` there. Whether `which` was ours.
    pub(super) fn device_removed(
        &mut self,
        which: u32,
        streams: &mut [&mut SdlAudio],
    ) -> io::Result<bool> {
        if !self
            .output
            .as_ref()
            .is_some_and(|output| output.is_device(which))
        {
            return Ok(false);
        }
        let lost = std::mem::take(&mut self.choice.device);
        // Empty: already on the default (a reopen deferred by Music).
        if !lost.is_empty() {
            self.notices
                .push(t!("shell-audio-device-unplugged", device = lost));
        }
        let wanted = Wanted {
            driver: self.driver.clone(),
            choice: self.choice.clone(),
        };
        // Music keeps its streams on the lost device until it closes.
        self.reopen(streams, wanted).map(|()| true)
    }

    /// SDL migrates the default device across physical output changes. If
    /// stream setup or rebind fails, discard the cached logical device and
    /// retry once. The unbound game stream can also bind to the replacement.
    fn on_output<T>(
        &mut self,
        mut bind: impl FnMut(&SdlAudioOutput) -> io::Result<T>,
    ) -> io::Result<T> {
        if let Ok(value) = bind(self.ensure_output()?) {
            return Ok(value);
        }
        self.output = None;
        let result = bind(self.ensure_output()?);
        if result.is_err() {
            self.output = None;
        }
        result
    }

    fn enter_editor(
        &mut self,
        game: Option<&mut SdlAudio>,
        volume: MasterVolume,
    ) -> io::Result<&mut SdlEditorAudio> {
        if self.editor.is_none() {
            let result = (|| {
                if let Some(stream) = game.as_deref() {
                    stream.pause()?;
                }
                self.on_output(|output| output.editor_stream(volume))
            })();
            match result {
                Ok(editor) => self.editor = Some(editor),
                Err(error) => {
                    // Restore game playback even when editor startup fails.
                    return match self.resume_game(game) {
                        Ok(()) => Err(error),
                        Err(restore) => Err(io::Error::other(format!(
                            "{error}. Could not restore game audio: {restore}"
                        ))),
                    };
                }
            }
        }
        Ok(self.editor.as_mut().unwrap())
    }

    pub(super) fn drop_editor(&mut self) {
        self.editor = None;
    }

    fn leave_editor(&mut self, game: Option<&mut SdlAudio>) -> io::Result<()> {
        self.drop_editor();
        if let Some(wanted) = self.pending.take() {
            // The change made while Music was open: the game's paused
            // stream moves straight to the new output.
            let mut streams: Vec<&mut SdlAudio> = game.into_iter().collect();
            return self.reopen(&mut streams, wanted);
        }
        self.resume_game(game)
    }

    fn resume_game(&mut self, game: Option<&mut SdlAudio>) -> io::Result<()> {
        if let Some(game) = game.filter(|stream| stream.is_paused())
            && let Err(error) = self.on_output(|output| game.resume_on(output))
        {
            let original = game.retained_output().ok_or(error)?;
            game.resume_on(&original)?;
            self.output = Some(original);
        }
        Ok(())
    }
}

impl<I: top_runtime::input::InputProvider + Clone + 'static> Desktop<I> {
    /// Music mode enters here and uses the returned transport for live edits.
    pub(super) fn enter_editor_audio(&mut self) -> io::Result<&mut SdlEditorAudio> {
        let game = self
            .game
            .as_mut()
            .and_then(|game| game.audio_owner.as_mut());
        self.audio
            .enter_editor(game, self.config.settings.master_volume)
    }

    pub(super) fn editor_audio(&mut self) -> Option<&mut SdlEditorAudio> {
        self.audio.editor.as_mut()
    }

    pub(super) fn leave_editor_audio(&mut self) -> io::Result<()> {
        self.audio.leave_editor(
            self.game
                .as_mut()
                .and_then(|game| game.audio_owner.as_mut()),
        )
    }

    /// Apply the Audio page's driver, device and latency now, without
    /// restarting the game: its stream moves to the reopened output.
    pub(super) fn reopen_audio(&mut self) {
        let wanted = Wanted::from_config(&self.config.settings);
        // A navigation cue still playing would keep the old output open
        // and the driver busy (UX-D5).
        self.nav_sounds.close();
        // Library playback pauses with its album and position (UX-C4) and
        // resumes on the new output when played again.
        self.soundtrack.yield_audio();
        let game = self
            .game
            .as_mut()
            .and_then(|game| game.audio_owner.as_mut());
        let second = self
            .compare
            .as_mut()
            .and_then(|compare| compare.running_mut().audio_owner.as_mut());
        let mut streams: Vec<&mut SdlAudio> = game.into_iter().chain(second).collect();
        let result = self.audio.reopen(&mut streams, wanted);
        drop(streams);
        if let Err(error) = result {
            self.report(t!("shell-audio-reopen-failed", error = error.to_string()));
        }
        self.flush_audio_notices();
    }

    /// Handle playback devices SDL removed in this pump: if one is the
    /// chosen output, fall back to the default and say so. Also shows
    /// notices from outputs opened elsewhere. Whether anything was shown.
    pub(super) fn poll_audio(&mut self, removed: &[u32]) -> bool {
        for &which in removed {
            // The cue's stream would keep the removed output open (UX-D5).
            self.nav_sounds.close();
            let game = self
                .game
                .as_mut()
                .and_then(|game| game.audio_owner.as_mut());
            let second = self
                .compare
                .as_mut()
                .and_then(|compare| compare.running_mut().audio_owner.as_mut());
            let mut streams: Vec<&mut SdlAudio> = game.into_iter().chain(second).collect();
            let result = self.audio.device_removed(which, &mut streams);
            drop(streams);
            match result {
                Ok(true) => {
                    self.soundtrack.yield_audio();
                }
                Ok(false) => {}
                Err(error) => {
                    self.report(t!("shell-audio-reopen-failed", error = error.to_string()));
                }
            }
        }
        self.flush_audio_notices()
    }

    /// Show the audio output's notices. Whether there were any.
    fn flush_audio_notices(&mut self) -> bool {
        let notices = self.audio.take_notices();
        let any = !notices.is_empty();
        for notice in notices {
            self.report(notice);
        }
        any
    }

    /// The global Audio page's output rows, as SDL reports them now.
    pub(super) fn audio_output_page(&self) -> AudioOutputPage {
        let settings = &self.config.settings;
        let subsystem = self.audio.subsystem();
        AudioOutputPage {
            drivers: audio_drivers(),
            driver: settings.audio_driver.clone(),
            active_driver: if subsystem.is_some() {
                active_audio_driver().to_owned()
            } else {
                String::new()
            },
            devices: subsystem.map(playback_devices).unwrap_or_default(),
            device: settings.audio_device.clone(),
            latency_choices: LATENCY_CHOICES.to_vec(),
            latency_ms: settings.audio_latency_ms,
            buffer_frames: self.audio.output().and_then(SdlAudioOutput::buffer_frames),
        }
    }

    pub(super) fn set_audio_driver(&mut self, driver: String) {
        if self.config.settings.audio_driver != driver {
            self.config.settings.audio_driver = driver;
            self.save_config();
            self.reopen_audio();
        }
    }

    pub(super) fn set_audio_device(&mut self, device: String) {
        if self.config.settings.audio_device != device {
            self.config.settings.audio_device = device;
            self.save_config();
            self.reopen_audio();
        }
    }

    pub(super) fn set_audio_latency(&mut self, milliseconds: u16) {
        if self.config.settings.audio_latency_ms != milliseconds {
            self.config.settings.audio_latency_ms = milliseconds;
            self.save_config();
            self.reopen_audio();
        }
    }

    pub(super) fn start_game_audio(
        &mut self,
        staged: &crate::launch::Staged,
        options: &mut RuntimeOptions,
    ) -> Option<SdlAudio> {
        // A starting game takes the audio: the soundtrack pauses (UX-C4).
        self.soundtrack.yield_audio();
        if self.audio.output.is_none() {
            let _open = staged.trace.step("audio_device_open");
            if let Err(error) = self.audio.ensure_output() {
                self.report(format!("Audio device unavailable: {error}"));
                return None;
            }
        }
        let _stream = staged.trace.step("audio_stream_setup_on_retained_device");
        match self.audio.output.as_ref().unwrap().stream() {
            Ok((owner, device)) => {
                // A game can now start while the editor owns the output.
                if self.audio.editor.is_some()
                    && let Err(error) = owner.pause()
                {
                    self.report(format!("Could not pause game audio for Music: {error}"));
                }
                options.audio_device = Box::new(device);
                Some(owner)
            }
            Err(error) => {
                self.audio.output = None;
                self.report(format!("Audio stream unavailable: {error}"));
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use top_runtime::{
        AudioDevice as _,
        editor_audio::{EditorAudio, EditorGeneration, EventLog},
    };

    fn choice(device: &str, sample_frames: u32) -> Wanted {
        Wanted {
            driver: String::new(),
            choice: OutputChoice {
                device: device.into(),
                sample_frames,
            },
        }
    }

    #[test]
    fn wanted_output_follows_the_config_with_automatic_defaults() {
        let mut config = Config::default();
        assert_eq!(Wanted::from_config(&config), Wanted::default());
        config.audio_driver = "pipewire".into();
        config.audio_device = "USB Headset".into();
        config.audio_latency_ms = 20;
        assert_eq!(
            Wanted::from_config(&config),
            Wanted {
                driver: "pipewire".into(),
                choice: OutputChoice {
                    device: "USB Headset".into(),
                    sample_frames: 960,
                },
            }
        );
        assert_eq!(LATENCY_CHOICES[0], 0);
    }

    #[test]
    fn a_latency_change_reopens_the_output_under_a_running_game_stream() {
        crate::sdl_tests::on_sdl_thread(|| {
            let headless = top_platform_sdl::init_headless().unwrap();
            let sdl = top_platform_sdl::init().unwrap();
            let attempts = || top_platform_sdl::device_creation_attempts()[1];
            let mut audio = DesktopAudio::new(Ok(sdl.audio().unwrap()));
            let (mut game, mut device) = audio.ensure_output().unwrap().stream().unwrap();
            // The runtime's consumer, installed as a running game installs it.
            let (_editor, consumer) = EditorAudio::spawn(MasterVolume::default()).unwrap();
            device.start(consumer);
            let first = audio.output().unwrap().device_id();
            let before = attempts();

            let wanted = choice("", 960);
            audio.reopen(&mut [&mut game], wanted.clone()).unwrap();
            // One new device; the game's stream and runtime device stay live.
            assert_eq!(attempts(), before + 1);
            assert_eq!(audio.choice, wanted.choice);
            assert_ne!(audio.output().unwrap().device_id(), first);
            assert!(!game.is_suspended());
            assert!(!game.is_paused());
            assert!(game.retained_output().is_some());
            assert!(audio.take_notices().is_empty());

            // Back to automatic: again live.
            audio.reopen(&mut [&mut game], Wanted::default()).unwrap();
            assert_eq!(attempts(), before + 2);
            assert!(!game.is_suspended());
            drop(device);
            drop(game);
            audio.shutdown();
            assert_eq!(headless.open_windows(), 0);
        });
    }

    #[test]
    fn a_missing_or_unplugged_device_falls_back_to_the_default_with_a_notice() {
        crate::sdl_tests::on_sdl_thread(|| {
            let headless = top_platform_sdl::init_headless().unwrap();
            let sdl = top_platform_sdl::init().unwrap();
            let mut audio = DesktopAudio::new(Ok(sdl.audio().unwrap()));
            let (mut game, _device) = audio.ensure_output().unwrap().stream().unwrap();

            // Chosen but not connected: the default opens instead.
            audio
                .reopen(&mut [&mut game], choice("Unplugged USB DAC", 0))
                .unwrap();
            assert!(audio.choice.device.is_empty());
            let notices = audio.take_notices();
            assert_eq!(notices.len(), 1, "{notices:?}");
            assert!(notices[0].contains("Unplugged USB DAC"), "{}", notices[0]);
            assert!(notices[0].contains("system default"), "{}", notices[0]);
            assert!(!game.is_suspended());

            // Removal of another device changes nothing.
            let open = audio.output().unwrap().device_id();
            assert!(!audio.device_removed(0, &mut [&mut game]).unwrap());
            assert_eq!(audio.output().unwrap().device_id(), open);
            assert!(audio.take_notices().is_empty());

            // Removal of the open device: the game moves to a new default output.
            audio.choice.device = "Headphones".into();
            assert!(audio.device_removed(open, &mut [&mut game]).unwrap());
            assert!(audio.choice.device.is_empty());
            let notices = audio.take_notices();
            assert_eq!(notices.len(), 1, "{notices:?}");
            assert!(
                notices[0].contains("Headphones was disconnected"),
                "{}",
                notices[0]
            );
            assert_ne!(audio.output().unwrap().device_id(), open);
            assert!(!game.is_suspended());
            assert!(!game.is_paused());
            drop(game);
            audio.shutdown();
            assert_eq!(headless.open_windows(), 0);
        });
    }

    #[test]
    fn an_output_change_during_music_waits_until_music_closes() {
        crate::sdl_tests::on_sdl_thread(|| {
            let headless = top_platform_sdl::init_headless().unwrap();
            let sdl = top_platform_sdl::init().unwrap();
            let mut audio = DesktopAudio::new(Ok(sdl.audio().unwrap()));
            let (mut game, _device) = audio.ensure_output().unwrap().stream().unwrap();
            audio
                .enter_editor(Some(&mut game), MasterVolume::default())
                .unwrap();
            assert!(game.is_paused());
            let open = audio.output().unwrap().device_id();

            audio.reopen(&mut [&mut game], choice("", 1920)).unwrap();
            assert_eq!(audio.pending, Some(choice("", 1920)));
            assert_eq!(audio.output().unwrap().device_id(), open);
            assert_eq!(audio.take_notices().len(), 1);
            assert!(game.is_paused());

            audio.leave_editor(Some(&mut game)).unwrap();
            assert!(audio.pending.is_none());
            assert_eq!(audio.choice.sample_frames, 1920);
            assert_ne!(audio.output().unwrap().device_id(), open);
            assert!(!game.is_paused());
            assert!(!game.is_suspended());
            drop(game);
            audio.shutdown();
            assert_eq!(headless.open_windows(), 0);
        });
    }

    #[test]
    fn editor_handover_pauses_the_game_and_reuses_the_logical_device() {
        crate::sdl_tests::on_sdl_thread(|| {
            let headless = top_platform_sdl::init_headless().unwrap();
            let sdl = top_platform_sdl::init().unwrap();
            let subsystem = sdl.audio().unwrap();
            let attempts = || top_platform_sdl::device_creation_attempts()[1];
            let before = attempts();
            let mut audio = DesktopAudio::new(Ok(subsystem));
            let (mut game, _device) = audio.ensure_output().unwrap().stream().unwrap();

            let editor = audio
                .enter_editor(Some(&mut game), MasterVolume::default())
                .unwrap();
            assert!(game.is_paused());
            editor.set_loop(true).unwrap();
            let log = Arc::new(EventLog::default());
            editor
                .play(EditorGeneration::new(log, false, 1_000).unwrap(), 10)
                .unwrap();
            editor.seek(50).unwrap();
            editor.stop().unwrap();
            audio.leave_editor(Some(&mut game)).unwrap();
            assert!(!game.is_paused());
            assert_eq!(attempts(), before + 1);

            audio
                .enter_editor(Some(&mut game), MasterVolume::default())
                .unwrap();
            audio.output = None; // Simulate invalidating the cached device.
            audio.leave_editor(Some(&mut game)).unwrap();
            assert!(!game.is_paused());
            assert_eq!(attempts(), before + 2);

            audio.output = None;
            audio.subsystem = Err("injected device open failure".into());
            assert!(
                audio
                    .enter_editor(Some(&mut game), MasterVolume::default())
                    .is_err()
            );
            assert!(!game.is_paused());
            assert_eq!(attempts(), before + 2);

            audio
                .enter_editor(Some(&mut game), MasterVolume::default())
                .unwrap();
            audio.shutdown();
            assert!(game.is_paused());
            assert_eq!(headless.open_windows(), 0);
        });
    }
}
