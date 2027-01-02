// SPDX-License-Identifier: MPL-2.0
//! Movies as MCP sessions. [`replay`] builds the machine of any family from
//! the files, and the runtime plays the movie on it.

use std::path::Path;

use top_gfx::reference::Reference;
use top_mcp::{
    Machine, MachineInfo, MovieDivergence, MovieMark, MovieMode, MovieOutcome, MoviePlayback,
    MovieRequest, Result, ToolError,
};
use top_runtime::{
    Command, PlaybackConfig, Reply, RuntimeOptions,
    launch::replay::{self, ReplayFiles},
    movie::{
        BenchMovie, Mark, MovieCommand, MovieEvent, MovieMode as RuntimeMode, MovieStatus, Outcome,
        read_file, recorded_profile,
    },
};

use super::{Host, Session, make_pcm_tap};
use crate::{GameRuntime, folders::Folders, presenter::Presenter};

/// The playback as the last command left it. The runtime forgets a movie when
/// the session goes live, and this keeps its result.
pub(super) struct Playback {
    start: u64,
    report: MoviePlayback,
    pause: bool,
}

impl Playback {
    fn new(movie: &BenchMovie) -> Self {
        let start = movie.start.turns();
        Self {
            start,
            report: MoviePlayback {
                field: start,
                end: movie.end,
                recorded_profile: recorded_profile(movie).map(str::to_owned),
                ..MoviePlayback::default()
            },
            pause: false,
        }
    }

    /// A recording that has just started. `start` is the field of the session.
    fn recording(start: u64) -> Self {
        Self {
            start,
            report: MoviePlayback {
                mode: MovieMode::Recording,
                ..MoviePlayback::default()
            },
            pause: false,
        }
    }

    /// The field of the movie at the start of the session.
    pub(super) fn start(&self) -> u64 {
        self.start
    }

    pub(super) fn report(&self) -> MoviePlayback {
        self.report.clone()
    }

    pub(super) fn take_pause(&mut self) -> bool {
        std::mem::take(&mut self.pause)
    }

    /// The playback paused the machine before the next field.
    pub(super) fn paused(&mut self, event: MovieEvent) {
        self.pause = true;
        match event {
            MovieEvent::Ended(outcome) => self.report.outcome = Some(told(outcome)),
            MovieEvent::Diverged(found) => {
                let mark = |mark: Mark| MovieMark {
                    edge: mark.edge,
                    state: mark.state,
                    output: mark.output.map(|output| (output.video, output.audio)),
                };
                self.report.divergence = Some(MovieDivergence {
                    field: found.at.turns,
                    machine: usize::from(found.seat.0),
                    expected: found.expected.map(mark),
                    found: found.actual.map(mark),
                });
            }
            MovieEvent::Refused { turn, error } => {
                self.report.field = turn;
                self.report.refused = Some(format!("{error:?}"));
            }
        }
    }

    /// Take over what the runtime says after a command.
    pub(super) fn follow(&mut self, status: Option<MovieStatus>) {
        let Some(status) = status else {
            self.report.mode = MovieMode::Live;
            return;
        };
        self.report.mode = match status.mode {
            RuntimeMode::Ended => MovieMode::Ended,
            RuntimeMode::Recording => MovieMode::Recording,
            RuntimeMode::Playing | RuntimeMode::Editing => MovieMode::Playing,
        };
        if status.mode == RuntimeMode::Recording {
            self.report.end = status.end;
        }
        self.report.field = status.turn;
        self.report.last_match = status.last_match;
        self.report.outcome = status.outcome.map(told);
    }
}

fn told(outcome: Outcome) -> MovieOutcome {
    match outcome {
        Outcome::Reproduced => MovieOutcome::Reproduced,
        Outcome::Diverged { .. } => MovieOutcome::Diverged,
        Outcome::Unchecked => MovieOutcome::Unchecked,
    }
}

fn read(path: &Path) -> Result<BenchMovie> {
    let bytes = read_file(path)
        .map_err(|error| ToolError(format!("Could not read {}: {error}", path.display())))?;
    BenchMovie::decode(&bytes).map_err(|error| {
        ToolError(format!(
            "{} is not a readable movie: {error:?}",
            path.display()
        ))
    })
}

pub(super) fn inspect(path: &Path) -> Result<serde_json::Value> {
    let movie = read(path)?;
    serde_json::to_value(replay::inspect(&movie)).map_err(|error| ToolError(error.to_string()))
}

impl Host {
    pub(super) fn start_movie(&self, request: &MovieRequest) -> Result<Box<dyn Machine>> {
        let movie = read(&request.path)?;
        let scratch = tempfile::tempdir()?;
        let saves = request.base_dir.clone().map(|root| {
            Folders::legacy(root).path(top_ui::settings::DataFolder::Saves, &self.config)
        });
        let machine = replay::open(
            &movie,
            ReplayFiles {
                media: &request.media,
                firmware: &self.bios_folder(request.bios.as_deref())?,
                staging: scratch.path(),
                saves: saves.as_deref(),
            },
        )
        .map_err(|error| ToolError(format!("The movie does not open: {error}.")))?;
        let (pcm_buf, pcm_tap) = make_pcm_tap();
        let runtime = machine.spawn(RuntimeOptions {
            pcm_tap: Some(pcm_tap),
            playback: PlaybackConfig {
                rewind_enabled: Some(false),
                ..PlaybackConfig::default()
            },
            ..RuntimeOptions::default()
        })?;
        let mut session = Session {
            changer: false,
            cabinet: 0,
            info: info(&movie),
            xegs_initial_fields: None,
            composite: replay::inspect(&movie).core() == Some("32x"),
            game: GameRuntime::new(runtime),
            presenter: Presenter::new(Reference::default()),
            last_composed: None,
            pcm_buf,
            movie: Some(Playback::new(&movie)),
            _scratch: Some(scratch),
        };
        session.command(Command::Movie(MovieCommand::Play {
            movie: Box::new(movie),
            unchecked: false,
        }))?;
        Ok(Box::new(session))
    }
}

impl Session {
    /// Record from here or from power-on, as the desktop does.
    pub(super) fn record(&mut self, from_power_on: bool) -> Result<()> {
        if self.game.hosted_snapshot.is_some() {
            return Err(ToolError::new("Movies of a libretro core are unavailable."));
        }
        let system = self.info.system.clone();
        self.command(Command::Movie(if from_power_on {
            MovieCommand::RecordFromPowerOn { system }
        } else {
            MovieCommand::RecordFromHere { system }
        }))?;
        let start = self.movie.as_ref().map_or(0, Playback::start);
        let mut movie = Playback::recording(start);
        movie.follow(self.game.runtime.status().movie);
        self.movie = Some(movie);
        Ok(())
    }

    /// End the recording and give its file.
    pub(super) fn finish_record(&mut self) -> Result<Vec<u8>> {
        let (reply, _) = self.command(Command::Movie(MovieCommand::Stop))?;
        let Reply::Movie(movie) = reply else {
            return Err(ToolError::new("This session records no movie."));
        };
        movie
            .encode()
            .map_err(|error| ToolError(format!("The movie cannot be saved: {error:?}.")))
    }
}

/// The system and the game, by the names that the movie holds.
fn info(movie: &BenchMovie) -> MachineInfo {
    let report = replay::inspect(movie);
    let (system, game) = report.title().unwrap_or_default();
    MachineInfo {
        system: system.into(),
        game: game.into(),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::path::PathBuf;

    use serde_json::{Value, json};
    use sha2::{Digest as _, Sha256};
    use top_content::Source;
    use top_mcp::Server;

    use super::*;
    use crate::{headless_movie::record, load_error::tests::synthetic_cartridge};

    const FIELDS: u32 = 5;

    /// A cartridge that counts in a register and keeps the count in work RAM.
    fn cartridge() -> Vec<u8> {
        let mut cart = synthetic_cartridge();
        cart[0x200..0x20a].copy_from_slice(&[
            0x52, 0x80, // ADDQ.L #1,D0
            0x23, 0xc0, 0x00, 0xff, 0x00, 0x00, // MOVE.L D0,$FF0000
            0x60, 0xf6, // BRA.S $200
        ]);
        cart
    }

    pub(in crate::mcp) fn call(
        server: &mut Server,
        tool: &str,
        arguments: &Value,
    ) -> std::result::Result<Value, String> {
        let request = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": tool, "arguments": arguments},
        });
        let mut reply = Vec::new();
        top_mcp::serve(server, request.to_string().as_bytes(), &mut reply).unwrap();
        let reply: Value = serde_json::from_slice(&reply).unwrap();
        let text = reply["result"]["content"][0]["text"].as_str().unwrap();
        let value: Value = serde_json::from_str(text).unwrap();
        if reply["result"]["isError"] == true {
            return Err(value["error"].as_str().unwrap().into());
        }
        Ok(value)
    }

    struct Files {
        _folder: tempfile::TempDir,
        game: PathBuf,
        movie: PathBuf,
        recorded: BenchMovie,
    }

    fn files() -> Files {
        let folder = tempfile::tempdir().unwrap();
        let game = folder.path().join("game.md");
        let movie = folder.path().join("bug.topmovie");
        let bytes = cartridge();
        std::fs::write(&game, &bytes).unwrap();
        let recorded = record(&Source::file(&game), &bytes, FIELDS).unwrap();
        std::fs::write(&movie, recorded.encode().unwrap()).unwrap();
        Files {
            _folder: folder,
            game,
            movie,
            recorded,
        }
    }

    fn open(files: &Files) -> Server {
        let mut server = super::super::server(&[]).unwrap();
        let opened = call(
            &mut server,
            "movie.open",
            &json!({"path": files.movie, "media": [files.game]}),
        )
        .unwrap();
        assert_eq!(opened["movie"]["mode"], "playing");
        assert_eq!(opened["movie"]["field"], 0);
        assert_eq!(opened["movie"]["endField"], FIELDS);
        server
    }

    #[test]
    fn a_recording_opens_plays_to_a_breakpoint_and_goes_on_live() {
        let files = files();
        let mut server = super::super::server(&[]).unwrap();
        let report = call(&mut server, "movie.inspect", &json!({"path": files.movie})).unwrap();
        assert_eq!(report["fields"], FIELDS);
        assert_eq!(report["replay"]["supported"], true);
        assert_eq!(report["replay"]["mediaFiles"].as_array().unwrap().len(), 1);

        let mut server = open(&files);
        let played = call(&mut server, "movie.play", &json!({"to": 2})).unwrap();
        assert_eq!(
            (&played["reached"], &played["frames"]),
            (&true.into(), &2.into())
        );
        assert_eq!(played["breakpoint_hit"], Value::Null);
        assert_eq!(played["status"]["movie"]["lastMatch"], 0);

        let point = call(
            &mut server,
            "breakpoint.create",
            &json!({"address": "0x202"}),
        )
        .unwrap();
        let played = call(&mut server, "movie.play", &json!({})).unwrap();
        assert_eq!(played["breakpoint_hit"]["handle"], point["handle"]);
        assert_eq!(played["reached"], false);
        // It stands inside the third field.
        assert_eq!(played["status"]["movie"]["field"], 2);
        call(&mut server, "cpu.registers", &json!({})).unwrap();
        call(&mut server, "video.screenshot", &json!({})).unwrap();
        let read = json!({"address": "0xff0000", "length": 4});
        let counted = call(&mut server, "memory.read", &read).unwrap();
        assert_ne!(counted["bytes"], json!([0, 0, 0, 0]), "{counted}");
        let write = json!({"address": "0xff0000", "bytes": [1]});
        let refused = call(&mut server, "memory.write", &write).unwrap_err();
        assert!(refused.contains("movie.stop"), "{refused}");

        call(
            &mut server,
            "breakpoint.delete",
            &json!({"handle": point["handle"]}),
        )
        .unwrap();
        let played = call(&mut server, "movie.play", &json!({})).unwrap();
        assert_eq!(played["reached"], true);
        let status = &played["status"]["movie"];
        assert_eq!(status["mode"], "ended");
        assert_eq!(status["outcome"], "reproduced", "{status}");
        assert_eq!(status["lastMatch"], FIELDS);

        let live = call(&mut server, "run.step_frames", &json!({"frames": 2})).unwrap();
        assert_eq!(live["frames"], 2);
        let status = call(&mut server, "movie.status", &json!({})).unwrap();
        assert_eq!(status["mode"], "live");
        assert_eq!(status["outcome"], "reproduced");
        call(&mut server, "memory.write", &write).unwrap();
    }

    #[test]
    fn a_session_leaves_the_movie_when_asked() {
        let mut server = open(&files());
        call(&mut server, "movie.play", &json!({"fields": 1})).unwrap();
        // A state keeps its place in the movie.
        call(&mut server, "state.save", &json!({"slot": "a"})).unwrap();
        call(&mut server, "movie.play", &json!({"fields": 2})).unwrap();
        let loaded = call(&mut server, "state.load", &json!({"slot": "a"})).unwrap();
        assert_eq!(
            (&loaded["movie"]["mode"], &loaded["movie"]["field"]),
            (&"playing".into(), &1.into())
        );
        call(&mut server, "movie.stop", &json!({})).unwrap();
        let status = call(&mut server, "movie.status", &json!({})).unwrap();
        assert_eq!(
            (&status["mode"], &status["field"]),
            (&"live".into(), &1.into())
        );
        call(&mut server, "input.set", &json!({"buttons": ["start"]})).unwrap();
        let live = call(&mut server, "run.step_frames", &json!({"frames": 9})).unwrap();
        assert_eq!(live["frames"], 9);
    }

    /// Calls that would change the machine, as an agent would send them.
    fn changing_calls() -> [(&'static str, Value); 10] {
        [
            ("input.set", json!({"buttons": ["start"]})),
            ("input.tap", json!({"buttons": ["start"]})),
            ("session.reset", json!({})),
            ("run.step_frames", json!({"frames": 2, "reset": true})),
            ("input.key", json!({"key": "1"})),
            ("input.console", json!({"action": "reset"})),
            ("session.set_option", json!({"key": "a", "value": "b"})),
            ("media.tray", json!({})),
            ("media.insert", json!({"index": 0})),
            ("memory.write", json!({"address": "0xff0000", "bytes": [1]})),
        ]
    }

    #[test]
    fn input_and_resets_are_refused_until_the_movie_is_left() {
        let files = files();
        let state = files.movie.with_extension("state");
        let seen = |server: &mut Server| {
            call(server, "state.save", &json!({"path": state})).unwrap();
            let status = call(server, "run.status", &json!({})).unwrap();
            (status, std::fs::read(&state).unwrap())
        };
        let mut server = open(&files);
        call(&mut server, "movie.play", &json!({"to": 2})).unwrap();
        let before = seen(&mut server);
        for (tool, arguments) in changing_calls() {
            let refused = call(&mut server, tool, &arguments).unwrap_err();
            assert!(refused.contains("movie.stop"), "{tool}: {refused}");
            assert!(seen(&mut server) == before, "{tool} changed the session");
        }
        let played = call(&mut server, "movie.play", &json!({})).unwrap();
        let status = &played["status"]["movie"];
        assert_eq!(status["outcome"], "reproduced", "{status}");

        let mut server = open(&files);
        call(&mut server, "movie.play", &json!({"to": 2})).unwrap();
        call(&mut server, "movie.stop", &json!({})).unwrap();
        // A Mega Drive takes no power-on reset while it runs, in any session.
        for (tool, arguments) in [
            ("input.set", json!({"buttons": ["start"]})),
            ("input.tap", json!({"buttons": ["start"]})),
            ("session.reset", json!({"kind": "soft"})),
        ] {
            call(&mut server, tool, &arguments).unwrap_or_else(|error| panic!("{tool}: {error}"));
        }
    }

    #[test]
    fn a_refused_command_after_the_end_leaves_the_movie_too() {
        let files = files();
        let mut server = open(&files);
        call(&mut server, "movie.play", &json!({})).unwrap();
        let state = files.movie.with_extension("state");
        std::fs::write(&state, b"not a state").unwrap();
        call(&mut server, "state.load", &json!({"path": state})).unwrap_err();
        let status = call(&mut server, "movie.status", &json!({})).unwrap();
        assert_eq!(status["mode"], "live");
        call(&mut server, "movie.stop", &json!({})).unwrap();
    }

    #[test]
    fn the_first_anchor_that_differs_is_reported_and_playing_goes_on() {
        let mut files = files();
        let mark = files.recorded.anchors.last_mut().unwrap().seats[0]
            .as_mut()
            .unwrap();
        let recorded = mark.state;
        mark.state ^= 1;
        let forged = mark.state;
        std::fs::write(&files.movie, files.recorded.encode().unwrap()).unwrap();

        let mut server = open(&files);
        let played = call(&mut server, "movie.play", &json!({})).unwrap();
        assert_eq!(played["breakpoint_hit"]["handle"], Value::Null);
        let status = &played["status"]["movie"];
        assert_eq!(status["lastMatch"], 0);
        assert_eq!(status["outcome"], "diverged");
        let divergence = &status["divergence"];
        assert_eq!(divergence["field"], FIELDS);
        assert_eq!(divergence["expected"]["state"], format!("{forged:016x}"));
        assert_eq!(divergence["found"]["state"], format!("{recorded:016x}"));
        let played = call(&mut server, "movie.play", &json!({})).unwrap();
        assert_eq!(played["status"]["movie"]["mode"], "ended");
        assert_eq!(played["status"]["movie"]["divergence"], *divergence);
    }

    #[test]
    fn a_movie_with_another_cartridge_names_both_digests() {
        let files = files();
        let mut other = cartridge();
        other[0x7000] = 1;
        std::fs::write(&files.game, &other).unwrap();
        let mut server = super::super::server(&[]).unwrap();
        let refused = call(
            &mut server,
            "movie.open",
            &json!({"path": files.movie, "media": [files.game]}),
        )
        .unwrap_err();
        let report = call(&mut server, "movie.inspect", &json!({"path": files.movie})).unwrap();
        let expected = report["replay"]["mediaFiles"][0]["digest"]
            .as_str()
            .unwrap();
        assert!(refused.contains(expected), "{refused}");
        assert!(refused.contains("game.md"), "{refused}");
    }
    fn digests(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut files: Vec<_> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .map(|path| {
                let bytes = std::fs::read(&path).unwrap();
                (path, Sha256::digest(bytes).to_vec())
            })
            .collect();
        files.sort_unstable();
        files
    }

    #[test]
    fn a_session_records_from_power_on_or_from_here_and_the_file_plays() {
        let files = files();
        let mut server = super::super::server(&[]).unwrap();
        for from in ["power_on", "here"] {
            call(
                &mut server,
                "session.load_rom",
                &json!({"path": files.game}),
            )
            .unwrap();
            let step = json!({"frames": 3});
            if from == "here" {
                call(&mut server, "run.step_frames", &step).unwrap();
                let refused = call(&mut server, "movie.record", &json!({"from": "power_on"}));
                let refused = refused.unwrap_err();
                assert!(refused.contains("already run"), "{refused}");
            }
            let started = call(&mut server, "movie.record", &json!({"from": from})).unwrap();
            assert_eq!(started["movie"]["mode"], "recording");
            call(
                &mut server,
                "input.tap",
                &json!({"buttons": ["start"], "hold_frames": 1}),
            )
            .unwrap();
            call(&mut server, "run.step_frames", &step).unwrap();
            let path = files.movie.with_file_name(format!("{from}.topmovie"));
            let saved = call(&mut server, "movie.stop", &json!({"path": path})).unwrap();
            assert_eq!(saved["movie"]["mode"], "live");
            call(&mut server, "run.step_frames", &step).unwrap();

            let report = call(&mut server, "movie.inspect", &json!({"path": path})).unwrap();
            let power_on = report["start"]["kind"] == "powerOn";
            assert_eq!(power_on, from == "power_on", "{report}");
            let opened = call(
                &mut server,
                "movie.open",
                &json!({"path": path, "media": [files.game]}),
            )
            .unwrap();
            assert_eq!(opened["movie"]["recordedProfile"], "exact");
            let played = call(&mut server, "movie.play", &json!({})).unwrap();
            let status = &played["status"]["movie"];
            assert_eq!(status["outcome"], "reproduced", "{from}: {status}");
            assert_eq!(status["lastMatch"], status["endField"]);
        }
    }

    /// The saves are the player's: a recording starts from them, and a replay
    /// has its own copy.
    #[test]
    fn an_arcade_replay_leaves_the_saves_of_the_player() {
        let folder = tempfile::tempdir().unwrap();
        let game = folder.path().join("board.arc");
        std::fs::write(&game, top_content::arcade::MARKER).unwrap();
        let base = folder.path().join("base");
        let movie = folder.path().join("board.topmovie");
        let mut server = super::super::server(&[]).unwrap();
        let load = json!({"path": game, "system": "arcade", "base_dir": base});
        let coin = json!({"action": "coin1"});
        let step = json!({"frames": 4});
        call(&mut server, "session.load_rom", &load).unwrap();
        call(&mut server, "input.console", &coin).unwrap();
        call(&mut server, "run.step_frames", &step).unwrap();
        call(&mut server, "session.close", &json!({})).unwrap();

        call(&mut server, "session.load_rom", &load).unwrap();
        call(&mut server, "movie.record", &json!({"from": "power_on"})).unwrap();
        call(&mut server, "input.console", &coin).unwrap();
        call(&mut server, "run.step_frames", &step).unwrap();
        call(&mut server, "movie.stop", &json!({"path": movie})).unwrap();
        call(&mut server, "session.close", &json!({})).unwrap();
        let saves = base.join("Saves");
        let before = digests(&saves);
        assert!(!before.is_empty());

        let open = json!({"path": movie, "media": [game], "base_dir": base});
        for fields in [2, 4] {
            call(&mut server, "movie.open", &open).unwrap();
            let played = call(&mut server, "movie.play", &json!({"to": fields})).unwrap();
            assert_eq!(played["reached"], true, "{played}");
            if fields == 4 {
                assert_eq!(played["status"]["movie"]["outcome"], "reproduced");
            }
            call(&mut server, "session.close", &json!({})).unwrap();
            assert_eq!(digests(&saves), before);
        }
    }
}
