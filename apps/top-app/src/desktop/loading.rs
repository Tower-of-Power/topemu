// SPDX-License-Identifier: MPL-2.0
//! Cartridge preparation never waits in the desktop event loop. Dropping the
//! receiver abandons a superseded load without joining a blocked filesystem job.
//!
//! A launch is never silent (frontend.md, Q93). From the request until the
//! worker answers, [`Load::pending`] is the launch state the shell draws as
//! "Loading <title>…" on the library entry and in the status bar. The answer
//! is the game running, a dialog with the [`Problem`], or a prompt that
//! asks the player (disc system, MD+ music, XBAND game). Every request and
//! outcome also goes to the launch log (`diagnostic_log::launch_event`).
//!
//! A second launch while one is in flight replaces it, and the indicator
//! names the new game. A second launch of the same library file keeps the
//! one in flight (a repeated double-click), which is already on screen.
//!
//! A file that is only in the cloud can take minutes to arrive. The worker
//! names it while it waits ([`Downloads`]), and the player can give up
//! ([`Desktop::cancel_launch`]). The desktop is free at once. The worker stays
//! in the system's download until that ends, and then starts nothing more.
use std::{
    fs::{self, File},
    io::{self, Read as _},
    panic::{self, AssertUnwindSafe},
    path::Path,
    sync::{Arc, Mutex, PoisonError, Weak, mpsc},
    thread,
    time::Duration,
};

use top_activity::{Area, Level};
use top_content::{Locator, Source, cue_bin_members};
use top_runtime::{
    Clock as _,
    attachment::Attachment,
    config::Config,
    firmware::identity::{self, Activity, Guard},
    input::InputProvider,
};
use top_ui::game_list::GameId;

use super::{Desktop, starting::After, starting_two::Asked};
use crate::{
    launch,
    load_error::{Problem, SetupStep, panic_message},
    load_trace::Trace,
};

type Result = std::result::Result<launch::Staged, launch::Refusal>;

/// Longest launch-log entry: room for a long path, summary and detail.
const LOG_LINE_CHARS: usize = 2000;
type WorkResult = std::result::Result<Prepared, launch::Refusal>;

enum Prepared {
    Game(Box<launch::Staged>),
    Mode1Edit(launch::mode1::Edit),
    /// Attached media that moved, with the place each is in now, and the
    /// refusal that made the worker look for them.
    AttachedMoved(Box<launch::Refusal>, Vec<Attachment>),
}

/// What the player sees while a launch is prepared.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Pending {
    pub(super) title: String,
    /// The library entry that asked for it.
    pub(super) game: Option<GameId>,
    /// When it was requested, on the desktop clock.
    pub(super) started: Duration,
}

pub(super) struct Load {
    locator: Locator,
    settings: Arc<top_runtime::config::Config>,
    trace: crate::load_trace::Trace,
    /// The result, with the time it waits for the application thread.
    receive: mpsc::Receiver<(WorkResult, Option<crate::load_trace::Span>)>,
    pub(super) pending: Pending,
    /// The file the worker waits for while it is downloaded.
    cloud_file: Arc<CloudFile>,
    /// A plain Open can be asked again with new settings. Other requests
    /// carry state that cannot.
    reopen: Option<Reopen>,
}

/// Keep the launch choice across a restart, even if the library changes.
#[derive(Clone)]
enum Reopen {
    Plain,
    Xband(Source),
    Mvs,
}

/// The name of a file that comes from the cloud.
type CloudFile = Mutex<Option<String>>;

/// The downloads of one load, on its worker. The load owns the name that is
/// shown, so a worker can tell that its load was given up.
#[derive(Clone)]
struct Downloads {
    shown: Weak<CloudFile>,
    trace: Trace,
}

/// Names a file until the download ends.
struct Shown(Weak<CloudFile>);

impl Shown {
    fn show(&self, name: Option<String>) {
        if let Some(shown) = self.0.upgrade() {
            *shown.lock().unwrap_or_else(PoisonError::into_inner) = name;
        }
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        self.show(None);
    }
}

impl Downloads {
    fn is_wanted(&self) -> bool {
        self.shown.strong_count() > 0
    }

    fn begin(&self, file: &Path) -> Shown {
        let shown = Shown(self.shown.clone());
        shown.show(Some(
            file.file_name()
                .unwrap_or(file.as_os_str())
                .to_string_lossy()
                .into_owned(),
        ));
        shown
    }

    /// Get the files of a game that are only in the cloud, one after the
    /// other, before the preparation opens them. An error is left to the
    /// preparation, which explains it.
    fn fetch_game(&self, locator: &Locator) {
        let Some(source) = locator.file() else {
            return;
        };
        self.fetch(&source.path);
        let sheet = (source.path.extension()).is_some_and(|ext| ext.eq_ignore_ascii_case("cue"));
        if sheet && let Ok(members) = cue_bin_members(&source.path) {
            for member in members {
                self.fetch(&member);
            }
        }
    }

    fn fetch(&self, file: &Path) {
        let cloud = self.is_wanted()
            && fs::metadata(file)
                .is_ok_and(|meta| meta.is_file() && identity::is_cloud_only(file, &meta));
        if cloud {
            let _shown = self.begin(file);
            let _download = self.trace.step("game_download");
            // The first byte makes the system download the whole file.
            let _ = File::open(file).and_then(|mut file| file.read_exact(&mut [0]));
        }
    }
}

impl Load {
    fn start(
        locator: Locator,
        settings: Arc<top_runtime::config::Config>,
        trace: crate::load_trace::Trace,
        pending: Pending,
        prepare: impl FnOnce() -> WorkResult + Send + 'static,
    ) -> io::Result<Self> {
        let (send, receive) = mpsc::channel();
        let failed = locator.clone();
        let game = locator.clone();
        let worker = trace.clone();
        let cloud_file = Arc::new(CloudFile::default());
        let downloads = Downloads {
            shown: Arc::downgrade(&cloud_file),
            trace: trace.clone(),
        };
        thread::Builder::new()
            .name("cartridge load".into())
            .spawn(move || {
                downloads.fetch_game(&game);
                if !downloads.is_wanted() {
                    return;
                }
                // A panic still answers, with its message, so the dialog and
                // the log can name it.
                let result = panic::catch_unwind(AssertUnwindSafe(|| {
                    identity::observed(firmware_steps(&downloads), prepare)
                }))
                .unwrap_or_else(|payload| {
                    Err(launch::Refusal {
                        locator: Box::new(failed),
                        key: None,
                        choose_system: false,
                        disc_choice: None,
                        lynx_geometry: None,
                        libretro_choice: None,
                        a5200_scheme: None,
                        a8_type: None,
                        nes_board: None,
                        pce_order: None,
                        a7800_board: None,
                        problem: Box::new(Problem::worker_stopped(panic_message(payload.as_ref()))),
                    })
                });
                // A closed receiver is a superseded load, already logged.
                let _ = send.send((result, worker.step("prepared_result_wait")));
            })?;
        Ok(Self {
            locator,
            settings,
            trace,
            receive,
            pending,
            cloud_file,
            reopen: None,
        })
    }

    fn cloud_file(&self) -> Option<String> {
        self.cloud_file
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn poll(&self) -> Option<WorkResult> {
        match self.receive.try_recv() {
            Ok((result, _wait)) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(launch::Refusal {
                locator: Box::new(self.locator.clone()),
                key: None,
                choose_system: false,
                disc_choice: None,
                lynx_geometry: None,
                libretro_choice: None,
                a5200_scheme: None,
                a8_type: None,
                nes_board: None,
                pce_order: None,
                a7800_board: None,
                problem: Box::new(Problem::worker_stopped(None)),
            })),
        }
    }

    pub(super) fn locator(&self) -> &Locator {
        &self.locator
    }

    /// Leave a completed result queued. Tests can discard publication without
    /// leaving filesystem work racing their temporary-directory cleanup.
    #[cfg(test)]
    pub(super) fn wait_until_prepared(&mut self) {
        let result = match self.receive.recv() {
            Ok((result, _wait)) => result,
            Err(_) => Err(launch::Refusal {
                locator: Box::new(self.locator.clone()),
                key: None,
                choose_system: false,
                disc_choice: None,
                lynx_geometry: None,
                libretro_choice: None,
                a5200_scheme: None,
                a8_type: None,
                nes_board: None,
                pce_order: None,
                a7800_board: None,
                problem: Box::new(Problem::worker_stopped(None)),
            }),
        };
        let (send, receive) = mpsc::channel();
        assert!(send.send((result, None)).is_ok());
        self.receive = receive;
    }
}

/// Time each search for firmware of a launch, whichever family makes it, and
/// each firmware file that is downloaded from the cloud, which is also named.
fn firmware_steps(downloads: &Downloads) -> impl Fn(Activity<'_>) -> Guard + 'static {
    let downloads = downloads.clone();
    move |activity| match activity {
        Activity::Search(_) => Some(Box::new(downloads.trace.step("firmware_scan")?)),
        Activity::Read { file, cloud: true } => Some(Box::new((
            downloads.begin(file),
            downloads.trace.step("firmware_download"),
        ))),
        Activity::Read { cloud: false, .. } => None,
    }
}

/// Whether a setting that preparation reads differs.
pub(super) fn staging_changed(old: &Config, new: &Config) -> bool {
    old.bios != new.bios
        || old.options != new.options
        || old.game_options != new.game_options
        || old.game_boards != new.game_boards
}

/// How much a line of the launch log matters in the console window.
fn launch_level(line: &str) -> Level {
    if line.starts_with("Launch failed") || line.starts_with("Runtime stopped") {
        Level::Error
    } else if line.starts_with("Launch slow") {
        Level::Warn
    } else {
        Level::Info
    }
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    /// Discard publication rights, without waiting for or stopping the worker.
    pub(super) fn discard_load(&mut self, reason: &'static str) {
        if let Some(mut load) = self.loading.take() {
            load.trace.finish(reason);
            self.log_launch(format_args!(
                "Launch abandoned ({reason}): {}",
                load.locator
            ));
        }
    }

    /// The player gives up the launch on screen. A game that is only built
    /// again on another bench is no launch: it goes on.
    pub(super) fn cancel_launch(&mut self) {
        if self.loading.is_some() {
            self.discard_load("cancelled");
        } else if let Some(queued) = self.queued.take() {
            self.log_launch(format_args!(
                "Launch abandoned (cancelled): {}",
                queued.staged.locator
            ));
        } else if let Some(starting) = &self.starting {
            if matches!(starting.then, After::Nothing | After::Profile(_)) {
                self.discard_start("cancelled");
            }
        } else if self.forming.is_none()
            && (self.starting_two.as_ref()).is_some_and(|two| matches!(two.asked, Asked::Open(_)))
        {
            self.discard_screen_two();
        }
    }

    /// The file the launch waits for while a cloud service downloads it.
    pub(super) fn cloud_file(&self) -> Option<String> {
        self.loading.as_ref().and_then(Load::cloud_file)
    }

    /// The launch being prepared, for the shell's loading state.
    pub(super) fn launch_pending(&self) -> Option<&Pending> {
        self.loading
            .as_ref()
            .map(|load| &load.pending)
            .or_else(|| self.queued.as_ref().map(|queued| &queued.pending))
            .or_else(|| self.starting.as_ref().map(|starting| &starting.pending))
            .or_else(|| self.starting_two.as_ref().map(|two| &two.pending))
    }

    /// Attached media were found in another place: remember it and start again
    /// under the same indicator.
    fn attached_moved(
        &mut self,
        load: Load,
        refusal: launch::Refusal,
        moved: &[Attachment],
    ) -> io::Result<()> {
        let key = refusal.key.clone().unwrap_or_default();
        let stored = self.edit_attached(|config| {
            let mut changed = false;
            for attachment in moved {
                changed |= attachment.store(config, &key);
            }
            changed
        })?;
        // The place that just failed is not tried again.
        if !stored {
            return self.finish_open(Err(refusal));
        }
        self.loading = Some(load);
        self.restart_load("attached_moved", Problem::settings_changed);
        Ok(())
    }

    /// Settings or data folders that preparation read changed under a queued
    /// launch. A plain Open starts again with the new ones, keeping its
    /// indicator; any other request says it was not started.
    pub(super) fn restart_load(&mut self, reason: &'static str, problem: fn() -> Problem) {
        let Some(mut load) = self.loading.take() else {
            return;
        };
        load.trace.finish(reason);
        let path = load.locator.to_string();
        if let Some(reopen) = load.reopen.take() {
            self.log_launch(format_args!("Launch restarted ({reason}): {path}"));
            self.request_open_source_traced(&load.locator, reopen, Trace::start());
            if let Some(restarted) = &mut self.loading {
                restarted.pending = load.pending;
            }
        } else {
            self.log_launch(format_args!("Launch abandoned ({reason}): {path}"));
            self.refused(launch::Refusal {
                locator: Box::new(load.locator),
                key: None,
                choose_system: false,
                disc_choice: None,
                lynx_geometry: None,
                libretro_choice: None,
                a5200_scheme: None,
                a8_type: None,
                nes_board: None,
                pce_order: None,
                a7800_board: None,
                problem: Box::new(problem()),
            });
        }
    }

    /// Write one launch event to the console, the running game's log, and
    /// the launch log while diagnostic logs are on.
    pub(super) fn log_launch(&self, message: std::fmt::Arguments<'_>) {
        let _write = self.load_trace.step("launch_log_write");
        // One event per line, whatever a path or an error contains.
        let line = crate::load_error::one_line(&message.to_string(), LOG_LINE_CHARS);
        crate::diagnostic_log::console_as(
            launch_level(&line),
            Area::Game,
            format_args!("topemu: {line}"),
        );
        if self.config.settings.save_diagnostic_logs
            && let Err(error) = crate::diagnostic_log::launch_event(
                &self.diagnostic_directory(),
                format_args!("{line}"),
            )
        {
            super::say(&format!("Could not write the launch log: {error}"));
        }
    }

    /// Write "Launch started", and what took the time if it was slow.
    pub(super) fn log_launch_started(&self, trace: &Trace, path: &str) {
        self.log_launch(format_args!("Launch started: {path}"));
        self.log_slow_launch(trace, path);
    }

    /// Write what took the time in a launch that was slow.
    pub(super) fn log_slow_launch(&self, trace: &Trace, path: &str) {
        let Some(slow) = trace.launched() else {
            return;
        };
        self.log_launch(format_args!(
            "Launch slow: {path} took {:.1} s",
            slow.took.as_secs_f64()
        ));
        for step in slow.steps {
            self.log_launch(format_args!(
                "Launch step: {} took {:.3} s, {:.3} s after the request",
                step.name,
                step.took.as_secs_f64(),
                step.at.as_secs_f64()
            ));
        }
    }

    pub(super) fn pending(&self, locator: &Locator) -> Pending {
        Pending {
            title: self.title_of(locator),
            game: None,
            started: self.clock.now(),
        }
    }

    /// Queue a library entry. The same title already loading keeps its load.
    pub(super) fn request_library(&mut self, id: GameId, locator: &Locator) {
        let mvs = self
            .library
            .game_of(id)
            .is_some_and(crate::library::Listed::is_mvs_row);
        let same_target = |pending: &Pending| pending.game.map_or(!mvs, |game| game == id);
        if let Some(load) = &mut self.loading
            && load.locator == *locator
            && same_target(&load.pending)
        {
            load.pending.game = Some(id);
            self.log_launch(format_args!("Launch already in progress: {locator}"));
            return;
        }
        if let Some(starting) = &mut self.starting
            && starting.locator == *locator
            && same_target(&starting.pending)
        {
            starting.pending.game = Some(id);
            return;
        }
        let reopen = if mvs { Reopen::Mvs } else { Reopen::Plain };
        self.request_open_source_traced(locator, reopen, Trace::start());
        if let Some(load) = &mut self.loading {
            load.pending.game = Some(id);
        }
    }

    /// Every launch, including one that refuses synchronously, replaces a
    /// queued cartridge request before doing any fallible work.
    pub(super) fn begin_launch(&mut self) {
        self.discard_load("superseded");
        self.discard_start("superseded");
        self.opened_whole = None;
        self.library_settings = None;
        self.disc_prompt = None;
        self.lynx_geometry_prompt = None;
        self.a5200_scheme_prompt = None;
        self.a8_type_prompt = None;
        self.libretro.close_picker();
        self.nes_board_prompt = None;
        self.pce_order_prompt = None;
        self.a7800_board_prompt = None;
        self.import = None;
        self.disc_search = None;
        self.mdplus_failure = None;
        self.mdplus_prompt = None;
        self.mdplus_import = None;
        self.link_prompt = None;
        self.link_picker = None;
        self.xband_prompt = None;
        self.xband_file_picker = None;
        self.tape_picker = None;
        self.patch_file = None;
        self.attach.forget_start();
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
        // Locate file… (UX-A5): the chosen file replaces the missing entry.
        let relink = self.relink_missing.take();
        match choice {
            Ok(Some(path)) => {
                if let Some(missing) = relink {
                    self.remove_missing_file(&missing);
                }
                self.request_open_source_traced(Source::file(path), Reopen::Plain, trace);
                Ok(())
            }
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

    /// Queue a file. Nothing here fails silently: a refusal to even queue
    /// it is the same dialog as a refusal of its contents.
    pub(super) fn request_open(&mut self, rom: &Path) {
        self.request_open_source(Source::file(rom));
    }

    pub(super) fn request_open_source(&mut self, game: impl Into<Locator>) {
        self.request_open_source_traced(game, Reopen::Plain, Trace::start());
    }

    pub(super) fn request_xband(&mut self, modem: &Source, game: Source) {
        self.request_open_source_traced(modem, Reopen::Xband(game), Trace::start());
    }

    fn request_open_source_traced(
        &mut self,
        game: impl Into<Locator>,
        request: Reopen,
        trace: crate::load_trace::Trace,
    ) {
        let locator = game.into();
        self.begin_launch();
        self.opened_whole = super::game_switch::whole_file(&locator);
        trace.requested();
        self.load_trace = trace;
        let trace = self.load_trace.clone();
        let config = Arc::new(self.config.settings.clone());
        let folders = self.folders.clone();
        let fallback = self
            .game
            .as_ref()
            .filter(|game| game.files.notice.is_some())
            .map(|game| (game.key.clone(), game.files.clone()));
        let owned = locator.clone();
        let entry = self.library.declared(&locator).cloned();
        let reopen = request.clone();
        let candidates = self.attached_candidates();
        let queued = trace.step("prepare_queue_wait");
        self.log_launch(format_args!("Launch requested: {locator}"));
        let started = Load::start(
            locator.clone(),
            config.clone(),
            trace.clone(),
            self.pending(&locator),
            move || {
                drop(queued);
                let fallback = fallback.as_ref().map(|(key, files)| (key.as_str(), files));
                let _prepare = trace.step("prepare_total");
                let staged = identity::second_look(|| {
                    if let (Reopen::Mvs, Locator::File(source)) = (&request, &owned) {
                        launch::stage_mvs(&config, &folders, source, &trace)
                    } else {
                        launch::stage_located(
                            &config,
                            &folders,
                            &owned,
                            entry.as_ref(),
                            fallback,
                            &trace,
                        )
                    }
                });
                let mut staged = match staged {
                    Ok(staged) => staged,
                    Err(refusal) => {
                        let _search = trace.step("attached_search");
                        let moved = crate::attached::search(&refusal, &candidates);
                        if moved.is_empty() {
                            return Err(refusal);
                        }
                        return Ok(Prepared::AttachedMoved(Box::new(refusal), moved));
                    }
                };
                if let Reopen::Xband(game) = request {
                    staged.insert_xband(&config, &folders, &game)?;
                    return Ok(Prepared::Game(Box::new(staged)));
                }
                let _companions = trace.step("companion_discovery");
                staged.discover();
                Ok(Prepared::Game(Box::new(staged)))
            },
        );
        match started {
            Ok(mut load) => {
                load.reopen = Some(reopen);
                self.loading = Some(load);
            }
            Err(error) => self.refuse(locator, None, Problem::queue_failed(&error)),
        }
    }

    pub(super) fn request_open_libretro(
        &mut self,
        core_path: std::path::PathBuf,
        rom: Option<Source>,
        preloaded: Option<(String, Vec<u8>)>,
    ) {
        let source = rom
            .clone()
            .unwrap_or_else(|| Source::file(core_path.clone()));
        // Not `request_disc`: a core keeps the game it was given, and uses no
        // firmware of the BIOS page.
        self.request_preparation(source, move |config, folders, source, trace| {
            let lookup = launch::libretro::CoreLookup::scan(folders, config);
            let path = lookup.resolve(&core_path).map_err(|error| {
                let error = top_libretro_host::LoadError::Path(error);
                launch::Refusal::of(
                    source.into(),
                    None,
                    crate::load_error::libretro_load_error(&error),
                )
            })?;
            let mut staged = launch::libretro::stage_with_catalog(
                config,
                folders,
                &path,
                rom.as_ref(),
                preloaded,
                &lookup.catalog,
                &std::collections::BTreeMap::new(),
            )?;
            staged.trace = trace.clone();
            Ok(Prepared::Game(Box::new(staged)))
        });
    }

    pub(super) fn request_tdo(&mut self) {
        self.request_disc(
            Source::file(launch::tdo::PLAYER),
            |config, folders, source, trace| {
                launch::tdo::stage(config, folders, source, None, trace)
            },
        );
    }

    pub(super) fn request_saturn(&mut self) {
        let title = self.bridge.locale().t("saturn-start-console");
        self.request_disc(Source::file(title), |config, folders, source, trace| {
            let mut staged =
                launch::family::stage_empty(config, folders, source, top_content::Family::Saturn)?;
            staged.trace = trace.clone();
            Ok(staged)
        });
    }

    pub(super) fn request_pcfx(&mut self) {
        self.request_disc(
            Source::file(launch::pcfx::PLAYER),
            |config, folders, source, trace| {
                launch::pcfx::stage(config, folders, source, None, trace)
            },
        );
    }

    /// Start the Atari XEGS with no cartridge: BASIC or the built-in game.
    pub(super) fn request_xegs(&mut self, basic: bool) {
        let id = if basic {
            launch::a8::BASIC_ID
        } else {
            launch::a8::BUILT_IN_GAME_ID
        };
        self.request_open_source(id);
    }

    pub(super) fn request_ngcd(
        &mut self,
        disc: Option<(Source, launch::ngcd::Candidate, top_content::DiscFamily)>,
    ) {
        let (source, mut imported, family) = disc.map_or_else(
            || {
                (
                    Source::file(launch::ngcd::PLAYER),
                    None,
                    top_content::DiscFamily::NeoGeoCd,
                )
            },
            |(source, imported, family)| (source, Some(imported), family),
        );
        let path = imported.as_ref().map(|imported| imported.path.clone());
        self.request_disc(source, move |config, folders, source, trace| {
            let disc = match (imported.take(), &path) {
                // The first try used the disc that was open.
                (None, Some(path)) => {
                    let again = launch::ngcd::Candidate::inspect(path, folders, config);
                    Some(again.map_err(|error| {
                        let problem = Problem::new(error.to_string(), "Disc import");
                        launch::Refusal::of(source.into(), None, problem)
                    })?)
                }
                (disc, _) => disc,
            };
            launch::stage_selected_disc(config, folders, source, disc, family, trace)
        });
    }

    /// Start a Supercharger from a tape recording. This is the only way a
    /// `.wav` file becomes a game: the library and Open game refuse it.
    pub(super) fn request_tape(&mut self, path: std::path::PathBuf) {
        self.request_disc(Source::file(path), |config, folders, source, _| {
            launch::a2600::stage_tape(config, folders, source)
        });
    }

    /// Take the recording chosen for Open tape, if the dialog has closed.
    pub(super) fn poll_tape_picker(&mut self) -> bool {
        let Some(receiver) = &self.tape_picker else {
            return false;
        };
        let choice = match receiver.try_recv() {
            Ok(choice) => choice,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err(io::Error::other(
                "The tape file picker closed unexpectedly.",
            )),
        };
        self.tape_picker = None;
        match choice {
            Ok(Some(path)) => self.request_tape(path),
            Ok(None) => return false,
            Err(error) => self.report(error),
        }
        true
    }

    pub(super) fn request_mld_player(&mut self, japan: bool) {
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
        );
    }

    pub(super) fn request_mega_cd_retry(&mut self, source: Source) {
        if let Err(error) =
            self.save_disc_target(&source, top_ui::game_list::DiscTargetChoice::MegaCd)
        {
            let problem = Problem::launch_setup(SetupStep::MegaCdSystem, &error);
            self.refuse(&source, None, problem);
            return;
        }
        self.request_disc(source, |config, folders, source, trace| {
            launch::stage_disc(config, folders, source, trace, true)
        });
    }

    /// `prepare` runs again if it read firmware that was replaced by a file
    /// with the same size and time.
    fn request_disc(
        &mut self,
        source: Source,
        mut prepare: impl FnMut(&Config, &crate::folders::Folders, &Source, &Trace) -> Result
        + Send
        + 'static,
    ) {
        self.request_preparation(source, move |config, folders, source, trace| {
            identity::second_look(|| prepare(config, folders, source, trace))
                .map(|staged| Prepared::Game(Box::new(staged)))
        });
    }

    pub(super) fn request_mode1_edit(
        &mut self,
        source: Source,
        selection: Option<std::path::PathBuf>,
    ) {
        self.request_preparation(source, move |config, folders, source, _| {
            launch::mode1::prepare_edit(config, folders, source, selection.as_deref())
                .map(Prepared::Mode1Edit)
        });
    }

    fn request_preparation(
        &mut self,
        source: Source,
        prepare: impl FnOnce(&Config, &crate::folders::Folders, &Source, &Trace) -> WorkResult
        + Send
        + 'static,
    ) {
        self.begin_launch();
        let trace = crate::load_trace::Trace::start();
        self.load_trace = trace.clone();
        let config = Arc::new(self.config.settings.clone());
        let folders = self.folders.clone();
        let owned = source.clone();
        self.log_launch(format_args!("Launch requested: {}", source.path.display()));
        let locator = Locator::File(source);
        let pending = self.pending(&locator);
        let failed = locator.clone();
        match Load::start(locator, config.clone(), trace.clone(), pending, move || {
            prepare(&config, &folders, &owned, &trace)
        }) {
            Ok(load) => self.loading = Some(load),
            Err(error) => self.refuse(failed, None, Problem::queue_failed(&error)),
        }
    }

    pub(super) fn poll_load(&mut self) -> bool {
        // Check before polling even an already-completed result: edits can
        // arrive between preparation and installation. Input/presentation
        // bindings are rebuilt at switch time; these tables affect staging.
        if self
            .loading
            .as_ref()
            .is_some_and(|load| staging_changed(&load.settings, &self.config.settings))
        {
            self.restart_load("settings_changed", Problem::settings_changed);
            return true;
        }
        let Some(result) = self.loading.as_ref().and_then(Load::poll) else {
            return false;
        };
        let load = self.loading.take().expect("polled load");
        let result = match result {
            Ok(Prepared::Game(staged)) => {
                self.log_launch(format_args!(
                    "Launch prepared: {} ({:.1} s)",
                    load.locator,
                    (self.clock.now().saturating_sub(load.pending.started)).as_secs_f64()
                ));
                let opened = self.finish_open(Ok(*staged));
                if let Some(queued) = &mut self.queued {
                    queued.pending = load.pending;
                } else if let Some(starting) = &mut self.starting {
                    starting.pending = load.pending;
                }
                opened
            }
            Ok(Prepared::Mode1Edit(edit)) => {
                match self.apply_mode1_edit(&edit) {
                    Ok(()) => self.load_trace.finish("pairing_updated"),
                    Err(error) => {
                        self.load_trace.finish("pairing_failed");
                        let problem = Problem::launch_setup(SetupStep::MegaCdPairing, &error);
                        self.refuse(&load.locator, None, problem);
                    }
                }
                Ok(())
            }
            Ok(Prepared::AttachedMoved(refusal, moved)) => {
                self.attached_moved(load, *refusal, &moved)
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
    fn a_failed_launch_is_an_error_in_the_console_window() {
        assert_eq!(
            launch_level("Launch failed: game kind=io: no"),
            Level::Error
        );
        assert_eq!(launch_level("Launch slow: game took 9.0 s"), Level::Warn);
        assert_eq!(launch_level("Launch started: game"), Level::Info);
    }

    #[test]
    fn a_launch_times_every_search_for_firmware() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("bios.bin"), vec![1; 0x2_0000]).unwrap();
        let started = std::time::Instant::now();
        let ticks = std::sync::atomic::AtomicU64::new(0);
        let trace = crate::load_trace::Trace::with_clock(move || {
            started + Duration::from_secs(ticks.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
        });
        let downloads = Downloads {
            shown: Weak::new(),
            trace: trace.clone(),
        };
        identity::observed(firmware_steps(&downloads), || {
            let _ = top_runtime::firmware::Folder::scan(folder.path());
        });
        let slow = trace.launched().expect("every reading takes a second");
        assert!(
            slow.steps.iter().any(|step| step.name == "firmware_scan"),
            "{:?}",
            slow.steps
        );
    }

    /// The disc, its sheet and the BIOS are named one after the other while
    /// each comes from the cloud, and not longer.
    #[test]
    fn a_load_names_the_file_that_comes_from_the_cloud() {
        crate::desktop::use_test_cloud();
        let scratch = tempfile::tempdir().unwrap();
        let folder = scratch.path().join(crate::desktop::CLOUD_FOLDER);
        fs::create_dir(&folder).unwrap();
        let bios = folder.join("bios.bin");
        fs::write(&bios, vec![1; 0x2_0000]).unwrap();
        let shown = Arc::new(CloudFile::default());
        let name = {
            let shown = shown.clone();
            move || shown.lock().unwrap().clone()
        };
        let downloads = Downloads {
            shown: Arc::downgrade(&shown),
            trace: Trace::default(),
        };
        let firmware = firmware_steps(&downloads);
        assert!(firmware(Activity::Search(&folder)).is_none());
        let reading = firmware(Activity::Read {
            file: &bios,
            cloud: true,
        });
        assert_eq!(name().as_deref(), Some("bios.bin"));
        drop(reading);
        assert_eq!(name(), None);

        // The name is shown from the start of a download to its end.
        let first = downloads.begin(&folder.join("Game.cue"));
        assert_eq!(name().as_deref(), Some("Game.cue"));
        drop(first);
        downloads.fetch(&folder.join("missing.bin"));
        downloads.fetch(&bios);
        assert_eq!(name(), None);

        assert!(downloads.is_wanted());
        drop((name, shown));
        assert!(!downloads.is_wanted(), "the load was given up");
    }

    #[test]
    fn a_blocked_load_can_be_polled_and_abandoned_without_waiting() {
        let (entered, ready) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let (finished, done) = mpsc::channel();
        let source = Source::file("blocked.md");
        let load = Load::start(
            source.clone().into(),
            Arc::new(top_runtime::config::Config::default()),
            crate::load_trace::Trace::default(),
            Pending {
                title: "blocked".into(),
                game: None,
                started: Duration::ZERO,
            },
            move || {
                entered.send(()).unwrap();
                blocked
                    .recv_timeout(super::super::leaving::TEST_PATIENCE)
                    .unwrap();
                finished.send(()).unwrap();
                Err(launch::Refusal {
                    locator: Box::new(source.into()),
                    key: None,
                    choose_system: false,
                    disc_choice: None,
                    lynx_geometry: None,
                    libretro_choice: None,
                    a5200_scheme: None,
                    a8_type: None,
                    nes_board: None,
                    pce_order: None,
                    a7800_board: None,
                    problem: Box::new(Problem::new("test", "test")),
                })
            },
        )
        .unwrap();
        ready
            .recv()
            .expect("load worker closed before entering blocked step");
        assert!(load.poll().is_none());
        // Release only after Drop returns. The worker watchdog turns a joining
        // Drop into a bounded failure rather than hanging the test runner.
        drop(load);
        release.send(()).unwrap();
        done.recv()
            .expect("load worker closed before finishing blocked step");
    }
}

#[cfg(test)]
mod panic_tests {
    use super::*;

    #[test]
    fn a_panicking_worker_answers_with_its_message() {
        // Before: the panic dropped the sender, and the dialog could only
        // say that the worker stopped.
        let mut load = Load::start(
            Source::file("panics.md").into(),
            Arc::new(top_runtime::config::Config::default()),
            crate::load_trace::Trace::default(),
            Pending {
                title: "panics".into(),
                game: None,
                started: Duration::ZERO,
            },
            || panic!("synthetic preparation fault"),
        )
        .unwrap();
        load.wait_until_prepared();
        let result = load.poll().expect("prepared panic result");
        let Err(refusal) = result else {
            panic!("a panic is a refusal")
        };
        assert!(
            refusal
                .problem
                .detail
                .contains("panicked: synthetic preparation fault"),
            "{:?}",
            refusal.problem
        );
        assert!(refusal.problem.summary.contains("internal error"));
        assert_eq!(refusal.locator.file(), Some(&Source::file("panics.md")));
    }
}

#[cfg(test)]
mod desktop_tests {
    use super::*;
    use crate::{folders::Folders, launch::tests::Scratch, load_error::tests::synthetic_cartridge};
    use top_gfx_sdl::SdlBackend;
    use top_platform_sdl::SdlInput;
    use top_runtime::config::ConfigFile;

    fn neogeo_library(scratch: &Scratch) -> (Desktop, GameId, GameId) {
        let mut app = desktop(scratch);
        let root = scratch.0.join("sets");
        std::fs::create_dir(&root).unwrap();
        let file = std::fs::File::create(root.join("mslug.zip")).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        zip.start_file("fixture", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.finish().unwrap();
        app.library.start(vec![root]).unwrap();
        while app.library.scanning() {
            app.library.poll_updates();
            thread::yield_now();
        }
        let id = |app: &mut Desktop, family| {
            app.library
                .listed()
                .into_iter()
                .find(|(_, game)| game.family == Some(family))
                .unwrap()
                .0
        };
        let console = id(&mut app, top_content::Family::NeoGeo);
        let arcade = id(&mut app, top_content::Family::Arcade);
        (app, console, arcade)
    }

    // The synthetic ZIP selects a real recipe by name. With no ROM or BIOS,
    // the two loaders stop at different, deterministic checks.
    fn refused_set(app: &mut Desktop, target: GameId) -> Problem {
        let load = app.loading.take().unwrap();
        assert_eq!(load.pending.game, Some(target));
        let (Err(refusal), _) = load.receive.recv().unwrap() else {
            panic!("a synthetic ZIP cannot boot");
        };
        assert_eq!(refusal.key.as_deref(), Some("neogeo-mslug"));
        *refusal.problem
    }

    #[test]
    fn arcade_row_requests_mvs_despite_aes_and_survives_load_restart() {
        let scratch = Scratch::new("library-mvs");
        let (mut app, console, arcade) = neogeo_library(&scratch);
        for board in ["aes", "auto"] {
            app.config
                .settings
                .options
                .insert(top_runtime::NEOGEO_BOARD_KEY.into(), board.into());
            app.launch(console);
            app.loading.as_mut().unwrap().wait_until_prepared();
            app.launch(arcade);
            app.loading.as_mut().unwrap().wait_until_prepared();
            assert!(matches!(
                app.loading.as_ref().unwrap().reopen,
                Some(Reopen::Mvs)
            ));
            app.config
                .settings
                .game_boards
                .insert("neogeo-mslug".into(), "aes".into());
            app.restart_load("settings_changed", Problem::settings_changed);
            let problem = refused_set(&mut app, arcade);
            assert!(problem.detail.contains("neogeo.zip"), "{problem:?}");
            assert_eq!(
                app.config.settings.options[top_runtime::NEOGEO_BOARD_KEY],
                board
            );
            assert_eq!(app.config.settings.game_boards["neogeo-mslug"], "aes");
            app.config.settings.game_boards.remove("neogeo-mslug");
        }
    }

    #[test]
    fn neogeo_row_keeps_the_configured_aes_board_after_an_arcade_request() {
        let scratch = Scratch::new("library-aes");
        let (mut app, console, arcade) = neogeo_library(&scratch);
        app.config
            .settings
            .game_boards
            .insert("neogeo-mslug".into(), "aes".into());
        app.launch(arcade);
        app.loading.as_mut().unwrap().wait_until_prepared();
        app.launch(console);
        let problem = refused_set(&mut app, console);
        assert!(problem.summary.contains("Could not import"), "{problem:?}");
        assert_eq!(
            launch::neogeo::resolve_variant(&app.config.settings, "neogeo-mslug", false).unwrap(),
            (top_runtime::NeoGeoBoardVariant::Aes, false)
        );
    }

    #[test]
    fn only_the_last_neogeo_launch_target_appears_in_recents() {
        use top_ui::game_list::System;
        let scratch = Scratch::new("library-mvs-recent");
        let (mut app, console, arcade) = neogeo_library(&scratch);
        let locator = app.library.locator_of(console).unwrap();
        app.library_meta.played(&locator, 1_734_567_890);
        for (system, expected) in [
            (None, console),
            (Some(System::Arcade), arcade),
            (Some(System::NeoGeo), console),
        ] {
            if let Some(system) = system {
                app.library_meta.ran_as(locator.file().unwrap(), system);
            }
            app.publish_library();
            for id in [console, arcade] {
                let game = app.shell.library.tv_game(id).unwrap();
                assert_eq!(game.last_played.is_some(), id == expected);
            }
        }
    }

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
        app.request_mode1_edit(source.clone(), Some(disc.clone()));
        finish(&mut app);
        assert!(app.game.is_none(), "pairing saves the choice for Play");
        let config_path = scratch.0.join("config.toml");
        let moved = scratch.0.join("moved");
        std::fs::rename(&media, &moved).unwrap();
        let relocated_rom = moved.join("cart.32x");
        app.request_open(&relocated_rom);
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
        app.request_open(&relocated_rom);
        finish(&mut app);
        assert_eq!(app.game.as_ref().unwrap().id, running);
        assert!(app.dialog.is_some());
        app.request_mode1_edit(relocated, None);
        finish(&mut app);
        let saved = ConfigFile::open(config_path).unwrap();
        assert_eq!(crate::pairing::Mode1::entries(&saved.settings).count(), 0);
        app.request_open(&relocated_rom);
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
        app.request_open(&rom);
        assert!(app.game.is_none(), "request only queues filesystem work");
        finish(&mut app);
        let running = app.game.as_ref().unwrap().id;
        app.request_open(&scratch.0.join("missing.md"));
        finish(&mut app);
        assert_eq!(app.game.as_ref().unwrap().id, running);
        assert!(app.dialog.is_some());

        // A second request owns publication even when the first one finishes
        // later. Closing also prevents a queued result from reopening a game.
        app.request_open(&rom);
        app.request_open(&scratch.0.join("also-missing.md"));
        finish(&mut app);
        assert_eq!(app.game.as_ref().unwrap().id, running);
        app.request_open(&rom);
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
        app.request_open_source_traced(Source::file(&rom), Reopen::Plain, queued.clone());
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
        app.open_source(Source::file(scratch.0.join("missing.md")))
            .unwrap();
        assert!(app.loading.is_none());
        assert!(queued.step("superseded_queue").is_none());

        // An older game's pending first present belongs to that game, rather
        // than a later launch's synchronous refusal.
        let presenting = crate::load_trace::Trace::for_test();
        app.load_trace = presenting.clone();
        app.open_source(Source::file(scratch.0.join("missing-again.md")))
            .unwrap();
        assert!(presenting.step("unrelated_first_frame").is_some());
    }

    #[test]
    fn changed_preparation_settings_or_data_folders_restart_queued_opens() {
        use top_ui::settings::{ApplySetting, DataFolder, SettingsChange};
        let scratch = Scratch::new("load-snapshot");
        let mut app = desktop(&scratch);
        app.folders = Folders::load(scratch.0.clone(), scratch.0.clone()).unwrap();
        // The restarted launch runs, so its data folders must exist.
        for which in DataFolder::ALL {
            std::fs::create_dir_all(app.folders.path(which, &app.config.settings)).unwrap();
        }
        let source = Source::file(scratch.0.join("game.md"));
        std::fs::write(&source.path, synthetic_cartridge()).unwrap();
        for edit in 0..4 {
            let trace = crate::load_trace::Trace::for_test();
            app.request_open_source_traced(&source, Reopen::Plain, trace.clone());
            app.loading.as_mut().unwrap().wait_until_prepared();
            let pending = app.launch_pending().cloned().unwrap();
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
                }
            }
            app.poll_load();
            assert!(app.game.is_none(), "stale prepared result was installed");
            assert!(trace.step("discarded_snapshot").is_none());
            // Before: the load was dropped and nothing said so. Now the
            // same request starts again under the same indicator.
            assert_eq!(app.launch_pending(), Some(&pending), "edit {edit}");
            finish(&mut app);
            assert!(
                app.game.is_some(),
                "edit {edit}: restarted launch ran; dialog {:?}, mdplus {}, import {}",
                app.dialog.as_ref().map(|d| (&d.title, &d.lines, &d.detail)),
                app.mdplus_prompt.is_some(),
                app.import.is_some()
            );
            assert!(app.dialog.is_none(), "edit {edit}");
            app.close().unwrap();
        }
    }

    #[test]
    fn changed_settings_under_a_request_that_cannot_restart_say_so() {
        let scratch = Scratch::new("load-snapshot-refused");
        let mut app = desktop(&scratch);
        let source = Source::file(scratch.0.join("game.md"));
        std::fs::write(&source.path, synthetic_cartridge()).unwrap();
        app.request_mode1_edit(source, None);
        app.loading.as_mut().unwrap().wait_until_prepared();
        app.config
            .settings
            .bios
            .insert("folder".into(), "new-bios".into());
        assert!(app.poll_load());
        assert!(app.loading.is_none());
        let dialog = app.dialog.as_ref().expect("a dialog, not silence");
        assert!(
            dialog.lines[0].starts_with("Settings changed while this game was loading"),
            "{:?}",
            dialog.lines
        );
    }

    fn launch_log(app: &Desktop) -> String {
        std::fs::read_to_string(
            app.diagnostic_directory()
                .join(crate::diagnostic_log::LAUNCH_LOG),
        )
        .unwrap_or_default()
    }

    fn input() -> top_ui::UiInput {
        top_ui::UiInput {
            size: [1152, 720],
            scale: 1.,
            time: 0.,
            focused: true,
        }
    }

    #[test]
    fn a_cancelled_launch_leaves_at_once_and_the_game_that_runs_goes_on() {
        let scratch = Scratch::new("launch-cancel");
        let mut app = desktop(&scratch);
        app.config.settings.save_diagnostic_logs = true;
        let rom = scratch.0.join("Runs.md");
        std::fs::write(&rom, synthetic_cartridge()).unwrap();
        app.request_library(GameId(7), &Source::file(&rom).into());
        finish(&mut app);
        let running = app.game.as_ref().unwrap().id;
        app.start_in_place = false;

        let other = scratch.0.join("Given Up.md");
        std::fs::write(&other, synthetic_cartridge()).unwrap();
        // While it is prepared, and while its machine is built.
        for built in [false, true] {
            app.request_library(GameId(8), &Source::file(&other).into());
            if built {
                app.loading.as_mut().unwrap().wait_until_prepared();
                assert!(app.poll_load());
                assert!(app.starting.is_some());
            }
            app.cancel_launch();
            assert!(app.launch_pending().is_none(), "built {built}");
            assert!(app.dialog.is_none(), "built {built}");
            assert_eq!(app.game.as_ref().unwrap().id, running, "built {built}");
            assert!(!app.game.as_ref().unwrap().paused(), "built {built}");
        }
        let log = launch_log(&app);
        let cancelled = log
            .lines()
            .filter(|line| {
                line.contains("Launch abandoned (cancelled): ") && line.contains("Given Up.md")
            })
            .count();
        assert_eq!(cancelled, 2, "{log}");
        // Nothing is left to cancel.
        app.cancel_launch();
        assert_eq!(app.game.as_ref().unwrap().id, running);
    }

    fn has_label(frame: &top_ui::UiFrame, label: &str) -> bool {
        frame.accessibility.as_ref().is_some_and(|tree| {
            tree.nodes.iter().any(|(_, node)| {
                node.role() == top_ui::accesskit::Role::Label
                    && (node.label() == Some(label) || node.value() == Some(label))
            })
        })
    }

    #[test]
    fn a_launch_is_pending_from_the_request_until_it_runs_or_fails() {
        let scratch = Scratch::new("launch-state");
        let mut app = desktop(&scratch);
        app.config.settings.save_diagnostic_logs = true;
        let rom = scratch.0.join("Pending Game.md");
        std::fs::write(&rom, synthetic_cartridge()).unwrap();
        let source = Source::file(&rom);

        // Pending as soon as it is asked for, before any filesystem work.
        app.request_library(GameId(7), &source.clone().into());
        let pending = app.launch_pending().cloned().expect("pending at once");
        assert_eq!(pending.title, "Pending Game");
        assert_eq!(pending.game, Some(GameId(7)));
        let (mut frame, _, _) = app.layout(input(), false, Vec::new());
        frame.textures.clear();
        assert!(has_label(&frame, "Loading Pending Game…"));
        assert!(!has_label(&frame, "Ready"));
        // A repeated double-click keeps the load in flight.
        app.request_library(GameId(7), &source.clone().into());
        assert_eq!(app.launch_pending(), Some(&pending));
        // A different file replaces it, and the indicator follows.
        let other = Source::file(scratch.0.join("Other Game.md"));
        app.request_library(GameId(9), &other.clone().into());
        let replaced = app.launch_pending().unwrap();
        assert_eq!(
            (replaced.title.as_str(), replaced.game),
            ("Other Game", Some(GameId(9)))
        );
        assert!(
            launch_log(&app)
                .lines()
                .any(|line| line.contains("Launch abandoned (superseded): ")
                    && line.contains("Pending Game.md")),
            "{}",
            launch_log(&app)
        );
        app.request_library(GameId(7), &source.clone().into());

        // Pending -> running.
        finish(&mut app);
        assert!(app.launch_pending().is_none());
        assert!(app.game.is_some());
        assert!(app.dialog.is_none());
        let running = app.game.as_ref().unwrap().id;
        let (mut frame, _, _) = app.layout(input(), false, Vec::new());
        frame.textures.clear();
        assert!(!has_label(&frame, "Loading Pending Game…"));

        // Pending -> failed: the dialog says what and the game stays.
        let gone = scratch.0.join("Gone.md");
        app.request_library(GameId(8), &Source::file(&gone).into());
        assert_eq!(app.launch_pending().unwrap().title, "Gone");
        finish(&mut app);
        assert!(app.launch_pending().is_none());
        assert_eq!(app.game.as_ref().unwrap().id, running);
        let dialog = app.dialog.as_ref().expect("a failure dialog");
        assert_eq!(dialog.title, "\u{201c}Gone\u{201d} did not start");
        assert!(dialog.lines[0].starts_with("The file is no longer there."));

        let log = launch_log(&app);
        for line in [
            "Launch requested: ",
            "Launch already in progress: ",
            "Launch prepared: ",
            "Launch started: ",
        ] {
            assert!(
                log.lines()
                    .any(|entry| entry.contains(line) && entry.contains("Pending Game.md")),
                "{line}\n{log}"
            );
        }
        assert!(
            log.lines().any(|entry| entry.contains("Launch failed: ")
                && entry.contains("Gone.md")
                && entry.contains("kind=missing_file")
                && entry.contains("The file is no longer there.")),
            "{log}"
        );
        app.close().unwrap();
    }

    #[test]
    fn only_a_slow_launch_logs_its_slow_steps() {
        use std::sync::atomic::{AtomicU64, Ordering};
        // Every reading of the clock moves it on, so each step takes at
        // least one tick: over a tenth of a second, or nothing at all.
        for (tick, slow) in [(150, true), (0, false)] {
            let scratch = Scratch::new("launch-slow-steps");
            let mut app = desktop(&scratch);
            app.config.settings.save_diagnostic_logs = true;
            let rom = scratch.0.join("Slow Game.md");
            std::fs::write(&rom, synthetic_cartridge()).unwrap();
            let start = std::time::Instant::now();
            let now = AtomicU64::new(0);
            let trace = Trace::with_clock(move || {
                start + Duration::from_millis(now.fetch_add(tick, Ordering::Relaxed))
            });
            app.request_open_source_traced(Source::file(&rom), Reopen::Plain, trace);
            finish(&mut app);
            assert!(app.game.is_some());
            let log = launch_log(&app);
            assert!(log.contains("Launch started: "), "{log}");
            assert_eq!(log.contains("Launch slow: "), slow, "{log}");
            for step in [
                "prepare_total",
                "prepared_result_wait",
                "runtime_startup",
                "close_previous_runtime_and_stream",
                "remember_mode1_source",
                "mounted_media",
                "assemble_running",
                "savestate_slots",
                "library_meta_played",
                "enable_diagnostic_log",
                "load_report_logs",
                "publish_library",
                "refresh_shader",
                "launch_log_write",
            ] {
                assert_eq!(
                    log.contains(&format!("Launch step: {step} took ")),
                    slow,
                    "{step}\n{log}"
                );
            }
            app.close().unwrap();
        }
    }

    #[test]
    fn launch_log_is_written_only_with_diagnostic_logs_on() {
        let scratch = Scratch::new("launch-log-off");
        let mut app = desktop(&scratch);
        app.request_open(&scratch.0.join("missing.md"));
        finish(&mut app);
        assert!(app.dialog.is_some());
        assert!(
            !app.diagnostic_directory()
                .join(crate::diagnostic_log::LAUNCH_LOG)
                .exists()
        );
    }

    #[test]
    fn a_library_entry_without_a_file_says_so() {
        let scratch = Scratch::new("launch-not-in-library");
        let mut app = desktop(&scratch);
        app.config.settings.save_diagnostic_logs = true;
        // Before: an ID the rescan dropped returned Ok(()) and drew nothing.
        app.launch(GameId(4242));
        assert!(app.loading.is_none());
        let dialog = app.dialog.as_ref().expect("a dialog, not silence");
        assert_eq!(dialog.title, "The game did not start");
        assert!(dialog.lines[0].contains("no longer in the library"));
        assert!(
            launch_log(&app).contains("Launch failed: library entry 4242 kind=not_in_library"),
            "{}",
            launch_log(&app)
        );

        // Before: a recent XBAND entry whose file is gone did the same.
        let gone = Source::file(scratch.0.join("XBAND Modem.md"));
        app.recent_xband.insert(GameId(77), gone);
        app.dialog = None;
        app.launch(GameId(77));
        assert!(app.loading.is_none());
        let dialog = app.dialog.as_ref().expect("a dialog, not silence");
        assert!(dialog.lines[0].starts_with("The file is no longer there."));
        assert!(launch_log(&app).contains("XBAND Modem.md"));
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
    fn unknown_libretro_core_shows_available_ids_in_launch_dialog() {
        let scratch = Scratch::new("libretro-core-dialog");
        let dir = scratch.0.join("Libretro");
        std::fs::create_dir(&dir).unwrap();
        let ext = top_libretro_host::CoreCatalog::platform_core_extension();
        std::fs::write(dir.join(format!("installed_libretro{ext}")), []).unwrap();
        let mut app = desktop(&scratch);
        app.request_open_libretro("missing_core_id".into(), None, None);
        finish(&mut app);
        let dialog = app.dialog.take().expect("a persistent launch error");
        let detail = dialog.detail.unwrap();
        assert!(detail.contains("missing_core_id") && detail.contains("installed_libretro"));
        assert!(app.game.is_none());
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
        while app.presenter.picture.is_none() {
            app.refresh_game();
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
        while let Some(load) = app.loading.as_mut() {
            load.wait_until_prepared();
            app.poll_load();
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
                    app.request_open(&rom);
                    finish(&mut app);
                    let prepared = now.elapsed();
                    while app.presenter.picture.is_none() {
                        app.refresh_game();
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
