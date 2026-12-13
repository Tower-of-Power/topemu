// SPDX-License-Identifier: MPL-2.0
//! Cartridge preparation never waits in the desktop event loop. Dropping the
//! receiver abandons a superseded load without joining a blocked filesystem job.
use std::{
    io,
    path::Path,
    sync::{Arc, mpsc},
    thread,
};

use top_content::Source;
use top_runtime::{config::Config, input::InputProvider};

use super::Desktop;
use crate::{launch, load_error::Problem, load_trace::Trace};

type Result = std::result::Result<launch::Staged, launch::Refusal>;
type WorkResult = std::result::Result<Prepared, launch::Refusal>;

enum Prepared {
    Game(Box<launch::Staged>),
    Mode1Edit(launch::mode1::Edit),
}

pub(super) struct Load {
    source: Source,
    settings: Arc<top_runtime::config::Config>,
    trace: crate::load_trace::Trace,
    receive: mpsc::Receiver<WorkResult>,
}

impl Load {
    fn start(
        source: Source,
        settings: Arc<top_runtime::config::Config>,
        trace: crate::load_trace::Trace,
        prepare: impl FnOnce() -> WorkResult + Send + 'static,
    ) -> io::Result<Self> {
        let (send, receive) = mpsc::channel();
        thread::Builder::new()
            .name("cartridge load".into())
            .spawn(move || {
                let _ = send.send(prepare());
            })?;
        Ok(Self {
            source,
            settings,
            trace,
            receive,
        })
    }

    fn poll(&self) -> Option<WorkResult> {
        match self.receive.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(launch::Refusal {
                source: Box::new(self.source.clone()),
                key: None,
                choose_system: false,
                disc_choice: None,
                problem: Problem::new(
                    "This file could not be loaded.",
                    "The cartridge loading worker stopped unexpectedly.",
                ),
            })),
        }
    }

    /// Leave a completed result queued. Tests can discard publication without
    /// leaving filesystem work racing their temporary-directory cleanup.
    #[cfg(test)]
    pub(super) fn wait_until_prepared(&mut self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if let Some(result) = self.poll() {
                let (send, receive) = mpsc::channel();
                assert!(send.send(result).is_ok());
                self.receive = receive;
                return;
            }
            assert!(std::time::Instant::now() < deadline, "load did not prepare");
            thread::yield_now();
        }
    }
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    /// Discard publication rights, without waiting for or stopping the worker.
    pub(super) fn discard_load(&mut self, reason: &'static str) {
        if let Some(mut load) = self.loading.take() {
            load.trace.finish(reason);
        }
    }

    /// Every launch, including one that refuses synchronously, replaces a
    /// queued cartridge request before doing any fallible work.
    pub(super) fn begin_launch(&mut self) {
        self.discard_load("superseded");
        self.library_settings = None;
        self.disc_prompt = None;
        self.import = None;
        self.mdplus_failure = None;
        self.mdplus_prompt = None;
        self.mdplus_import = None;
        self.link_prompt = None;
        self.link_picker = None;
        self.xband_prompt = None;
        self.xband_file_picker = None;
    }

    pub(super) fn begin_game_picker(&mut self) {
        if let Some(mut trace) = self.picker_trace.take() {
            trace.finish("picker_superseded");
        }
        let trace = crate::load_trace::Trace::start();
        self.picker_span = trace.step("file_dialog");
        self.picker_trace = Some(trace);
    }

    pub(super) fn game_picker_choice(
        &mut self,
        choice: io::Result<Option<std::path::PathBuf>>,
    ) -> io::Result<()> {
        self.picker_span = None;
        let mut trace = self.picker_trace.take().unwrap_or_default();
        match choice {
            Ok(Some(path)) => self.request_open_source_traced(&Source::file(path), None, trace),
            Ok(None) => {
                trace.finish("picker_cancelled");
                Ok(())
            }
            Err(error) => {
                trace.finish("picker_failed");
                Err(error)
            }
        }
    }

    pub(super) fn request_open(&mut self, rom: &Path) -> io::Result<()> {
        self.request_open_source(&Source::file(rom))
    }

    pub(super) fn request_open_source(&mut self, source: &Source) -> io::Result<()> {
        self.request_open_source_traced(source, None, crate::load_trace::Trace::start())
    }

    pub(super) fn request_xband(&mut self, modem: &Source, game: Source) -> io::Result<()> {
        self.request_open_source_traced(modem, Some(game), crate::load_trace::Trace::start())
    }

    fn request_open_source_traced(
        &mut self,
        source: &Source,
        xband_game: Option<Source>,
        trace: crate::load_trace::Trace,
    ) -> io::Result<()> {
        self.begin_launch();
        self.load_trace = trace;
        let trace = self.load_trace.clone();
        let config = Arc::new(self.config.settings.clone());
        let folders = self.folders.clone();
        let fallback = self
            .game
            .as_ref()
            .filter(|game| game.files.notice.is_some())
            .map(|game| (game.key.clone(), game.files.clone()));
        let owned = source.clone();
        let queued = trace.step("prepare_queue_wait");
        self.loading = Some(Load::start(
            source.clone(),
            config.clone(),
            trace.clone(),
            move || {
                drop(queued);
                let fallback = fallback.as_ref().map(|(key, files)| (key.as_str(), files));
                let _prepare = trace.step("prepare_total");
                let mut staged =
                    launch::stage_game_traced(&config, &folders, &owned, fallback, &trace)?;
                if let Some(game) = xband_game {
                    staged.insert_xband(&config, &folders, &game)?;
                    return Ok(Prepared::Game(Box::new(staged)));
                }
                let _companions = trace.step("companion_discovery");
                staged.discover();
                Ok(Prepared::Game(Box::new(staged)))
            },
        )?);
        Ok(())
    }

    pub(super) fn request_ngcd(
        &mut self,
        disc: Option<(Source, launch::ngcd::Choice, top_content::DiscFamily)>,
    ) -> io::Result<()> {
        let (source, imported, family) = disc.map_or_else(
            || {
                (
                    Source::file(launch::ngcd::PLAYER),
                    None,
                    top_content::DiscFamily::NeoGeoCd,
                )
            },
            |(source, imported, family)| (source, Some(imported), family),
        );
        self.request_disc(source, move |config, folders, source, trace| {
            launch::stage_selected_disc(config, folders, source, imported, family, trace)
        })
    }

    pub(super) fn request_mld_player(&mut self, japan: bool) -> io::Result<()> {
        self.request_disc(
            Source::file(launch::mld::PLAYER),
            move |config, folders, source, trace| {
                let region = if japan {
                    top_session::CdRegion::Japan
                } else {
                    top_session::CdRegion::Usa
                };
                launch::mld::stage(config, folders, source, Some(region), trace)
            },
        )
    }

    pub(super) fn request_mega_cd_retry(&mut self, source: Source) -> io::Result<()> {
        self.save_disc_target(&source, top_ui::game_list::DiscTargetChoice::MegaCd)?;
        self.request_disc(source, |config, folders, source, trace| {
            launch::stage_disc(config, folders, source, trace, true)
        })
    }

    fn request_disc(
        &mut self,
        source: Source,
        prepare: impl FnOnce(&Config, &crate::folders::Folders, &Source, &Trace) -> Result
        + Send
        + 'static,
    ) -> io::Result<()> {
        self.request_preparation(source, move |config, folders, source, trace| {
            prepare(config, folders, source, trace).map(|staged| Prepared::Game(Box::new(staged)))
        })
    }

    pub(super) fn request_mode1_edit(
        &mut self,
        source: Source,
        selection: Option<std::path::PathBuf>,
    ) -> io::Result<()> {
        self.request_preparation(source, move |config, folders, source, _| {
            launch::mode1::prepare_edit(config, folders, source, selection.as_deref())
                .map(Prepared::Mode1Edit)
        })
    }

    fn request_preparation(
        &mut self,
        source: Source,
        prepare: impl FnOnce(&Config, &crate::folders::Folders, &Source, &Trace) -> WorkResult
        + Send
        + 'static,
    ) -> io::Result<()> {
        self.begin_launch();
        let trace = crate::load_trace::Trace::start();
        self.load_trace = trace.clone();
        let config = Arc::new(self.config.settings.clone());
        let folders = self.folders.clone();
        let owned = source.clone();
        self.loading = Some(Load::start(
            source,
            config.clone(),
            trace.clone(),
            move || prepare(&config, &folders, &owned, &trace),
        )?);
        Ok(())
    }

    pub(super) fn poll_load(&mut self) -> bool {
        // Check before polling even an already-completed result: edits can
        // arrive between preparation and installation. Input/presentation
        // bindings are rebuilt at switch time; these tables affect staging.
        if self.loading.as_ref().is_some_and(|load| {
            let current = &self.config.settings;
            load.settings.bios != current.bios
                || load.settings.options != current.options
                || load.settings.game_options != current.game_options
                || load.settings.game_boards != current.game_boards
        }) {
            self.discard_load("settings_changed");
            return true;
        }
        let Some(result) = self.loading.as_ref().and_then(Load::poll) else {
            return false;
        };
        self.loading = None;
        let result = match result {
            Ok(Prepared::Game(staged)) => self.finish_open(Ok(*staged)),
            Ok(Prepared::Mode1Edit(edit)) => {
                let result = self.apply_mode1_edit(&edit);
                self.load_trace.finish(if result.is_ok() {
                    "pairing_updated"
                } else {
                    "pairing_failed"
                });
                result
            }
            Err(error) => self.finish_open(Err(error)),
        };
        if let Err(error) = result {
            self.report(error);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blocked_load_can_be_polled_and_abandoned_without_waiting() {
        let (entered, ready) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let (finished, done) = mpsc::channel();
        let source = Source::file("blocked.md");
        let load = Load::start(
            source.clone(),
            Arc::new(top_runtime::config::Config::default()),
            crate::load_trace::Trace::default(),
            move || {
                entered.send(()).unwrap();
                blocked
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap();
                finished.send(()).unwrap();
                Err(launch::Refusal {
                    source: Box::new(source),
                    key: None,
                    choose_system: false,
                    disc_choice: None,
                    problem: Problem::new("test", "test"),
                })
            },
        )
        .unwrap();
        ready
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert!(load.poll().is_none());
        // Release only after Drop returns. The worker watchdog turns a joining
        // Drop into a bounded failure rather than hanging the test runner.
        drop(load);
        release.send(()).unwrap();
        done.recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
    }
}

#[cfg(test)]
mod desktop_tests {
    use super::*;
    use crate::{folders::Folders, launch::tests::Scratch, load_error::tests::synthetic_cartridge};
    use top_gfx_sdl::SdlBackend;
    use top_platform_sdl::SdlInput;
    use top_runtime::config::ConfigFile;

    #[test]
    fn mode1_pairing_is_saved_and_unpaired_from_the_desktop_worker() {
        let scratch = Scratch::new("mode1-edit");
        let mut app = desktop(&scratch);
        launch::no_disc_tests::x32cd_bios(&mut app.config.settings, &scratch.0);
        let media = scratch.0.join("original");
        std::fs::create_dir(&media).unwrap();
        let rom = media.join("cart.32x");
        let cartridge = launch::mars_fixture::cartridge();
        std::fs::write(&rom, &cartridge).unwrap();
        let (disc, _) = crate::disc_target::tests::cue(&media, "Companion", false);
        let source = Source::file(&rom);
        app.request_mode1_edit(source.clone(), Some(disc.clone()))
            .unwrap();
        finish(&mut app);
        assert!(app.game.is_none(), "pairing saves the choice for Play");
        let config_path = scratch.0.join("config.toml");
        let moved = scratch.0.join("moved");
        std::fs::rename(&media, &moved).unwrap();
        let relocated_rom = moved.join("cart.32x");
        app.request_open(&relocated_rom).unwrap();
        finish(&mut app);
        assert!(app.game.as_ref().unwrap().cd.as_ref().unwrap().x32cd);
        let saved = ConfigFile::open(config_path.clone()).unwrap();
        let mut pairs = crate::pairing::Mode1::entries(&saved.settings);
        let (_, pair) = pairs.next().unwrap();
        let relocated = Source::file(&relocated_rom);
        assert!(pair.matches(&relocated));
        assert!(!pair.matches(&source));
        assert!(pairs.next().is_none());
        std::fs::create_dir(&media).unwrap();
        let mut replacement = cartridge;
        replacement.extend([0xa5, 0x5a]);
        std::fs::write(&rom, replacement).unwrap();
        assert!(!app.stage(&source).unwrap().is_x32cd());
        let running = app.game.as_ref().unwrap().id;
        std::fs::remove_file(moved.join(disc.file_name().unwrap())).unwrap();
        app.request_open(&relocated_rom).unwrap();
        finish(&mut app);
        assert_eq!(app.game.as_ref().unwrap().id, running);
        assert!(app.dialog.is_some());
        app.request_mode1_edit(relocated, None).unwrap();
        finish(&mut app);
        let saved = ConfigFile::open(config_path).unwrap();
        assert_eq!(crate::pairing::Mode1::entries(&saved.settings).count(), 0);
        app.request_open(&relocated_rom).unwrap();
        finish(&mut app);
        let standalone = app.game.as_ref().unwrap();
        assert_ne!(standalone.id, running);
        assert!(standalone.cd.is_none());
        app.close().unwrap();
    }

    #[test]
    fn queued_loads_switch_refuse_and_cancel_transactionally() {
        let scratch = Scratch::new("queued-loads");
        let mut app = Desktop::new(
            ConfigFile::open(scratch.0.join("config.toml")).unwrap(),
            Folders::legacy(scratch.0.clone()),
            SdlBackend::default(),
            Err("no audio in tests".into()),
            SdlInput::default(),
        );
        let rom = scratch.0.join("game.md");
        std::fs::write(&rom, synthetic_cartridge()).unwrap();
        app.request_open(&rom).unwrap();
        assert!(app.game.is_none(), "request only queues filesystem work");
        finish(&mut app);
        let running = app.game.as_ref().unwrap().id;
        app.request_open(&scratch.0.join("missing.md")).unwrap();
        finish(&mut app);
        assert_eq!(app.game.as_ref().unwrap().id, running);
        assert!(app.dialog.is_some());

        // A second request owns publication even when the first one finishes
        // later. Closing also prevents a queued result from reopening a game.
        app.request_open(&rom).unwrap();
        app.request_open(&scratch.0.join("also-missing.md"))
            .unwrap();
        finish(&mut app);
        assert_eq!(app.game.as_ref().unwrap().id, running);
        app.request_open(&rom).unwrap();
        app.close().unwrap();
        assert!(app.loading.is_none());
        assert!(!app.poll_load());
        assert!(app.game.is_none());
    }

    #[test]
    fn picker_cancel_and_synchronous_refusal_only_end_their_own_traces() {
        let scratch = Scratch::new("load-trace-isolation");
        let mut app = desktop(&scratch);
        let rom = scratch.0.join("game.md");
        std::fs::write(&rom, synthetic_cartridge()).unwrap();
        let queued = crate::load_trace::Trace::for_test();
        app.request_open_source_traced(&Source::file(&rom), None, queued.clone())
            .unwrap();
        app.loading.as_mut().unwrap().wait_until_prepared();

        app.begin_game_picker();
        assert!(app.loading.is_some());
        assert!(queued.step("still_queued_after_open_click").is_some());
        let picker = crate::load_trace::Trace::for_test();
        app.picker_trace = Some(picker.clone());
        app.game_picker_choice(Ok(None)).unwrap();
        assert!(picker.step("cancelled_picker").is_none());
        assert!(queued.step("still_queued_after_picker_cancel").is_some());
        assert!(app.loading.is_some());
        app.begin_game_picker();
        assert!(
            app.game_picker_choice(Err(io::Error::other("picker failed")))
                .is_err()
        );
        assert!(queued.step("still_queued_after_picker_failure").is_some());

        // A genuine new launch drops the queued result, even if it refuses.
        app.open_source(&Source::file(scratch.0.join("missing.md")))
            .unwrap();
        assert!(app.loading.is_none());
        assert!(queued.step("superseded_queue").is_none());

        // An older game's pending first present belongs to that game, rather
        // than a later launch's synchronous refusal.
        let presenting = crate::load_trace::Trace::for_test();
        app.load_trace = presenting.clone();
        app.open_source(&Source::file(scratch.0.join("missing-again.md")))
            .unwrap();
        assert!(presenting.step("unrelated_first_frame").is_some());
    }

    #[test]
    fn changed_preparation_settings_or_data_folders_discard_queued_results() {
        use top_ui::settings::{ApplySetting, DataFolder, SettingsChange};
        let scratch = Scratch::new("load-snapshot");
        let mut app = desktop(&scratch);
        app.folders = Folders::load(scratch.0.clone(), scratch.0.clone()).unwrap();
        let source = Source::file(scratch.0.join("game.md"));
        std::fs::write(&source.path, synthetic_cartridge()).unwrap();
        for edit in 0..4 {
            let trace = crate::load_trace::Trace::for_test();
            app.request_open_source_traced(&source, None, trace.clone())
                .unwrap();
            app.loading.as_mut().unwrap().wait_until_prepared();
            match edit {
                0 => app
                    .apply(SettingsChange {
                        game: Some(crate::game_key(&synthetic_cartridge())),
                        key: "md_region".into(),
                        value: Some("eu".into()),
                        apply: ApplySetting::NextStart,
                    })
                    .unwrap(),
                1 => {
                    app.config
                        .settings
                        .bios
                        .insert("folder".into(), "new-bios".into());
                }
                2 => {
                    app.config
                        .settings
                        .game_boards
                        .insert("another-game".into(), "rom".into());
                }
                _ => {
                    app.change_location(DataFolder::Saves, Some(scratch.0.join("new-saves")));
                    assert!(app.loading.is_none());
                }
            }
            app.poll_load();
            assert!(app.loading.is_none());
            assert!(app.game.is_none(), "stale prepared result was installed");
            assert!(trace.step("discarded_snapshot").is_none());
        }
    }

    fn desktop(scratch: &Scratch) -> Desktop {
        Desktop::new(
            ConfigFile::open(scratch.0.join("config.toml")).unwrap(),
            Folders::legacy(scratch.0.clone()),
            SdlBackend::default(),
            Err("no audio in tests".into()),
            SdlInput::default(),
        )
    }

    #[test]
    fn queued_load_trace_reaches_first_presented_game_frame() {
        let scratch = Scratch::new("queued-load-trace");
        let mut app = Desktop::new(
            ConfigFile::open(scratch.0.join("config.toml")).unwrap(),
            Folders::legacy(scratch.0.clone()),
            SdlBackend::default(),
            Err("no audio in tests".into()),
            SdlInput::default(),
        );
        let rom = scratch.0.join("game.md");
        std::fs::write(&rom, synthetic_cartridge()).unwrap();
        let trace = crate::load_trace::Trace::for_test();
        app.picker_trace = Some(trace.clone());
        app.picker_span = trace.step("file_dialog");
        app.game_picker_choice(Ok(Some(rom))).unwrap();
        finish(&mut app);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while app.presenter.picture.is_none() {
            app.refresh_game();
            assert!(std::time::Instant::now() < deadline, "no first game frame");
            thread::yield_now();
        }
        let input = top_ui::UiInput {
            size: [320, 240],
            scale: 1.,
            time: 0.,
            focused: true,
        };
        let (frame, output, _) = app.layout(input, false, Vec::new());
        app.presenter
            .draw(
                input.size,
                output.video_rect,
                frame,
                top_gfx::Vsync::Off,
                None,
                None,
            )
            .unwrap();
        assert!(trace.step("after_first_present").is_none());
        app.close().unwrap();
    }

    fn finish(app: &mut Desktop) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while app.loading.is_some() {
            app.poll_load();
            assert!(std::time::Instant::now() < deadline, "load did not finish");
            thread::yield_now();
        }
    }
    #[test]
    #[ignore = "manual synthetic-folder load timing"]
    fn synthetic_folder_load_timing() {
        let scratch = Scratch::new("folder-timing");
        let crowded = scratch.0.join("crowded");
        std::fs::create_dir(&crowded).unwrap();
        for i in 0..125 {
            std::fs::write(crowded.join(format!("dummy-{i}.bin")), [0; 1024]).unwrap();
        }
        for (name, size) in [("hack-90.zip", 90), ("hack-330.zip", 330), ("disc.bin", 80)] {
            std::fs::File::create(crowded.join(name))
                .unwrap()
                .set_len(size * 1024 * 1024)
                .unwrap();
        }
        std::fs::write(
            crowded.join("disc.cue"),
            "FILE \"disc.bin\" BINARY\n TRACK 01 MODE1/2352\n INDEX 01 00:00:00\n",
        )
        .unwrap();
        let nested = crowded.join("nested");
        std::fs::create_dir(&nested).unwrap();
        for i in 0..125 {
            std::fs::write(nested.join(format!("ignored-{i}.cue")), "REM dummy").unwrap();
        }
        let bios = scratch.0.join("firmware");
        std::fs::create_dir(&bios).unwrap();
        crate::launch::mars_fixture::install(&bios);
        let mars = std::fs::read(bios.join("fixture.md")).unwrap();
        let mut sms = vec![0; 32768];
        sms[..3].copy_from_slice(&[0xc3, 0, 0]);
        sms[0x7ff0..0x7ff8].copy_from_slice(b"TMR SEGA");
        sms[0x7fff] = 0x4c;
        for dir in [scratch.0.join("clean"), crowded] {
            std::fs::create_dir_all(&dir).unwrap();
            for (ext, bytes) in [
                ("md", synthetic_cartridge()),
                ("sms", sms.clone()),
                ("32x", mars.clone()),
            ] {
                let rom = dir.join(format!("game.{ext}"));
                std::fs::write(&rom, bytes).unwrap();
                for run in 0..3 {
                    let mut app = desktop(&scratch);
                    app.config
                        .settings
                        .bios
                        .insert("folder".into(), bios.display().to_string().into());
                    let now = std::time::Instant::now();
                    app.request_open(&rom).unwrap();
                    finish(&mut app);
                    let prepared = now.elapsed();
                    let deadline = now + std::time::Duration::from_secs(10);
                    while app.presenter.picture.is_none() {
                        app.refresh_game();
                        assert!(std::time::Instant::now() < deadline);
                        thread::yield_now();
                    }
                    assert!(
                        app.import.is_none()
                            && app.mdplus_import.is_none()
                            && app.mdplus_prompt.is_none()
                    );
                    let first_frame = now.elapsed();
                    let input = top_ui::UiInput {
                        size: [320, 240],
                        scale: 1.,
                        time: 0.,
                        focused: true,
                    };
                    let (frame, output, _) = app.layout(input, false, Vec::new());
                    app.presenter
                        .draw(
                            input.size,
                            output.video_rect,
                            frame,
                            top_gfx::Vsync::Off,
                            None,
                            None,
                        )
                        .unwrap();
                    crate::diagnostic_log::stderr!(
                        "FOLDER_TIMING {} {ext} run={run} installed_ms={:.3} first_frame_ms={:.3} present_ms={:.3}",
                        dir.file_name().unwrap().to_string_lossy(),
                        prepared.as_secs_f64() * 1000.,
                        first_frame.as_secs_f64() * 1000.,
                        now.elapsed().as_secs_f64() * 1000.
                    );
                    app.close().unwrap();
                }
            }
        }
    }
}
