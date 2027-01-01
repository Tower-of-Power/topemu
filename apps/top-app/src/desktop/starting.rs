// SPDX-License-Identifier: MPL-2.0
//! A launch whose session is being built.
//!
//! A helper thread builds the session and asks it what it runs with, so a slow
//! or hung one leaves a window that draws, that starts another game and that
//! closes. The desktop looks for the session on each frame, as it does for a
//! [`Load`](super::loading). There is no time limit: Hardcore is judged from
//! the entries the session reports (ADR-0042 §2.4), and no answer is not a
//! verdict.
//!
//! Until then the previous game stays installed and held. The new session is
//! paused and has run nothing.
use std::{io, path::PathBuf, sync::mpsc, thread, time::Duration};

use top_content::Locator;
use top_host_api::wire::Entry;
use top_platform_sdl::SdlAudio;
use top_runtime::{
    Command, CommandError, Event, RuntimeOptions,
    config::Config,
    input,
    movie::{BenchMovie, MovieCommand},
};
use top_ui::game_list::GameId;

use super::{Desktop, compare::Gate, disc::Attachment, loading::Pending, locked::Rejoin};
use crate::{GameRuntime, launch, load_error::Problem};

/// What waits on the desktop for a session, and goes with it to the player.
pub(super) struct Setup {
    pub(super) audio: Option<SdlAudio>,
    pub(super) gate: Gate,
    pub(super) attachment: Option<Attachment>,
    pub(super) notice: Option<String>,
    /// The archive that was opened without naming a game inside it.
    pub(super) opened_whole: Option<PathBuf>,
    pub(super) diagnostic_run: crate::diagnostic_log::Run,
    pub(super) on_bench: bool,
}

/// A new session on its way to the player.
pub(super) struct Start {
    pub(super) staged: launch::Staged,
    pub(super) core: NewCore,
    pub(super) setup: Setup,
}

/// What the helper thread made of a staged game.
pub(super) struct Built {
    staged: launch::Staged,
    session: Result<(NewCore, Vec<Entry>), launch::Refusal>,
}

impl Built {
    fn execution_matches(&self, selection: &super::profiles::Selection) -> bool {
        let Ok((core, _)) = &self.session else {
            // Preserve the launcher's own error if construction failed.
            return true;
        };
        core.0
            .as_ref()
            .and_then(|game| game.execution.as_ref())
            .is_some_and(|report| {
                report.valid()
                    && report.selected == selection.choice
                    && selection
                        .expected
                        .as_ref()
                        .is_none_or(|expected| expected == report)
            })
    }

    pub(super) fn into_parts(
        self,
    ) -> (
        launch::Staged,
        Result<(NewCore, Vec<Entry>), launch::Refusal>,
    ) {
        (self.staged, self.session)
    }
}

/// What the helper thread needs besides the staged game.
pub(super) struct Order {
    pub(super) clock: top_runtime::MonotonicClock,
    pub(super) options: RuntimeOptions,
    pub(super) media: Option<std::sync::Arc<top_runtime::mdcd::MdCdMedia>>,
    pub(super) performance: bool,
    pub(super) on_bench: bool,
}

/// Build the session. Runs on the helper thread.
fn build(staged: &launch::Staged, order: Order) -> Result<(NewCore, Vec<Entry>), launch::Refusal> {
    if top_activity::enabled() {
        staged.diagnostic_media(order.media.as_deref()).report();
    }
    let startup = staged.trace.step("runtime_startup");
    let core = staged.spawn_with_media(order.clock, order.options, order.media)?;
    drop(startup);
    let mut core = NewCore::new(core);
    if order.on_bench {
        // The bench has not been powered on, and judges nothing.
        return Ok((core, Vec::new()));
    }
    let entries = core
        .ask(order.performance)
        .map_err(|error| staged.refusal(&error))?;
    // Validate the actual constructor before any movie or claim can run.
    if let Some(profile) = staged.staged_profile()
        && core
            .0
            .as_ref()
            .and_then(|game| game.execution.as_ref())
            .is_none_or(|report| !report.valid() || report.selected != profile)
    {
        return Err(staged.refusal(&io::Error::other(top_i18n::t!("execution-switch-failed"))));
    }
    if let Some(movie) = staged.movie() {
        core.play(movie).map_err(|error| staged.refusal(&error))?;
    }
    Ok((core, entries))
}

/// A core that no game owns yet. Dropping it never waits for its thread.
pub(super) struct NewCore(Option<GameRuntime>);

impl NewCore {
    pub(super) const fn new(core: GameRuntime) -> Self {
        Self(Some(core))
    }

    /// Wait until the session accepts commands, and take its entries.
    fn ask(&mut self, performance: bool) -> io::Result<Vec<Entry>> {
        let core = self.0.as_mut().expect("a new core is taken once");
        if performance {
            core.send(Command::Performance(true))?;
        }
        let entries = core
            .runtime
            .inspect(|_, inspected| (inspected.execution, inspected.entries))?;
        let (execution, entries) = entries.recv().map_err(|_| {
            // The core thread dropped the question: it has gone.
            io::Error::new(
                io::ErrorKind::BrokenPipe,
                "The core stopped while the game was starting.",
            )
        })?;
        core.execution = execution;
        Ok(entries)
    }

    /// Put the movie in, before anything else reaches the machine.
    fn play(&mut self, movie: &BenchMovie) -> io::Result<()> {
        let core = self.0.as_mut().expect("a new core is taken once");
        let sent = core.send(Command::Movie(MovieCommand::Play {
            movie: Box::new(movie.clone()),
            unchecked: false,
        }))?;
        loop {
            // The core is new, so what it says before this has no reader yet.
            let event = core.runtime.events().recv().map_err(io::Error::other)?;
            if let Event::Command { tag, result } = event
                && tag == sent
            {
                return match result {
                    Ok(_) => Ok(()),
                    Err(CommandError::Movie(refusal)) => Err(io::Error::other(refusal.to_string())),
                    Err(error) => Err(io::Error::other(format!("{error:?}"))),
                };
            }
        }
    }

    pub(super) fn into_inner(mut self) -> GameRuntime {
        self.0.take().expect("a new core is taken once")
    }
}

impl Drop for NewCore {
    fn drop(&mut self) {
        let Some(GameRuntime { runtime, .. }) = self.0.take() else {
            return;
        };
        // Without patience: its thread ends by itself, if it can.
        let _ = runtime.shutdown_within(Duration::ZERO);
    }
}

/// A launch that waits until both games of a bench go on by themselves.
pub(super) struct Queued {
    pub(super) staged: launch::Staged,
    pub(super) attachment: Option<Attachment>,
    pub(super) notice: Option<String>,
    pub(super) opened_whole: Option<PathBuf>,
    pub(super) pending: Pending,
}

/// What the desktop still has to do once the game has started, or has not.
#[derive(Default)]
pub(super) enum After {
    #[default]
    Nothing,
    /// Commit the per-game preference only once its cold boot succeeds.
    Profile(super::profiles::Selection),
    /// The rest of a move between locked and unlocked time.
    Rejoin(Box<Rejoin>),
    /// Continue screen 1's game from this state.
    PutBack { image: Vec<u8>, running: bool },
}

/// What a new session is built against. It reads the previous game's save and
/// shares no file with screen 2, so a change makes it stale.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Before {
    game: Option<(GameId, top_host_api::Time)>,
    paused: bool,
    compare: bool,
}

pub(super) struct Starting {
    pub(super) locator: Locator,
    pub(super) setup: Setup,
    pub(super) before: Before,
    pub(super) config: Config,
    /// Whether the held game was running.
    pub(super) resume: bool,
    pub(super) cheats_enabled: bool,
    pub(super) rewind_enabled: bool,
    pub(super) built: mpsc::Receiver<Built>,
    pub(super) pending: Pending,
    pub(super) then: After,
}

/// Whether a session built with `old` misses a setting of `new`. The library's
/// view and the hotkeys change as the player looks around, and no session
/// reads them.
fn needs_rebuild(old: &Config, new: &Config) -> bool {
    let session = |config: &Config| {
        let mut config = config.clone();
        config.library_view.clear();
        config.hotkeys.clear();
        config.retroachievements = top_runtime::config::RetroAchievementsConfig {
            enabled: config.retroachievements.enabled,
            ..Default::default()
        };
        config
    };
    session(old) != session(new)
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn before_start(&self) -> Before {
        Before {
            game: self
                .game
                .as_ref()
                .map(|game| (game.id, game.core.runtime.status().cut)),
            paused: self.game.as_ref().is_none_or(super::Running::paused),
            compare: self.compare.is_some(),
        }
    }

    /// Build the session of `staged` on a helper thread. If the thread does
    /// not start or panics, the receiver is disconnected.
    pub(super) fn build(&self, staged: launch::Staged, order: Order) -> mpsc::Receiver<Built> {
        let (send, built) = mpsc::channel();
        let wake = self.frame_wake.clone();
        if let Err(error) = thread::Builder::new()
            .name("game-start".into())
            // Some sessions are assembled by value before their own thread
            // takes them.
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let session = build(&staged, order);
                // Abandoned, the session is dropped here.
                let _ = send.send(Built { staged, session });
                if let Some(wake) = wake {
                    wake();
                }
            })
        {
            super::say(&format!("Could not start the game's helper: {error}"));
        }
        built
    }

    /// Finish a launch whose session has been built. Returns whether anything
    /// changed.
    pub(super) fn poll_start(&mut self) -> bool {
        let Some(starting) = &self.starting else {
            return false;
        };
        let built = match starting.built.try_recv() {
            Ok(built) => Some(built),
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => None,
        };
        let stale = starting.before != self.before_start();
        let Some(Starting {
            locator,
            setup,
            config,
            resume,
            cheats_enabled,
            rewind_enabled,
            pending,
            then,
            ..
        }) = self.starting.take()
        else {
            return false;
        };
        let launched = self.launch_id;
        let current = &self.config.settings;
        let restage = super::loading::staging_changed(&config, current);
        let rebuild = stale || needs_rebuild(&config, current);
        let result = match built {
            None => {
                self.start_refused(&locator, Problem::worker_stopped(None), resume);
                Ok(())
            }
            Some(built)
                if restage
                    || matches!(&then, After::Profile(selection)
                if self.profile_locked() || !built.execution_matches(selection)) =>
            {
                // The prepared game must still match the requested unlocked session.
                drop(built);
                self.start_refused(&locator, Problem::settings_changed(), resume);
                Ok(())
            }
            // The previous game ran on, screen 2 or a setting changed. Hold
            // and build again from what holds now.
            Some(built) if rebuild => self.start_again(built, setup),
            Some(built) => self.judge_start(built, setup, resume, cheats_enabled, rewind_enabled),
        };
        if let Err(error) = result {
            self.report(error);
        }
        if let Some(again) = &mut self.starting {
            again.pending = pending;
            again.then = then;
        } else {
            self.after_start(then, self.launch_id != launched);
        }
        true
    }

    fn start_refused(&mut self, locator: &Locator, problem: Problem, resume: bool) {
        self.release(resume);
        self.refuse(locator, None, problem);
        if self.game.is_none() {
            self.achievements.unload_game();
        }
    }

    fn start_again(&mut self, built: Built, setup: Setup) -> io::Result<()> {
        let Built { staged, session } = built;
        if let Ok((core, _)) = session {
            // This session has answered, so its thread ends at once. Wait for
            // it: it may hold a device the next session needs.
            let _ = super::leaving::stop(core.into_inner().runtime);
        }
        let Setup {
            attachment,
            notice,
            opened_whole,
            ..
        } = setup;
        self.opened_whole = opened_whole;
        self.switch(staged, attachment, notice)
    }

    fn judge_start(
        &mut self,
        built: Built,
        mut setup: Setup,
        resume: bool,
        cheats_enabled: bool,
        rewind_enabled: bool,
    ) -> io::Result<()> {
        let Built { staged, session } = built;
        let result = session.and_then(|(core, entries)| {
            let mut core = core.into_inner();
            // A playback earns no achievements.
            let judged = if setup.on_bench || staged.movie().is_some() {
                Ok(())
            } else {
                self.judge(&staged, &mut core, cheats_enabled, rewind_enabled, entries)
            };
            let core = NewCore::new(core);
            judged.map(|()| core)
        });
        for line in self.achievements.drain_logs() {
            self.diagnostic(format_args!("{line}"));
        }
        let refusal = match result {
            Ok(core) => {
                return self.finish_switch(Start {
                    staged,
                    core,
                    setup,
                });
            }
            Err(refusal) => refusal,
        };
        let attachment = setup.attachment.take();
        let Some(message) = self.start_failed(&staged, attachment, refusal, resume) else {
            return Ok(());
        };
        // Start once more without the CD. `switch` holds the game again.
        self.release(resume);
        self.opened_whole = setup.opened_whole;
        self.switch(staged, None, Some(message))
    }

    /// Finish a start in place, for the many tests that open a game and go on.
    #[cfg(test)]
    pub(super) fn wait_for_start(&mut self) {
        while self.starting.is_some() {
            if !self.poll_start() {
                thread::sleep(Duration::from_millis(1));
            }
        }
    }

    /// Start the launch that waited for a bench to end. Returns whether
    /// anything changed.
    pub(super) fn poll_queued(&mut self) -> bool {
        if self.starting.is_some() || self.starting_two.is_some() {
            return false;
        }
        let Some(queued) = self.queued.take() else {
            return false;
        };
        self.opened_whole = queued.opened_whole;
        if let Err(error) = self.switch(queued.staged, queued.attachment, queued.notice) {
            self.report(error);
        }
        if let Some(starting) = &mut self.starting {
            starting.pending = queued.pending;
        }
        true
    }

    /// Give up a start that another launch replaces. The held game goes on.
    pub(super) fn discard_start(&mut self, reason: &'static str) {
        let Some(starting) = self.take_start(reason) else {
            return;
        };
        if matches!(starting.then, After::Rejoin(_)) {
            // The held game was on its way to another timeline, and its bench
            // ends with this start. Its save is on disk.
            self.abandon_bench();
            if let Err(error) = self.close() {
                self.report(error);
            }
        } else {
            self.release(starting.resume);
        }
        if self.game.is_none() {
            self.achievements.unload_game();
        }
    }

    /// Take a start that will not be finished. Drop it after the held game:
    /// it may own the bench that game is on.
    pub(super) fn take_start(&mut self, reason: &'static str) -> Option<Starting> {
        let starting = self.starting.take()?;
        self.queued = None;
        self.load_trace.finish(reason);
        self.log_launch(format_args!(
            "Launch abandoned ({reason}): {}",
            starting.locator
        ));
        Some(starting)
    }

    pub(super) fn after_start(&mut self, then: After, started: bool) {
        match then {
            After::Nothing => {}
            After::Profile(selection) => {
                if started {
                    self.remember_profile(&selection);
                }
            }
            After::Rejoin(rejoin) => self.rejoin(*rejoin, started),
            After::PutBack { image, running } => {
                if started {
                    self.put_back(top_ui::shell::Screen::One, image, running);
                }
            }
        }
    }
}
