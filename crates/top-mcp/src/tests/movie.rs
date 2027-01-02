// SPDX-License-Identifier: MPL-2.0
//! The movie tools against a made-up playback of six fields on the small
//! machine, with anchors at the fields 0, 4 and 6.
use std::collections::BTreeSet;

use super::*;
use crate::{
    MovieDivergence, MovieMark, MovieMode, MovieOutcome, MoviePlayback, MovieRequest, Picture,
};

const ANCHORS: [u64; 3] = [0, 4, 6];
const END: u64 = 6;

struct Film {
    fake: Fake,
    /// The anchor that does not match.
    forged: Option<u64>,
    playback: MoviePlayback,
    pause: bool,
    /// A game that was opened without a movie has one once it records.
    has_movie: bool,
}

impl Film {
    /// What the runtime does before a field of a movie.
    fn turn(&mut self) {
        let movie = &mut self.playback;
        if movie.divergence.is_none() && ANCHORS.contains(&movie.field) {
            if self.forged == Some(movie.field) {
                let mark = |state| MovieMark {
                    edge: movie.field,
                    state,
                    output: None,
                };
                movie.outcome = Some(MovieOutcome::Diverged);
                movie.divergence = Some(MovieDivergence {
                    field: movie.field,
                    machine: 0,
                    expected: Some(mark(0xab)),
                    found: Some(mark(0xcd)),
                });
                self.pause = true;
                return;
            }
            movie.last_match = Some(movie.field);
        }
        if movie.field == movie.end {
            movie.mode = MovieMode::Ended;
            movie.outcome.get_or_insert(MovieOutcome::Reproduced);
            self.pause = true;
        }
    }
}

impl Machine for Film {
    fn info(&self) -> MachineInfo {
        self.fake.info()
    }
    fn cut(&self) -> Time {
        self.fake.cut()
    }
    fn movie(&self) -> Option<MoviePlayback> {
        self.has_movie.then(|| self.playback.clone())
    }
    fn take_movie_pause(&mut self) -> bool {
        std::mem::take(&mut self.pause)
    }
    fn stop_movie(&mut self) -> Result<()> {
        self.playback.mode = MovieMode::Live;
        Ok(())
    }
    fn record_movie(&mut self, from_power_on: bool) -> Result<()> {
        if from_power_on && self.playback.field > 0 {
            return Err(ToolError::new("The machine has already run."));
        }
        self.has_movie = true;
        self.playback = MoviePlayback {
            mode: MovieMode::Recording,
            ..MoviePlayback::default()
        };
        Ok(())
    }
    fn finish_recording(&mut self) -> Result<Vec<u8>> {
        self.playback.mode = MovieMode::Live;
        Ok(format!("{} fields", self.playback.end).into())
    }
    fn run_field(&mut self) -> Result<Option<StopReason>> {
        match self.playback.mode {
            MovieMode::Playing => {
                self.turn();
                if self.pause {
                    return Ok(None);
                }
                self.playback.field += 1;
            }
            MovieMode::Ended => self.playback.mode = MovieMode::Live,
            MovieMode::Recording => {
                self.playback.field += 1;
                self.playback.end = self.playback.field;
            }
            MovieMode::Live => self.playback.field += u64::from(!self.has_movie),
        }
        self.fake.run_field()
    }
    fn input(&mut self, event: HostEvent) -> Result<()> {
        assert_ne!(
            self.playback.mode,
            MovieMode::Playing,
            "input reached the machine of a playing movie: {event:?}"
        );
        self.fake.input(event)
    }
    fn probe(&mut self, operation: ProbeOperation) -> Result<()> {
        self.fake.probe(operation)
    }
    fn picture(&mut self) -> Result<Picture> {
        self.fake.picture()
    }
    fn save_state(&mut self) -> Result<Vec<u8>> {
        self.fake.save_state()
    }
    fn load_state(&mut self, state: Vec<u8>) -> Result<()> {
        self.fake.load_state(state)
    }
}

struct Projector {
    forged: Option<u64>,
}

impl Opener for Projector {
    fn open(&mut self, _: &LoadRequest) -> Result<Box<dyn Machine>> {
        Ok(Box::new(Film {
            fake: Fake::new(),
            forged: None,
            playback: MoviePlayback {
                mode: MovieMode::Live,
                ..MoviePlayback::default()
            },
            pause: false,
            has_movie: false,
        }))
    }
    fn inspect_movie(&self, path: &std::path::Path) -> Result<Value> {
        Ok(json!({"read": path}))
    }
    fn open_movie(&mut self, request: &MovieRequest) -> Result<Box<dyn Machine>> {
        if request.media != [std::path::PathBuf::from("game.md")] {
            return Err(ToolError::new("The cartridge is another one."));
        }
        assert_eq!(request.bios.as_deref(), Some(std::path::Path::new("bios")));
        Ok(Box::new(Film {
            fake: Fake::new(),
            forged: self.forged,
            playback: MoviePlayback {
                end: END,
                recorded_profile: Some("play".into()),
                ..MoviePlayback::default()
            },
            pause: false,
            has_movie: true,
        }))
    }
}

fn film(forged: Option<u64>) -> Server {
    let mut server = Server::new(Box::new(Projector { forged }));
    let opened = call(
        &mut server,
        "movie.open",
        json!({"path": "bug.topmovie", "media": ["game.md"], "bios": "bios"}),
    )
    .unwrap();
    assert_eq!(opened["cpus"], json!(["m68k"]));
    assert_eq!(opened["movie"]["mode"], "playing");
    assert_eq!(opened["movie"]["endField"], END);
    server
}

#[test]
fn a_host_without_movies_and_a_game_without_one_say_so() {
    let mut server = open();
    for tool in ["movie.inspect", "movie.open"] {
        assert_eq!(
            call(&mut server, tool, json!({"path": "a"})).unwrap_err(),
            "Movies are unavailable."
        );
    }
    for tool in ["movie.play", "movie.status", "movie.stop"] {
        let error = call(&mut server, tool, json!({})).unwrap_err();
        assert!(error.contains("movie.open"), "{error}");
    }
}

#[test]
fn inspect_reads_a_file_with_no_session_open() {
    let mut server = Server::new(Box::new(Projector { forged: None }));
    let report = call(&mut server, "movie.inspect", json!({"path": "a"})).unwrap();
    assert_eq!(report["read"], "a");
}

#[test]
fn a_refused_movie_keeps_the_open_game() {
    let mut server = film(None);
    let wrong = json!({"path": "bug.topmovie", "media": ["other.md"]});
    let error = call(&mut server, "movie.open", wrong).unwrap_err();
    assert_eq!(error, "The cartridge is another one.");
    let status = call(&mut server, "movie.status", json!({})).unwrap();
    assert_eq!(status["session"], "session-1");
}

#[test]
fn a_movie_plays_to_a_field_field_by_field_and_to_its_end() {
    let mut server = film(None);
    let run = call(&mut server, "movie.play", json!({"to": 3})).unwrap();
    assert_eq!(run["frames"], 3);
    assert_eq!(run["reached"], true);
    assert_eq!(run["breakpoint_hit"], Value::Null);
    let run = call(&mut server, "movie.play", json!({"fields": 1})).unwrap();
    assert_eq!(run["status"]["movie"]["field"], 4);
    // The ordinary run plays the movie too.
    let run = call(&mut server, "run.step_frames", json!({})).unwrap();
    assert_eq!(run["status"]["movie"]["field"], 5);
    assert_eq!(run["status"]["movie"]["lastMatch"], 4);

    let run = call(&mut server, "movie.play", json!({})).unwrap();
    assert_eq!(run["frames"], 1);
    assert_eq!(run["reached"], true);
    assert_eq!(run["breakpoint_hit"]["movie"]["outcome"], "reproduced");
    assert_eq!(run["status"]["frame"], END);
    assert_eq!(run["status"]["movie"]["mode"], "ended");
    assert_eq!(run["status"]["movie"]["lastMatch"], END);

    let error = call(&mut server, "movie.play", json!({})).unwrap_err();
    assert!(error.contains("run.step_frames"), "{error}");
    let run = call(&mut server, "run.step_frames", json!({"frames": 2})).unwrap();
    assert_eq!(run["frames"], 2);
    assert_eq!(run["status"]["movie"]["mode"], "live");
}

#[test]
fn play_refuses_a_field_that_it_cannot_reach() {
    let mut server = film(None);
    call(&mut server, "movie.play", json!({"to": 3})).unwrap();
    for (arguments, part) in [
        (json!({"to": 2}), "already at field 3"),
        (json!({"to": 7}), "ends at field 6"),
        (json!({"fields": 4}), "ends at field 6"),
        (json!({"to": 4, "fields": 1}), "not both"),
    ] {
        let error = call(&mut server, "movie.play", arguments).unwrap_err();
        assert!(error.contains(part), "{error}");
    }
}

#[test]
fn a_breakpoint_stops_the_movie_and_playing_goes_on() {
    let mut server = film(None);
    let point = call(&mut server, "breakpoint.create", json!({"address": "0x24"})).unwrap();
    let run = call(&mut server, "movie.play", json!({})).unwrap();
    assert_eq!(run["frames"], 2);
    assert_eq!(run["reached"], false);
    assert_eq!(run["breakpoint_hit"]["handle"], point["handle"]);
    assert_eq!(run["status"]["movie"]["mode"], "playing");
    let run = call(&mut server, "movie.play", json!({})).unwrap();
    assert_eq!(run["frames"], 4);
    assert_eq!(run["breakpoint_hit"]["movie"]["outcome"], "reproduced");
}

#[test]
fn the_first_difference_stops_the_movie_once_and_is_reported() {
    let mut server = film(Some(4));
    let run = call(&mut server, "movie.play", json!({})).unwrap();
    assert_eq!(run["frames"], 4);
    assert_eq!(run["reached"], false);
    let reason = run["breakpoint_hit"]["reason"].as_str().unwrap();
    assert!(reason.contains("at field 4"), "{reason}");
    assert!(reason.contains("matched is at field 0"), "{reason}");
    assert!(reason.contains("in the profile play"), "{reason}");
    assert_eq!(run["breakpoint_hit"]["movie"]["recordedProfile"], "play");

    let status = call(&mut server, "movie.status", json!({})).unwrap();
    assert_eq!(status["lastMatch"], 0);
    assert_eq!(status["divergence"]["field"], 4);
    assert_eq!(
        status["divergence"]["expected"]["state"],
        "00000000000000ab"
    );
    assert_eq!(status["divergence"]["found"]["state"], "00000000000000cd");

    let run = call(&mut server, "movie.play", json!({})).unwrap();
    assert_eq!(run["frames"], 2);
    let end = &run["breakpoint_hit"]["movie"];
    assert_eq!(end["mode"], "ended");
    assert_eq!(end["outcome"], "diverged");
    assert_eq!(end["lastMatch"], 0);
}

#[test]
fn writes_wait_until_the_session_is_live() {
    let mut server = film(None);
    call(&mut server, "movie.play", json!({"to": 2})).unwrap();
    let write = json!({"address": 0x20, "bytes": [1]});
    let error = call(&mut server, "cpu.write_memory", write.clone()).unwrap_err();
    assert!(error.contains("movie.stop"), "{error}");
    call(&mut server, "cpu.read_memory", json!({"address": 0x20})).unwrap();

    let status = call(&mut server, "movie.stop", json!({})).unwrap();
    assert_eq!(status["movie"]["mode"], "live");
    assert_eq!(status["movie"]["field"], 2);
    call(&mut server, "cpu.write_memory", write).unwrap();
    let run = call(&mut server, "run.step_frames", json!({"frames": 9})).unwrap();
    assert_eq!(run["frames"], 9);
    // Again changes nothing.
    call(&mut server, "movie.stop", json!({})).unwrap();
}

/// Every call that changes a machine from outside. `session-1` plays the movie
/// and `live` is another game. A new tool of this kind is marked with
/// `changes` in the table of tools and joins this list.
fn changing_calls() -> Vec<(&'static str, Value)> {
    let write = json!({"address": 0x20, "bytes": [1]});
    let start = json!({"buttons": ["start"]});
    vec![
        ("session.reset", json!({})),
        ("session.set_option", json!({"key": "a", "value": "b"})),
        ("run.step_frames", json!({"frames": 2, "reset": true})),
        ("cpu.write_registers", json!({"values": {"pc": 0}})),
        ("cpu.write_memory", write.clone()),
        ("mem.write", write.clone()),
        ("memory.write", write),
        ("input.set", start.clone()),
        ("input.tap", start.clone()),
        ("input.key", json!({"key": "1"})),
        ("input.console", json!({"action": "reset"})),
        ("media.tray", json!({})),
        ("media.insert", json!({"index": 0})),
        ("media.tape", json!({"action": "play"})),
        ("ym2610.send_command", json!({"command": 1})),
        ("ym2610.hold_68000", json!({"held": true})),
        ("ym2610.reset_sound", json!({})),
        (
            "compare.step",
            json!({"a": "session-1", "b": "live", "input_a": start}),
        ),
        (
            "compare.step",
            json!({"a": "live", "b": "session-1", "input_b": start}),
        ),
    ]
}

/// A playing movie with another game open next to it.
fn film_and_live() -> Server {
    let mut server = film(None);
    let other = json!({"path": "fake", "name": "live"});
    call(&mut server, "session.load_rom", other).unwrap();
    server
}

fn on_film(mut arguments: Value) -> Value {
    arguments["session"] = "session-1".into();
    arguments
}

#[test]
fn a_call_that_would_change_a_playing_movie_runs_nothing() {
    let mut server = film_and_live();
    call(&mut server, "movie.play", on_film(json!({"to": 2}))).unwrap();
    let seen = |server: &mut Server| {
        ["session-1", "live"].map(|session| {
            let at = json!({"session": session});
            let bytes = json!({"session": session, "address": 0, "length": 0x40});
            (
                call(server, "run.status", at).unwrap(),
                call(server, "memory.read", bytes).unwrap()["bytes"].clone(),
            )
        })
    };
    let before = seen(&mut server);
    for (tool, arguments) in changing_calls() {
        let error = call(&mut server, tool, on_film(arguments)).unwrap_err();
        assert!(error.starts_with(tool), "{tool}: {error}");
        assert!(error.contains("movie.stop"), "{tool}: {error}");
        assert_eq!(seen(&mut server), before, "{tool}");
    }

    // The same tools without the part that changes the movie.
    let run = on_film(json!({"reset": false}));
    call(&mut server, "run.step_frames", run).unwrap();
    let step = json!({"a": "session-1", "b": "live", "input_b": {"buttons": ["start"]}});
    call(&mut server, "compare.step", step).unwrap();
    call(&mut server, "input.set", json!({"buttons": ["start"]})).unwrap();

    let run = call(&mut server, "movie.play", on_film(json!({}))).unwrap();
    assert_eq!(run["frames"], 2);
    assert_eq!(run["breakpoint_hit"]["movie"]["outcome"], "reproduced");
}

#[test]
fn a_script_stops_at_the_call_that_would_change_the_movie() {
    let mut server = film(None);
    let steps = json!([
        {"tool": "movie.play", "arguments": {"to": 2}},
        {"tool": "input.tap", "arguments": {"buttons": ["start"]}},
        {"tool": "movie.play", "arguments": {}},
    ]);
    let ran = call(&mut server, "script.run", json!({"steps": steps}));
    assert!(format!("{ran:?}").contains("movie.stop"), "{ran:?}");
    let status = call(&mut server, "movie.status", json!({})).unwrap();
    assert_eq!(status["field"], 2);
}

#[test]
fn input_and_resets_work_after_the_movie_is_left() {
    let mut server = film(None);
    call(&mut server, "movie.play", json!({"to": 2})).unwrap();
    call(&mut server, "movie.stop", json!({})).unwrap();
    for (tool, arguments) in changing_calls() {
        if matches!(
            tool,
            "input.set" | "input.tap" | "session.reset" | "run.step_frames"
        ) {
            call(&mut server, tool, arguments).unwrap();
        } else if !tool.starts_with("compare.")
            && let Err(error) = call(&mut server, tool, arguments)
        {
            // This machine has no such part, which is another refusal.
            assert!(!error.contains("movie.stop"), "{tool}: {error}");
        }
    }
}

#[test]
fn every_tool_that_changes_a_machine_is_in_the_list_and_guarded() {
    let listed: BTreeSet<&str> = changing_calls().into_iter().map(|(tool, _)| tool).collect();
    let guarded: BTreeSet<&str> = crate::tools::TOOLS
        .iter()
        .filter(|tool| tool.changes != crate::tools::Changes::Nothing)
        .map(|tool| tool.name)
        .collect();
    assert_eq!(listed, guarded);
}

/// A game that is open without a movie.
fn live() -> Server {
    let mut server = Server::new(Box::new(Projector { forged: None }));
    call(&mut server, "session.load_rom", json!({"path": "fake"})).unwrap();
    server
}

#[test]
fn a_recording_takes_input_and_is_saved_where_asked() {
    let folder = std::env::temp_dir().join(format!("topemu-movie-record-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("new.topmovie");
    let mut server = live();
    let started = call(&mut server, "movie.record", json!({"from": "power_on"})).unwrap();
    assert_eq!(started["movie"]["mode"], "recording");
    call(&mut server, "input.set", json!({"buttons": ["start"]})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames": 3})).unwrap();
    let status = call(&mut server, "movie.status", json!({})).unwrap();
    assert_eq!(
        (&status["field"], &status["endField"]),
        (&3.into(), &3.into())
    );

    // None of these ends the recording.
    for (tool, arguments, part) in [
        ("movie.record", json!({}), "records a movie"),
        ("movie.play", json!({}), "records a movie"),
        ("movie.stop", json!({}), "Give `path`"),
        ("movie.stop", json!({"path": folder}), "goes on"),
        (
            "movie.stop",
            json!({"path": folder.join("missing/new.topmovie")}),
            "goes on",
        ),
    ] {
        let error = call(&mut server, tool, arguments).unwrap_err();
        assert!(error.contains(part), "{tool}: {error}");
        let status = call(&mut server, "movie.status", json!({})).unwrap();
        assert_eq!(status["mode"], "recording", "{tool}");
    }

    let saved = call(&mut server, "movie.stop", json!({"path": path})).unwrap();
    assert_eq!(saved["saved"], json!({"path": path, "bytes": 8}));
    assert_eq!(saved["movie"]["mode"], "live");
    assert_eq!(std::fs::read(&path).unwrap(), b"3 fields");
    let error = call(&mut server, "movie.stop", json!({"path": path})).unwrap_err();
    assert!(error.contains("records no movie"), "{error}");
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_recording_starts_only_where_the_machine_allows_it() {
    let mut server = live();
    call(&mut server, "run.step_frames", json!({})).unwrap();
    for (arguments, part) in [
        (json!({"from": "power_on"}), "already run"),
        (json!({"from": "reset"}), "here or power_on"),
    ] {
        let error = call(&mut server, "movie.record", arguments).unwrap_err();
        assert!(error.contains(part), "{error}");
        let error = call(&mut server, "movie.status", json!({})).unwrap_err();
        assert!(error.contains("movie.record"), "{error}");
    }
    let started = call(&mut server, "movie.record", json!({})).unwrap();
    assert_eq!(started["movie"]["mode"], "recording");

    let mut server = film(None);
    let error = call(&mut server, "movie.record", json!({})).unwrap_err();
    assert!(error.contains("movie.stop"), "{error}");
    call(&mut server, "movie.stop", json!({})).unwrap();
    call(&mut server, "movie.record", json!({})).unwrap();
}
