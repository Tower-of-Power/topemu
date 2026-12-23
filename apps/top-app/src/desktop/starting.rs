// SPDX-License-Identifier: MPL-2.0
//! A launch whose session was built and whose Hardcore eligibility is open.
//!
//! Hardcore is judged from the entries the session itself reports (ADR-0042
//! §2.4), and only its core thread can read them. The desktop asks once and
//! looks for the answer on each frame, like a [`Load`](super::loading), so a
//! core that never answers leaves a window that draws, that starts another
//! game and that closes. There is no time limit: no answer is not a verdict.
//!
//! Until the answer comes the previous game stays installed and held. The new
//! session is paused and has run nothing.
use std::{io, path::PathBuf, sync::mpsc, thread};

use top_host_api::Entry;
use top_platform_sdl::SdlAudio;
use top_runtime::{Runtime, input};
use top_ui::game_list::GameId;

use super::{Desktop, compare::Gate, disc::Attachment, loading::Pending, locked::Rejoin};
use crate::{GameRuntime, launch};

/// A new session on its way to the player.
pub(super) struct Start {
    pub(super) staged: launch::Staged,
    pub(super) core: NewCore,
    pub(super) audio: Option<SdlAudio>,
    pub(super) gate: Gate,
    pub(super) attachment: Option<Attachment>,
    pub(super) notice: Option<String>,
    /// The archive that was opened without naming a game inside it.
    pub(super) opened_whole: Option<PathBuf>,
    pub(super) diagnostic_run: crate::diagnostic_log::Run,
    pub(super) on_bench: bool,
}

/// A core that no game owns yet. Dropping it never waits for its thread.
pub(super) struct NewCore(Option<GameRuntime>);

impl NewCore {
    pub(super) const fn new(core: GameRuntime) -> Self {
        Self(Some(core))
    }

    #[cfg(test)]
    pub(super) fn runtime(&self) -> &Runtime {
        &self.0.as_ref().expect("a new core is taken once").runtime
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
        leave(runtime);
    }
}

/// Stop a session without waiting for it. Dropping a runtime joins its core
/// thread, and a core that hangs would take the window with it.
fn leave(runtime: Runtime) {
    // Without a thread to wait on, the closure and the runtime in it are
    // dropped here, which is the wait this avoids; there is nothing better.
    if let Err(error) = thread::Builder::new()
        .name("abandoned-start".into())
        .spawn(move || drop(runtime))
    {
        super::say(&format!("Could not leave a started core: {error}"));
    }
}

/// What the desktop still has to do once the game has started, or has not.
#[derive(Default)]
pub(super) enum After {
    #[default]
    Nothing,
    /// The rest of a move between locked and unlocked time.
    Rejoin(Box<Rejoin>),
    /// Continue screen 1's game from this state.
    PutBack { image: Vec<u8>, running: bool },
}

/// What a new session was built against. It read the previous game's save and
/// shares no file with screen 2, so a change makes it stale.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Before {
    game: Option<(GameId, top_host_api::Time)>,
    paused: bool,
    compare: bool,
}

pub(super) struct Starting {
    pub(super) start: Start,
    pub(super) before: Before,
    /// Whether the held game was running.
    pub(super) resume: bool,
    pub(super) cheats_enabled: bool,
    pub(super) rewind_enabled: bool,
    pub(super) entries: mpsc::Receiver<Vec<Entry>>,
    pub(super) pending: Pending,
    pub(super) then: After,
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

    /// Finish a launch whose session has answered. Returns whether anything
    /// changed.
    pub(super) fn poll_start(&mut self) -> bool {
        let Some(starting) = &self.starting else {
            return false;
        };
        let entries = match starting.entries.try_recv() {
            Ok(entries) => Some(entries),
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => None,
        };
        let stale = starting.before != self.before_start();
        let Some(Starting {
            start,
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
        let result = if stale {
            // The previous game ran on or screen 2 changed while this session
            // was starting. Hold and build again from what is on disk now.
            self.start_again(start)
        } else {
            self.judge_start(start, entries, resume, cheats_enabled, rewind_enabled)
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

    fn start_again(&mut self, start: Start) -> io::Result<()> {
        let Start {
            staged,
            core,
            audio,
            attachment,
            notice,
            opened_whole,
            ..
        } = start;
        // This session answered or has gone, so its thread ends at once. Wait
        // for it: it may hold a device the next session needs.
        drop((core.into_inner(), audio));
        self.opened_whole = opened_whole;
        self.switch(staged, attachment, notice)
    }

    fn judge_start(
        &mut self,
        mut start: Start,
        entries: Option<Vec<Entry>>,
        resume: bool,
        cheats_enabled: bool,
        rewind_enabled: bool,
    ) -> io::Result<()> {
        let mut core = start.core.into_inner();
        let result = entries
            .ok_or_else(|| {
                // The core thread dropped the question: it has gone.
                start.staged.refusal(&io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "The core stopped while the game was starting.",
                ))
            })
            .and_then(|entries| {
                self.judge(
                    &start.staged,
                    &mut core,
                    cheats_enabled,
                    rewind_enabled,
                    entries,
                )
            });
        start.core = NewCore::new(core);
        for line in self.achievements.drain_logs() {
            self.diagnostic(format_args!("{line}"));
        }
        let Err(refusal) = result else {
            return self.finish_switch(start);
        };
        let attachment = start.attachment.take();
        let retry = self.start_failed(&start.staged, attachment, refusal, resume);
        if let Some(message) = retry {
            // Start once more without the CD. `switch` holds the game again.
            self.release(resume);
            start.notice = Some(message);
            return self.start_again(start);
        }
        Ok(())
    }

    /// Give up a start that another launch replaces. The held game goes on.
    pub(super) fn discard_start(&mut self, reason: &'static str) {
        let Some(starting) = self.take_start(reason) else {
            return;
        };
        if matches!(starting.then, After::Rejoin(_)) {
            // The held game was on its way to another timeline, and its bench
            // ends with this start. Its save is on disk.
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
        self.load_trace.finish(reason);
        self.log_launch(format_args!(
            "Launch abandoned ({reason}): {}",
            starting.start.staged.source.path.display()
        ));
        Some(starting)
    }

    pub(super) fn after_start(&mut self, then: After, started: bool) {
        match then {
            After::Nothing => {}
            After::Rejoin(rejoin) => self.rejoin(*rejoin, started),
            After::PutBack { image, running } => {
                if started {
                    self.put_back(top_ui::shell::Screen::One, image, running);
                }
            }
        }
    }
}
