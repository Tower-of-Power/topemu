// SPDX-License-Identifier: MPL-2.0
//! Recorded play sessions: record a session, inspect a movie, open it as a
//! session, play it to a field and go on live (ADR-0042).
//!
//! A movie is an ordinary session whose input comes from the recording. Every
//! tool that reads works at any stop. The host drives the playback and says
//! where it stands in a [`MoviePlayback`].

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::{
    MovieDivergence, MovieMark, MovieMode, MovieOutcome, MoviePlayback, MovieRequest, Result,
    Server, ToolError,
    args::Args,
    inspect::write_file,
    io_tools,
    server::{Backend, Output, Session},
};

const NO_MOVIE: &str =
    "This session has no movie. Open one with movie.open, or record one with movie.record.";
const RECORDS: &str = "This session records a movie. Call movie.stop with `path` to save it first.";

fn mark_json(mark: &MovieMark) -> Value {
    json!({
        "masterClock": mark.edge,
        "state": format!("{:016x}", mark.state),
        "video": mark.output.map(|(video, _)| format!("{video:016x}")),
        "audio": mark.output.map(|(_, audio)| format!("{audio:016x}")),
    })
}

fn divergence_json(divergence: &MovieDivergence) -> Value {
    json!({
        "field": divergence.field,
        "machine": divergence.machine,
        "expected": divergence.expected.as_ref().map(mark_json),
        "found": divergence.found.as_ref().map(mark_json),
    })
}

pub(crate) fn playback_json(movie: &MoviePlayback) -> Value {
    json!({
        "mode": match movie.mode {
            MovieMode::Playing => "playing",
            MovieMode::Ended => "ended",
            MovieMode::Live => "live",
            MovieMode::Recording => "recording",
        },
        "field": movie.field,
        "endField": movie.end,
        "recordedProfile": movie.recorded_profile,
        "lastMatch": movie.last_match,
        "divergence": movie.divergence.as_ref().map(divergence_json),
        "outcome": movie.outcome.map(|outcome| match outcome {
            MovieOutcome::Reproduced => "reproduced",
            MovieOutcome::Diverged => "diverged",
            MovieOutcome::Unchecked => "unchecked",
        }),
        "refused": movie.refused,
    })
}

/// Why the playback gave the machine back before the next field.
fn pause_text(movie: &MoviePlayback) -> String {
    if let Some(refused) = &movie.refused {
        return format!(
            "The machine refused an input of the movie at field {}: {refused}. The session is live from here.",
            movie.field
        );
    }
    if movie.mode == MovieMode::Playing
        && let Some(divergence) = &movie.divergence
    {
        let last = movie.last_match.map_or_else(
            || "No anchor matched".into(),
            |field| format!("The last anchor that matched is at field {field}"),
        );
        let recorded = movie
            .recorded_profile
            .as_ref()
            .map_or_else(String::new, |profile| {
                format!(" The movie was recorded in the profile {profile}.")
            });
        return format!(
            "The machine is not where the movie was at field {}. {last}.{recorded} Playing on is possible, but nothing more is compared.",
            divergence.field
        );
    }
    let end = match movie.outcome {
        Some(MovieOutcome::Reproduced) => "every anchor matched",
        Some(MovieOutcome::Diverged) => "it diverged on the way",
        _ => "not enough anchors confirm it",
    };
    format!("The movie ended: {end}. The next run goes on live.")
}

impl Session {
    /// The stop that a playback made by itself, as a run reports it.
    pub(crate) fn movie_halt(&self) -> Option<Value> {
        let movie = self.machine.movie()?;
        Some(json!({
            "hit": true,
            "handle": null,
            "reason": pause_text(&movie),
            "frame": self.frame,
            "masterClock": self.machine.cut().edge,
            "movie": playback_json(&movie),
        }))
    }

    fn playback(&self) -> Result<MoviePlayback> {
        self.machine.movie().ok_or_else(|| ToolError::new(NO_MOVIE))
    }
}

pub(crate) fn inspect(server: &mut Server, args: &Args) -> Result<Output> {
    let path = PathBuf::from(args.text("path").unwrap_or_default());
    server.opener.inspect_movie(&path).map(Into::into)
}

pub(crate) fn open(server: &mut Server, args: &Args) -> Result<Output> {
    let media = args
        .any("media")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(PathBuf::from)
        .collect();
    let request = MovieRequest {
        path: PathBuf::from(args.text("path").unwrap_or_default()),
        media,
        bios: args.text("bios").map(PathBuf::from),
        base_dir: args.text("base_dir").map(PathBuf::from),
    };
    let path = request.path.clone();
    io_tools::open_with(server, args, false, path, |server| {
        server.opener.open_movie(&request).map(Backend::Host)
    })
}

pub(crate) fn play(server: &mut Server, args: &Args) -> Result<Output> {
    let session = server.session()?;
    let movie = session.playback()?;
    if movie.mode == MovieMode::Recording {
        return Err(ToolError::new(RECORDS));
    }
    if movie.mode != MovieMode::Playing {
        return Err(ToolError(format!(
            "The movie is over at field {}. run.step_frames goes on live. Open the movie again to play it from the start.",
            movie.field
        )));
    }
    let target = match (args.int("to"), args.int("fields")) {
        (Some(_), Some(_)) => {
            return Err(ToolError::new("Give `to` or `fields`, not both."));
        }
        (Some(to), None) => to,
        (None, Some(fields)) => movie.field.saturating_add(fields),
        (None, None) => movie.end,
    };
    if target > movie.end {
        return Err(ToolError(format!(
            "The movie ends at field {}, before field {target}.",
            movie.end
        )));
    }
    if target < movie.field {
        return Err(ToolError(format!(
            "The movie is already at field {}. Go back with state.load, or open it again.",
            movie.field
        )));
    }
    // The last anchor is compared when the field after it is asked for. The
    // playback answers that with its end and runs nothing.
    let fields = target - movie.field + u64::from(target == movie.end);
    let start = session.frame;
    let outcome = session.run(fields, None)?;
    let now = session.playback()?;
    let mut value = json!({
        "frames": outcome.frames,
        "startFrame": start,
        "targetField": target,
        "reached": now.field >= target,
        "breakpoint_hit": outcome.halt,
        "status": session.status(),
    });
    if outcome.log_limit {
        value["stopped_early"] =
            "The run stopped after too many logged hits. Narrow the watched range, or call again to continue."
                .into();
    }
    Ok(value.into())
}

pub(crate) fn status(server: &mut Server, _: &Args) -> Result<Output> {
    let session = server.session()?;
    let mut value = playback_json(&session.playback()?);
    value["session"] = session.handle.as_str().into();
    value["frame"] = session.frame.into();
    Ok(value.into())
}

pub(crate) fn record(server: &mut Server, args: &Args) -> Result<Output> {
    let from_power_on = match args.text("from") {
        None | Some("here") => false,
        Some("power_on") => true,
        Some(other) => {
            return Err(ToolError(format!(
                "`from` is here or power_on, not {other}."
            )));
        }
    };
    let session = server.session()?;
    match session.machine.movie().map(|movie| movie.mode) {
        Some(MovieMode::Recording) => return Err(ToolError::new(RECORDS)),
        Some(MovieMode::Playing | MovieMode::Ended) => {
            return Err(ToolError::new(
                "This session plays a movie. Call movie.stop first.",
            ));
        }
        Some(MovieMode::Live) | None => {}
    }
    session.machine.record_movie(from_power_on)?;
    Ok(session.status().into())
}

/// A place for a file, looked at before the recording ends, because the movie
/// is lost if it cannot be written.
fn check_target(path: &str) -> Result<()> {
    let path = Path::new(path);
    let folder = path.parent().filter(|at| !at.as_os_str().is_empty());
    if path.is_dir() || folder.is_some_and(|folder| !folder.is_dir()) {
        return Err(ToolError(format!(
            "A file cannot be written at {}. The recording goes on.",
            path.display()
        )));
    }
    Ok(())
}

pub(crate) fn stop(server: &mut Server, args: &Args) -> Result<Output> {
    let path = args.text("path");
    let session = server.session()?;
    let mode = session.playback()?.mode;
    if mode != MovieMode::Recording {
        if path.is_some() {
            return Err(ToolError::new(
                "This session records no movie, so there is none to save at `path`.",
            ));
        }
        if mode != MovieMode::Live {
            session.machine.stop_movie()?;
        }
        return Ok(session.status().into());
    }
    let path = path.ok_or_else(|| {
        ToolError::new("Give `path`, the .topmovie file to write. The recording goes on.")
    })?;
    check_target(path)?;
    let bytes = session.machine.finish_recording()?;
    write_file(path, &bytes)?;
    let mut value = session.status();
    value["saved"] = json!({"path": path, "bytes": bytes.len()});
    Ok(value.into())
}
