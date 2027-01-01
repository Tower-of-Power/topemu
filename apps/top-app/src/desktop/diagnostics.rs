// SPDX-License-Identifier: MPL-2.0
use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use top_activity::{Area, Level, step};
use top_content::Source;
use top_runtime::{Status, input};
use top_ui::{game_list::GameId, settings::DataFolder};

use super::{Desktop, Running, after_first_frame::LOGS, performance, playback};
use crate::diagnostic_log::{self, Log};

#[derive(Default)]
pub(super) struct ReportLogs {
    salt: Option<[u8; 32]>,
    // Scanner IDs keep their source for the lifetime of the scanner.
    keys: HashMap<GameId, String>,
    files: HashMap<String, PathBuf>,
}

/// What the data folder says about earlier logs.
pub(super) struct SavedLogs {
    salt: io::Result<[u8; 32]>,
    files: HashMap<String, PathBuf>,
}

impl ReportLogs {
    pub(super) fn filename(
        &mut self,
        id: GameId,
        source: &Source,
        current: Option<(&Source, &Path)>,
    ) -> Option<String> {
        let path = if let Some((_, path)) = current.filter(|(active, _)| *active == source) {
            path
        } else {
            if self.files.is_empty() {
                return None;
            }
            let salt = self.salt.as_ref()?;
            let key = self
                .keys
                .entry(id)
                .or_insert_with(|| diagnostic_log::library_key(source, salt));
            self.files.get(key)?
        };
        path.is_file()
            .then_some(path.file_name())?
            .map(|name| name.to_string_lossy().into_owned())
    }
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn set_diagnostic_logs(&mut self, enabled: bool) {
        self.config.settings.save_diagnostic_logs = enabled;
        self.save_config();
        self.sync_diagnostic_setting();
    }

    /// Open or close the console window now, and at every later start.
    pub(super) fn set_console_window(&mut self, enabled: bool) {
        if let Err(error) = crate::console::set_wanted(enabled) {
            self.report(format!(
                "Could not save the setting of the console window: {error}"
            ));
        }
    }

    pub(super) fn sync_diagnostic_setting(&mut self) {
        if self.config.settings.save_diagnostic_logs {
            self.enable_diagnostic_log();
        } else if let Some(game) = &mut self.game
            && let Err(error) = game.finish_diagnostics("logging turned off")
        {
            self.report(error);
        }
        self.load_report_logs();
        self.publish_library();
    }

    /// List the logs on a worker thread, which opens every one of them, and
    /// delete the oldest when there are too many.
    pub(super) fn load_report_logs(&mut self) {
        self.reads.supersede(LOGS);
        if !self.config.settings.save_diagnostic_logs {
            self.report_logs.files.clear();
            return;
        }
        let (folders, directory) = (self.folders.clone(), self.diagnostic_directory());
        let salt = self.report_logs.salt;
        let current = self
            .game
            .as_ref()
            .and_then(|game| game.diagnostic_run.path.clone());
        self.in_background(
            LOGS,
            move || SavedLogs {
                salt: salt.map_or_else(|| folders.diagnostic_log_salt(), Ok),
                files: diagnostic_log::tidy(&directory, current.as_deref()),
            },
            |app, logs| {
                if let Some(logs) = logs {
                    app.take_report_logs(logs);
                    app.publish_library();
                }
            },
        );
    }

    fn take_report_logs(&mut self, logs: SavedLogs) {
        match logs.salt {
            Ok(salt) => {
                self.report_logs.salt = Some(salt);
                self.report_logs.files = logs.files;
            }
            Err(error) => self.report_salt_error(&error),
        }
    }

    fn report_salt_error(&mut self, error: &io::Error) {
        self.report(format!("Could not prepare diagnostic log lookup: {error}"));
    }

    pub(super) fn diagnostic_directory(&self) -> PathBuf {
        self.folders.path(DataFolder::Logs, &self.config.settings)
    }

    pub(super) fn enable_diagnostic_log(&mut self) {
        if !self.config.settings.save_diagnostic_logs {
            return;
        }
        if self.report_logs.salt.is_none() {
            match self.folders.diagnostic_log_salt() {
                Ok(salt) => self.report_logs.salt = Some(salt),
                Err(error) => self.report_salt_error(&error),
            }
        }
        let directory = self.diagnostic_directory();
        let backend = self.diagnostic_backend();
        let playback = playback::config(&self.config.settings);
        let Some(game) = &mut self.game else { return };
        if let Err(error) = game.enable_diagnostics(
            &directory,
            self.report_logs.salt.as_ref(),
            &backend,
            playback,
        ) {
            self.report(format!("Could not save the diagnostic log: {error}"));
        }
    }

    pub(super) fn diagnostic_backend(&self) -> String {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if let Some(gl) = &self.gl {
            return format!("OpenGL ({})", gl.driver);
        }
        self.presenter
            .backend
            .renderer_name()
            .unwrap_or("SDL")
            .to_owned()
    }

    pub(super) fn diagnostic(&self, message: std::fmt::Arguments<'_>) {
        self.diagnostic_as(Level::Info, Area::App, message);
    }

    /// Like [`Self::diagnostic`], with the place of the line in the console
    /// window.
    pub(super) fn diagnostic_as(&self, level: Level, area: Area, message: std::fmt::Arguments<'_>) {
        top_activity::report(level, area, message);
        if let Some(log) = self
            .game
            .as_ref()
            .and_then(|g| g.core.diagnostic_log.as_ref())
        {
            log.detail(message);
        }
    }
}

impl Running {
    pub(super) fn report_log(&self) -> Option<(&Source, &Path)> {
        Some((self.locator.file()?, self.diagnostic_run.path.as_deref()?))
    }

    fn enable_diagnostics(
        &mut self,
        directory: &Path,
        salt: Option<&[u8; 32]>,
        backend: &str,
        playback: top_runtime::PlaybackConfig,
    ) -> io::Result<()> {
        if self.core.diagnostic_log.is_some() {
            return Ok(());
        }
        let status = self.diagnostic_status();
        let key = salt
            .zip(self.locator.file())
            .map(|(salt, file)| diagnostic_log::library_key(file, salt));
        let board = self.board.short.as_str();
        let title = if self.no_disc {
            self.diagnostic_media.system
        } else {
            &self.title
        };
        let mut part = step!(Game, "Create the diagnostic log");
        let log =
            self.diagnostic_run
                .enable(directory, title, key.as_deref(), &status, |log| {
                    part.next("Log what this computer is");
                    log.detail(format_args!("App version: {}", env!("TOP_APP_VERSION")));
                    log.detail(format_args!("Git commit: {}", env!("TOP_GIT_COMMIT")));
                    log.detail(format_args!(
                        "OS / architecture: {} / {} ({})",
                        std::env::consts::OS,
                        std::env::consts::ARCH,
                        performance::os_version(),
                    ));
                    log.detail(format_args!("CPU: {}", performance::cpu_model()));
                    log.detail(format_args!("GPU backend: {backend}"));
                    if let Some(audio) = &self.audio_owner {
                        log.detail(format_args!(
                    "Audio device / backend: default playback / SDL {} ({} Hz, buffer {:?})",
                    audio.driver(), status.audio.device_rate, audio.buffer_samples(),
                ));
                    } else {
                        log.detail(format_args!("Audio device / backend: none / null output"));
                    }
                    log.detail(format_args!("System: {}", self.diagnostic_media.system));
                    log.detail(format_args!("Title: {title}"));
                    log.detail(format_args!(
                        "Region: {}",
                        self.diagnostic_media.region.as_deref().unwrap_or("unknown")
                    ));
                    let sha1 = if self.diagnostic_media.is_disc_boot {
                        self.diagnostic_media.content_sha1()
                    } else {
                        self.diagnostic_sha1.take()
                    };
                    log.detail(format_args!(
                        "Content SHA-1: {}",
                        sha1.as_deref().unwrap_or(if self.no_disc {
                            "none (BIOS boot)"
                        } else {
                            "unavailable"
                        }),
                    ));
                    log.detail(format_args!("Board: {board}"));
                    if let Some(profile) = self.diagnostic_media.execution_profile {
                        log.detail(format_args!("Execution profile: {profile}"));
                    }
                    log.detail(format_args!(
                        "Behaviour epoch: {}",
                        status
                            .behaviour_epoch
                            .map_or_else(|| "unknown".into(), |epoch| epoch.to_string()),
                    ));
                    part.next("Log the firmware and the discs");
                    self.diagnostic_media.write(log);
                    part.next("Log the settings of the machine");
                    Self::write_emulation_settings(&self.core.runtime, log, &status, playback);
                    log.detail(format_args!("\nSession events"));
                })?;
        self.core
            .runtime
            .set_diagnostic_sink(Some(log.runtime_sink()))?;
        diagnostic_log::attach_console(&log);
        self.core.diagnostic_log = Some(log);
        Ok(())
    }

    fn write_emulation_settings(
        runtime: &top_runtime::Runtime,
        log: &Log,
        status: &Status,
        playback: top_runtime::PlaybackConfig,
    ) {
        log.detail(format_args!("Active settings:"));
        let integrity = runtime
            .inspect(|_, inspected| inspected.report)
            .ok()
            .and_then(|reply| reply.recv_timeout(Duration::from_millis(100)).ok());
        if let Some(integrity) = integrity {
            for (key, value) in integrity.options {
                log.detail(format_args!("  {key} = {value}"));
            }
            let hacks = if integrity.hacks.is_empty() {
                "none".into()
            } else {
                integrity.hacks.join(", ")
            };
            log.detail(format_args!("  Enabled hacks: {hacks}"));
        } else {
            log.detail(format_args!("  Runtime settings unavailable"));
        }
        log.detail(format_args!("  Integrity mode: {}", status.integrity));
        log.detail(format_args!(
            "  Controllers per port: {:?}, {:?}",
            status.port_one_device, status.port_two_device
        ));
        log.detail(format_args!(
            "  Video mode: {:?}, cadence {:?}",
            status.video_accuracy_label, status.content_rate
        ));
        log.detail(format_args!("  Playback: {playback:?}"));
        if let Some(tray) = status.cd_tray {
            log.detail(format_args!("  Disc tray: {tray:?}"));
        }
    }

    pub(super) fn diagnostic_status(&self) -> Status {
        let mut status = self.core.runtime.status();
        status.audio.underruns = self.core.runtime.audio_snapshot().1;
        status.dropped_frames = self.core.frames.dropped();
        status
    }

    pub(super) fn finish_diagnostics(&mut self, outcome: &str) -> io::Result<()> {
        if self.core.diagnostic_log.take().is_none() {
            return Ok(());
        }
        let status = self.diagnostic_status();
        let disabled = self.core.runtime.set_diagnostic_sink(None);
        self.diagnostic_run.finish(&status, outcome).and(disabled)
    }
}
