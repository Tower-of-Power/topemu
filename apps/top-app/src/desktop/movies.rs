// SPDX-License-Identifier: MPL-2.0
//! Records a movie of the running game (ADR-0042 §2.10). A recording that
//! ends, also because the game closes, is written to the `Movies` folder
//! below the data folder, so no file chooser can lose it.
use std::{
    io,
    sync::mpsc::TryRecvError,
    thread,
    time::{Duration, Instant},
};
use top_i18n::t;
use top_runtime::{
    Command, Event,
    bench::BenchMovie,
    input,
    movie::{MovieCommand, MovieMode},
};
use top_ui::settings::DataFolder;

use super::{Desktop, Pending, Running, leaving::PATIENCE};

const FOLDER: &str = "Movies";
const EXTENSION: &str = "topmovie";

/// Whether the desktop offers to record this game. The machine itself still
/// decides, since what is plugged in may keep it from recording.
pub(super) fn can_record(game: &Running) -> bool {
    game.hosted.is_none()
        && game.cd.is_none()
        && !game.no_disc
        && game.hardware_family == top_content::Family::MegaDrive
}

fn recording(game: &Running) -> bool {
    game.core
        .runtime
        .status()
        .movie
        .is_some_and(|movie| movie.mode == MovieMode::Recording)
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    /// Record from the present field on, or end the recording and write it.
    pub(super) fn toggle_movie_recording(&mut self) -> io::Result<()> {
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
        let command = if recording(game) {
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

    pub(super) fn save_movie(&mut self, movie: &BenchMovie) {
        match self.write_movie(movie) {
            Ok(file) => self.notify(t!("shell-notice-movie-saved", file = file), 6.),
            Err(error) => self.movie_lost(&error),
        }
    }

    fn write_movie(&self, movie: &BenchMovie) -> io::Result<String> {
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
        let path = crate::folders::save_stamped(&folder, title, &stamp, EXTENSION, &bytes)?;
        Ok(path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned())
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
        let since = Instant::now();
        while since.elapsed() < PATIENCE {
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

    fn movie_lost(&mut self, error: &io::Error) {
        self.report(t!(
            "shell-notice-movie-not-saved",
            error = error.to_string()
        ));
    }
}
