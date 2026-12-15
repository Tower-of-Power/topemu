// SPDX-License-Identifier: MPL-2.0
use std::io;

use top_platform_sdl::{AudioSubsystem, SdlAudio, SdlAudioOutput, SdlEditorAudio};
use top_runtime::{MasterVolume, RuntimeOptions};

use super::Desktop;

pub(super) struct DesktopAudio {
    editor: Option<SdlEditorAudio>,
    output: Option<SdlAudioOutput>,
    subsystem: Result<AudioSubsystem, String>,
}

impl DesktopAudio {
    pub(super) const fn new(subsystem: Result<AudioSubsystem, String>) -> Self {
        Self {
            editor: None,
            output: None,
            subsystem,
        }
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

    pub(super) fn ensure_output(&mut self) -> io::Result<&SdlAudioOutput> {
        if self.output.is_none() {
            let audio = self.subsystem.clone().map_err(io::Error::other)?;
            self.output = Some(SdlAudioOutput::open(audio)?);
        }
        Ok(self.output.as_ref().unwrap())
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
        self.resume_game(game)
    }

    fn resume_game(&mut self, game: Option<&mut SdlAudio>) -> io::Result<()> {
        if let Some(game) = game.filter(|stream| stream.is_paused())
            && let Err(error) = self.on_output(|output| game.resume_on(output))
        {
            let original = game.retained_output();
            game.resume_on(&original).map_err(|_| error)?;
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

    pub(super) fn start_game_audio(
        &mut self,
        staged: &crate::launch::Staged,
        options: &mut RuntimeOptions,
    ) -> Option<SdlAudio> {
        self.soundtrack.reset();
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
    use top_runtime::editor_audio::{EditorGeneration, EventLog};

    #[test]
    fn editor_handover_pauses_the_game_and_reuses_the_logical_device() {
        let _sdl_guard = crate::SDL_TEST_LOCK.lock().unwrap();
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
    }
}
