// SPDX-License-Identifier: MPL-2.0
//! Records a movie of the running game and plays one (ADR-0042 §2.10).
//!
//! A recording that ends, also because the game closes, is written to the
//! `Movies` folder below the data folder, so no file chooser can lose it.
//!
//! A movie plays on the running game's cartridge, which starts again as the
//! machine of the manifest and without the player's save file.
use std::{
    io,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};
use top_i18n::t;
use top_runtime::{
    Command, Event, content_key, input,
    movie::{BenchMovie, MovieCommand, MovieEvent, MovieMode, Outcome, RecordOffer, RollCommand},
};
use top_ui::{settings::DataFolder, shell::MovieOffer};

#[cfg(not(test))]
use super::leaving::PATIENCE;
use super::{Desktop, Dialog, Pending, Running, disc::Attachment};
use crate::launch::{
    Staged,
    neogeo::{SavedCabinet, load_cabinets, stage_cabinet},
};

/// The movie to play, or nothing after a cancel.
pub(super) type Choice = Receiver<io::Result<Option<Box<BenchMovie>>>>;

const FOLDER: &str = "Movies";
const EXTENSION: &str = "topmovie";

/// Whether this game can be recorded from here on, as its machine answers.
/// `None` without a game in the console.
pub(super) fn record_offer(game: &Running) -> Option<MovieOffer> {
    if game.no_disc {
        return None;
    }
    if game.other_timeline() {
        return Some(MovieOffer::LighterExecution);
    }
    Some(match game.core.runtime.status().record_offer {
        RecordOffer::Unsupported => MovieOffer::NotHere,
        RecordOffer::Part(part) => MovieOffer::Part(part),
        RecordOffer::OutsideLine => MovieOffer::OutsideLine,
        RecordOffer::Cheats => MovieOffer::Cheats,
        RecordOffer::Modified => MovieOffer::Modified,
        RecordOffer::Ready => MovieOffer::Ready,
    })
}

/// Whether this game can start again and be recorded from its power-on. It
/// starts without the debugger's changes, and its cheats go in the movie.
/// `None` also where the machine cannot record at all.
pub(super) fn start_offer(game: &Running) -> Option<MovieOffer> {
    match record_offer(game)? {
        MovieOffer::NotHere | MovieOffer::Part(_) => None,
        MovieOffer::Ready | MovieOffer::Cheats | MovieOffer::Modified => Some(if restarts(game) {
            MovieOffer::Ready
        } else {
            MovieOffer::NoRestart
        }),
        other => Some(other),
    }
}

pub(super) fn can_record(game: &Running) -> bool {
    record_offer(game) == Some(MovieOffer::Ready)
}

/// Whether a movie can play on this game's media.
pub(super) fn can_play(game: &Running) -> bool {
    game.replays && !game.no_disc && !game.other_timeline() && restarts(game)
}

/// Whether the game's file alone gives the same game again.
fn restarts(game: &Running) -> bool {
    game.patched.is_none()
        && game.hosted.is_none()
        && !game.linked
        && game.xband.is_none()
        && !game.live_m92
        && game.pcb_path.is_none()
}

/// The disc beside the cartridge, to attach again. A failure is reported and
/// never answered by a start without it.
fn companion(game: &Running) -> Option<Attachment> {
    game.companion.clone().map(|disc| Attachment {
        explicit: true,
        ..disc
    })
}

/// Record a game that has just been started and did not run yet.
pub(super) fn record_power_on(game: &mut Running) -> io::Result<()> {
    let tag = game
        .core
        .send(Command::Movie(MovieCommand::RecordFromPowerOn {
            system: game.hardware_family.label().into(),
        }))?;
    game.pending.insert(tag, Pending::Movie);
    Ok(())
}

/// The name of the execution profile that recorded the movie of this game.
fn recorded_in(game: &Running) -> Option<String> {
    match game.movie_profile.as_deref()? {
        "exact" => Some(t!("execution-exact")),
        "play" => Some(t!("execution-play")),
        _ => None,
    }
}

fn recording(game: &Running) -> bool {
    game.core
        .runtime
        .status()
        .movie
        .is_some_and(|movie| matches!(movie.mode, MovieMode::Recording | MovieMode::Editing))
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn open_input_roll(&mut self) -> io::Result<()> {
        if let Some(bench) = self.bench_mut() {
            bench.observe_fields(true)?;
            self.bench_fields.open();
            return Ok(());
        }
        self.send_roll(MovieCommand::Roll(RollCommand::Open))
    }

    pub(super) fn send_roll(&mut self, command: MovieCommand) -> io::Result<()> {
        let Some(game) = &mut self.game else {
            return Ok(());
        };
        if game.other_timeline() {
            return Err(io::Error::other(t!("shell-notice-movie-not-here")));
        }
        if game.pending.values().any(|p| matches!(p, Pending::Movie)) {
            self.notify(t!("shell-roll-busy"), 2.);
            return Ok(());
        }
        let tag = game.core.send(Command::Movie(command))?;
        game.pending.insert(tag, Pending::Movie);
        Ok(())
    }

    /// Record from the present field on, or end the movie. A recording is
    /// written; after a playback the game goes on live.
    pub(super) fn toggle_movie(&mut self) -> io::Result<()> {
        let Some(game) = &mut self.game else {
            return Ok(());
        };
        // Two quick presses must not both read the same stale status.
        if game
            .pending
            .values()
            .any(|pending| matches!(pending, Pending::Movie))
        {
            return Ok(());
        }
        let command = if game.core.runtime.status().movie.is_some() {
            MovieCommand::Stop
        } else if can_record(game) {
            MovieCommand::RecordFromHere {
                system: game.hardware_family.label().into(),
            }
        } else {
            return Ok(());
        };
        let tag = game.core.send(Command::Movie(command))?;
        game.pending.insert(tag, Pending::Movie);
        Ok(())
    }

    /// Start the running game again and record it from its power-on.
    pub(super) fn record_movie_from_start(&mut self) -> io::Result<()> {
        let Some(game) = &self.game else {
            return Ok(());
        };
        // As in `toggle_movie`: a start or a stop may be on its way.
        let busy = game.core.runtime.status().movie.is_some()
            || (game.pending.values()).any(|pending| matches!(pending, Pending::Movie));
        if busy || start_offer(game) != Some(MovieOffer::Ready) {
            return Ok(());
        }
        let companion = companion(game);
        let mut staged = self.restage_for_movie(game)?;
        staged.record_from_start();
        self.start_with_movie(staged, companion)
    }

    pub(super) fn start_with_movie(
        &mut self,
        mut staged: Staged,
        companion: Option<Attachment>,
    ) -> io::Result<()> {
        self.begin_launch();
        self.load_trace = crate::load_trace::Trace::start();
        staged.trace = self.load_trace.clone();
        self.switch(staged, companion, None)
    }

    pub(super) fn save_movie(&mut self, movie: &BenchMovie) {
        match self.write_movie(movie) {
            Ok(path) => {
                let file = path.file_name().unwrap_or_default().to_string_lossy();
                self.notify(t!("shell-notice-movie-saved", file = file.as_ref()), 12.);
                self.copy_path = Some(path.display().to_string());
                self.screenshot_file = Some(path);
            }
            Err(error) => self.movie_lost(&error),
        }
    }

    fn write_movie(&self, movie: &BenchMovie) -> io::Result<PathBuf> {
        let bytes = movie
            .encode()
            .map_err(|defect| io::Error::other(format!("{defect:?}")))?;
        let folder = self
            .folders
            .path(DataFolder::Root, &self.config.settings)
            .join(FOLDER);
        let title = self
            .game
            .as_ref()
            .map_or("TopEmu", |game| game.title.as_str());
        let stamp = top_platform_sdl::screenshot_timestamp()?;
        crate::folders::save_stamped(&folder, title, &stamp, EXTENSION, &bytes)
    }

    pub(super) fn choose_movie(&mut self, window: &top_platform_sdl::Window) -> io::Result<()> {
        if self.movie_file.is_some() || !self.game.as_ref().is_some_and(can_play) {
            return Ok(());
        }
        let (send, receive) = std::sync::mpsc::channel();
        top_platform_sdl::choose_movie(window, move |choice| {
            let path = match choice {
                Ok(Some(path)) => path,
                other => {
                    let _ = send.send(other.map(|_| None));
                    return;
                }
            };
            // A thread that does not start drops the sender, which is reported.
            let _ = thread::Builder::new()
                .name("movie file".into())
                .spawn(move || {
                    let _ = send.send(read_movie(&path).map(Some));
                });
        })?;
        self.movie_file = Some(receive);
        Ok(())
    }

    pub(super) fn poll_movie_file(&mut self) -> bool {
        let Some(receive) = &self.movie_file else {
            return false;
        };
        let result = match receive.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err(io::ErrorKind::Interrupted.into()),
        };
        self.movie_file = None;
        let played = match result {
            Ok(Some(movie)) => self.play_movie(*movie),
            Ok(None) => Ok(()),
            Err(error) => Err(error),
        };
        if let Err(error) = played {
            self.report(t!("shell-notice-movie-refused", reason = error.to_string()));
        }
        true
    }

    /// Start the running game again as the machine of `movie`. If that is
    /// refused, the running game goes on.
    pub(super) fn play_movie(&mut self, movie: BenchMovie) -> io::Result<()> {
        let Some(game) = &self.game else {
            return Ok(());
        };
        // A patched image cannot be made again from the game's file alone.
        if game.patched.is_some() || game.other_timeline() {
            return Err(io::Error::other(t!("shell-notice-movie-not-here")));
        }
        let companion = companion(game);
        let mut staged = self.restage_for_movie(game)?;
        staged.set_movie(movie, &self.config.settings, &self.folders)?;
        self.start_with_movie(staged, companion)
    }

    /// Stage the running game again, from its file or its saved cabinet.
    fn restage_for_movie(&self, game: &Running) -> io::Result<Staged> {
        // No single file names a cabinet of several games.
        let Some(cabinet) = self.neogeo_cabinet_of(game) else {
            let mut staged = self.restage_file(game).map_err(io::Error::other)?;
            if game.companion.is_some() {
                staged.fit_attached_cd();
            }
            return Ok(staged);
        };
        stage_cabinet(&self.config.settings, &self.folders, &cabinet)
            .map_err(|refusal| io::Error::other(refusal.problem.message_in(self.bridge.locale())))
    }

    /// The saved Neo Geo cabinet that `game` runs. `None` for a game that does
    /// not start again from what is saved, which [`Self::restage`] refuses.
    fn neogeo_cabinet_of(&self, game: &Running) -> Option<SavedCabinet> {
        if game.hardware_family != top_content::Family::NeoGeo || !restarts(game) {
            return None;
        }
        load_cabinets(&self.neogeo_store_dir())
            .into_iter()
            .find(|cabinet| content_key::neogeo_cabinet(&cabinet.id) == game.key)
    }

    /// The playback paused the game.
    pub(super) fn movie_event(&mut self, event: MovieEvent) {
        let title = t!("shell-notice-movie-stopped");
        match event {
            MovieEvent::Ended(outcome) => {
                let said = match outcome {
                    Outcome::Reproduced => t!("shell-notice-movie-reproduced"),
                    Outcome::Diverged { turn } => {
                        t!("shell-notice-movie-ended-diverged", turn = turn)
                    }
                    Outcome::Unchecked => t!("shell-notice-movie-ended-unchecked"),
                };
                self.notify(format!("{said} {}", t!("shell-notice-movie-go-on")), 12.);
            }
            MovieEvent::Diverged(divergence) => {
                let matched = divergence.last_match.map_or_else(
                    || t!("shell-notice-movie-never-matched"),
                    |at| t!("shell-notice-movie-last-match", turn = at.turns),
                );
                let mut lines = vec![
                    t!("shell-notice-movie-diverged", turn = divergence.at.turns),
                    matched,
                ];
                let profile = self.game.as_ref().and_then(recorded_in);
                lines.extend(profile.map(|it| t!("shell-notice-movie-profile", profile = it)));
                lines.push(t!("shell-notice-movie-diverged-go-on"));
                self.dialog = Some(Dialog::plain(&title, lines));
            }
            MovieEvent::Refused { turn, error } => {
                self.dialog = Some(Dialog::plain(
                    &title,
                    vec![
                        t!(
                            "shell-notice-movie-event-refused",
                            turn = turn,
                            error = format!("{error:?}")
                        ),
                        t!("shell-notice-movie-go-on"),
                    ],
                ));
            }
        }
        if let Some(game) = &mut self.game {
            game.refresh = true;
        }
    }

    /// The game is about to stop: end its recording and write it. The runtime
    /// drops a recording that is still active when it shuts down.
    pub(super) fn finish_movie(&mut self) {
        // A start or a stop may still be on its way, so the status alone does
        // not tell whether there is a recording.
        let asked = self.game.as_ref().is_some_and(|game| {
            recording(game)
                || game
                    .pending
                    .values()
                    .any(|pending| matches!(pending, Pending::Movie))
        });
        if !asked {
            return;
        }
        let Some(game) = &mut self.game else { return };
        let tag = match game.core.send(Command::Movie(MovieCommand::Stop)) {
            Ok(tag) => tag,
            Err(error) => return self.movie_lost(&error),
        };
        game.pending.insert(tag, Pending::MovieAtClose);
        #[cfg(test)]
        let limit = self.patience;
        #[cfg(not(test))]
        let limit = Some(PATIENCE);
        let since = Instant::now();
        while limit.is_none_or(|patience| since.elapsed() < patience) {
            let Some(game) = &self.game else { return };
            match game.core.runtime.events().try_recv() {
                // Replies to earlier commands, such as a slot save, count too.
                Ok(event @ Event::Command { .. }) => {
                    let last = matches!(&event, Event::Command { tag: of, .. } if *of == tag);
                    self.event(event);
                    if last {
                        return;
                    }
                }
                // The game is over: its other events have no reader.
                Ok(_) => {}
                Err(TryRecvError::Empty) => thread::sleep(Duration::from_millis(1)),
                Err(TryRecvError::Disconnected) => {
                    return self.movie_lost(&io::ErrorKind::BrokenPipe.into());
                }
            }
        }
        self.movie_lost(&io::ErrorKind::TimedOut.into());
    }

    /// Clear the panels after finishing the movie, since draining pending
    /// replies can deliver one last page of the roll.
    pub(super) fn reset_movie_ui(&mut self) {
        self.input_roll.close();
        self.bench_fields = top_ui::input_roll::Fields::default();
        self.movie_file = None;
    }

    fn movie_lost(&mut self, error: &io::Error) {
        self.report(t!(
            "shell-notice-movie-not-saved",
            error = error.to_string()
        ));
    }
}

pub(super) fn roll_action(action: top_ui::input_roll::Action) -> MovieCommand {
    use top_runtime::movie::{Fill, PadColumn, RollEdit, SeatIndex};
    use top_ui::input_roll::Action;
    let edit = match action {
        Action::Close => return MovieCommand::Stop,
        Action::Page(turn) => return MovieCommand::Roll(RollCommand::Page(turn)),
        Action::Seek(turn) => return MovieCommand::Roll(RollCommand::Seek(turn)),
        Action::Paint {
            turns,
            pad,
            mask,
            pressed,
        } => RollEdit::Paint {
            turns,
            pad: PadColumn {
                seat: SeatIndex(pad.seat),
                port: pad.port,
            },
            mask,
            pressed,
        },
        Action::Insert { at, count, hold } => RollEdit::Insert {
            at,
            count,
            fill: if hold { Fill::Hold } else { Fill::Blank },
        },
        Action::Delete(turns) => RollEdit::Delete { turns },
        Action::Marker(turn, label) => RollEdit::Marker { turn, label },
        Action::Sample { turn, index, kind } => RollEdit::Sample { turn, index, kind },
    };
    MovieCommand::Roll(RollCommand::Edit(edit))
}

pub(super) fn roll_page(page: top_runtime::movie::RollPage) -> top_ui::input_roll::Page {
    use top_ui::input_roll::{Column, Pad, Page, Row, Sample};
    Page {
        turns: page.turns,
        focus: page.focus,
        current: page.current,
        rerecords: page.rerecords,
        columns: page
            .pads
            .into_iter()
            .map(|pad| Column {
                pad: Pad {
                    seat: pad.column.seat.0,
                    port: pad.column.port,
                },
                buttons: pad.buttons,
            })
            .collect(),
        rows: page
            .rows
            .into_iter()
            .map(|row| Row {
                turn: row.turn,
                pads: row.pads.into_iter().map(|cell| cell.buttons).collect(),
                others: row.others,
            })
            .collect(),
        samples: page
            .samples
            .into_iter()
            .map(|sample| Sample {
                turn: sample.turn,
                index: sample.index,
                kind: sample.kind,
            })
            .collect(),
        markers: page
            .markers
            .into_iter()
            .map(|m| (m.turn, m.label))
            .collect(),
        keyframes: page.keyframes,
    }
}

pub(super) fn read_movie(path: &Path) -> io::Result<Box<BenchMovie>> {
    let bytes = top_runtime::movie::read_file(path)?;
    BenchMovie::decode(&bytes).map(Box::new).map_err(|error| {
        io::Error::other(t!(
            "shell-notice-movie-unreadable",
            error = format!("{error:?}")
        ))
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn a_file_that_is_no_movie_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.topmovie");
        assert_eq!(
            read_movie(&path).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        fs::write(&path, b"no movie").unwrap();
        assert!(read_movie(&path).is_err());
    }
}
