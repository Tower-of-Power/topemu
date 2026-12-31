// SPDX-License-Identifier: MPL-2.0
//! Records and checks movies without a window (ADR-0042 §4, step 9).
//!
//! `--headless ROM --movie-out FILE [--fields N]` records from power-on, with
//! nothing pressed. `--headless ROM --movie-in FILE [--verify]` builds the
//! machine from the movie's manifest, plays it to its end and says how it
//! compares. A difference is an error. With `--verify` the movie plays under
//! the `Verify` claim (ADR-0042 §2.11 V6), and everything but a complete
//! reproduction under it is an error.
//!
//! The user's settings and save files are not read, and none is written.
use std::{ffi::OsString, io, num::NonZeroU64, path::Path};

use top_content::{Family, Source};
use top_runtime::{
    Command, CommandError, Event, MonotonicClock, NullAudioDevice, Reply, Runtime, RuntimeOptions,
    atomic_replace,
    config::Config,
    launch::md::{MdMedia, from_movie},
    movie::{
        BenchMovie, MAX_MOVIE_TURNS, MovieCommand, MovieEvent, Outcome, Verification, read_file,
    },
};
use top_session::{DebugSession, Format};

use crate::launch;

const FIELDS: u32 = 60;

#[derive(Debug, Eq, PartialEq)]
enum Job<'a> {
    Record { movie: &'a Path, fields: u32 },
    Play { movie: &'a Path, verify: bool },
}

fn parse(args: &[OsString]) -> io::Result<Job<'_>> {
    let usage = || {
        io::Error::other("Expected --movie-out FILE [--fields N] or --movie-in FILE [--verify].")
    };
    match args {
        [mode, movie] if mode == "--movie-out" => Ok(Job::Record {
            movie: Path::new(movie),
            fields: FIELDS,
        }),
        [mode, movie, key, fields] if mode == "--movie-out" && key == "--fields" => {
            let fields = fields.to_string_lossy().parse();
            Ok(Job::Record {
                movie: Path::new(movie),
                fields: fields.map_err(|_| io::Error::other("FIELDS must be a number."))?,
            })
        }
        [mode, movie, rest @ ..] if mode == "--movie-in" => {
            let verify = match rest {
                [] => false,
                [flag] if flag == "--verify" => true,
                _ => return Err(usage()),
            };
            Ok(Job::Play {
                movie: Path::new(movie),
                verify,
            })
        }
        _ => Err(usage()),
    }
}

/// `args` are those after the ROM.
pub(crate) fn run(rom: &Path, args: &[OsString]) -> io::Result<()> {
    let job = parse(args)?;
    let (bytes, source) = launch::read(&Source::file(rom))?;
    match job {
        Job::Record { movie, fields } => {
            let recorded = record(&source, &bytes, fields)?;
            let file = recorded
                .encode()
                .map_err(|defect| io::Error::other(format!("The movie is damaged: {defect:?}")))?;
            atomic_replace(movie, &file)?;
            println!("movie: recorded {} fields", recorded.end);
            Ok(())
        }
        Job::Play { movie, verify } => {
            let movie_bytes = read_file(movie)?;
            let movie = BenchMovie::decode(&movie_bytes).map_err(|error| {
                io::Error::other(format!("The file is not a readable movie: {error:?}"))
            })?;
            let (event, verified) = play(&bytes, movie, verify)?;
            judge(&event, verify, verified)
        }
    }
}

/// Print the result of a playback, and refuse what the caller does not accept.
/// `verified`: the claim held to the end of the movie.
fn judge(event: &MovieEvent, verify: bool, verified: bool) -> io::Result<()> {
    let said = match event {
        MovieEvent::Ended(Outcome::Reproduced) if verify && !verified => {
            "the claim did not hold to the end".into()
        }
        MovieEvent::Ended(Outcome::Reproduced) if verify => {
            println!("movie: verified");
            return Ok(());
        }
        MovieEvent::Ended(Outcome::Reproduced) => {
            println!("movie: reproduced");
            return Ok(());
        }
        MovieEvent::Ended(Outcome::Unchecked) => {
            println!("movie: unchecked");
            if !verify {
                return Ok(());
            }
            "nothing confirms the whole movie".into()
        }
        MovieEvent::Ended(Outcome::Diverged { turn }) => format!("it diverged at turn {turn}"),
        MovieEvent::Diverged(divergence) => {
            // The whole report: both marks and the last anchor that matched.
            format!(
                "it diverged at turn {}: {divergence:?}",
                divergence.at.turns
            )
        }
        MovieEvent::Refused { turn, error } => {
            format!("the machine refused an input at turn {turn}: {error:?}")
        }
    };
    Err(io::Error::other(format!("The movie did not pass: {said}")))
}

struct Machine {
    runtime: Runtime,
    tag: u64,
    /// What paused the playback.
    paused: Option<MovieEvent>,
}

impl Machine {
    fn start(
        build: impl FnOnce() -> io::Result<DebugSession> + Send + 'static,
    ) -> io::Result<Self> {
        let options = RuntimeOptions {
            audio_device: Box::new(NullAudioDevice::default()),
            ..RuntimeOptions::default()
        };
        let clock = MonotonicClock::default();
        // Nobody looks at the pictures.
        let (runtime, _) = Runtime::spawn_with(clock, None, options, move |_| build())?;
        Ok(Self {
            runtime,
            tag: 0,
            paused: None,
        })
    }

    fn send(&mut self, command: Command) -> io::Result<Reply> {
        self.tag += 1;
        self.runtime.send(self.tag, command)?;
        loop {
            match self.runtime.events().recv().map_err(io::Error::other)? {
                Event::Command { tag, result } if tag == self.tag => {
                    return result.map_err(|error| match error {
                        CommandError::Movie(refusal) => io::Error::other(refusal.to_string()),
                        error => io::Error::other(format!("{error:?}")),
                    });
                }
                Event::Movie(event) => self.paused = Some(event),
                _ => {}
            }
        }
    }
}

pub(crate) fn record(source: &Source, bytes: &[u8], fields: u32) -> io::Result<BenchMovie> {
    let config = Config::default();
    let resolved = launch::resolve(source, bytes, &config, "")
        .map_err(|error| io::Error::other(format!("{error:?}")))?;
    if resolved.payload.family != Family::MegaDrive || resolved.pbc {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Only Mega Drive cartridges record movies here.",
        ));
    }
    let settings = crate::cartridge_settings(&config, "", Family::MegaDrive, bytes);
    let rom = bytes.to_vec();
    let mut machine = Machine::start(move || {
        settings
            .load_with_save(
                &rom,
                Format::Auto,
                Box::default(),
                &[],
                NonZeroU64::MIN,
                None,
            )
            .map_err(|error| io::Error::other(format!("{error:?}")))
    })?;
    machine.send(Command::Movie(MovieCommand::RecordFromPowerOn {
        system: Family::MegaDrive.label().into(),
    }))?;
    for _ in 0..fields {
        machine.send(Command::RunField)?;
    }
    let reply = machine.send(Command::Movie(MovieCommand::Stop))?;
    machine.runtime.shutdown()?;
    match reply {
        Reply::Movie(movie) => Ok(*movie),
        _ => Err(io::Error::other("The recording gave no movie.")),
    }
}

/// Play to the end, or to the first thing that pauses the playback. Also says
/// whether the whole movie was reproduced under the claim.
fn play(bytes: &[u8], movie: BenchMovie, verify: bool) -> io::Result<(MovieEvent, bool)> {
    let turns = movie.end.saturating_sub(movie.start.turns());
    if turns > MAX_MOVIE_TURNS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "The movie declares {turns} turns, more than the {MAX_MOVIE_TURNS} turn limit."
            ),
        ));
    }
    let rom = bytes.to_vec();
    let recipe = movie.clone();
    let mut machine = Machine::start(move || {
        let media = MdMedia {
            cartridge: &rom,
            ..MdMedia::default()
        };
        let settings = crate::settings(&Config::default(), "");
        from_movie(&recipe, media, &settings).map_err(|error| io::Error::other(error.to_string()))
    })?;
    let movie = Box::new(movie);
    machine.send(Command::Movie(if verify {
        MovieCommand::Verify { movie }
    } else {
        MovieCommand::Play {
            movie,
            unchecked: false,
        }
    }))?;
    // The end shows when the field after the last one is asked for.
    for _ in 0..=turns {
        machine.send(Command::RunField)?;
        if let Some(event) = machine.paused.take() {
            let status = machine.runtime.status().movie;
            let verification = status.and_then(|movie| movie.verification);
            machine.runtime.shutdown()?;
            return Ok((event, verification == Some(Verification::Verified)));
        }
    }
    Err(io::Error::other("The movie did not end."))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::load_error::tests::synthetic_cartridge;

    fn args(words: &[&str]) -> Vec<OsString> {
        words.iter().map(OsString::from).collect()
    }

    #[test]
    fn the_flags_name_one_job() {
        assert_eq!(
            parse(&args(&["--movie-out", "a", "--fields", "9"])).unwrap(),
            Job::Record {
                movie: Path::new("a"),
                fields: 9
            }
        );
        assert_eq!(
            parse(&args(&["--movie-in", "a", "--verify"])).unwrap(),
            Job::Play {
                movie: Path::new("a"),
                verify: true
            }
        );
        for wrong in [
            &["--movie-in"][..],
            &["--movie-out", "a", "--verify"],
            &["--movie-out", "a", "--fields", "x"],
            &["--movie-in", "a", "--movie-out", "b"],
        ] {
            assert!(parse(&args(wrong)).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn a_recorded_file_verifies_and_another_cartridge_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let [rom, other, movie] =
            ["game.md", "other.md", "game.topmovie"].map(|name| dir.path().join(name));
        let mut cart = synthetic_cartridge();
        fs::write(&rom, &cart).unwrap();
        cart[0x300] ^= 1;
        fs::write(&other, &cart).unwrap();
        let path = movie.to_str().unwrap();

        run(&rom, &args(&["--movie-out", path, "--fields", "5"])).unwrap();
        run(&rom, &args(&["--movie-in", path, "--verify"])).unwrap();
        assert!(run(&other, &args(&["--movie-in", path])).is_err());
    }

    #[test]
    fn a_movie_that_nothing_confirms_passes_only_without_verify() {
        let rom = synthetic_cartridge();
        let mut movie = record(&Source::file(Path::new("game.md")), &rom, 5).unwrap();
        // The end is not confirmed.
        movie.anchors.pop();
        for verify in [false, true] {
            let (event, verified) = play(&rom, movie.clone(), verify).unwrap();
            assert_eq!(event, MovieEvent::Ended(Outcome::Unchecked));
            assert_eq!(judge(&event, verify, verified).is_ok(), !verify);
        }
        // Without an anchor at the start the claim is not entered at all.
        movie.anchors.clear();
        assert!(play(&rom, movie.clone(), false).is_ok());
        assert!(play(&rom, movie, true).is_err());
    }

    #[test]
    fn verify_accepts_a_reproduction_under_the_claim_only() {
        let rom = synthetic_cartridge();
        let movie = record(&Source::file(Path::new("game.md")), &rom, 5).unwrap();
        for verify in [false, true] {
            let (event, verified) = play(&rom, movie.clone(), verify).unwrap();
            assert_eq!(event, MovieEvent::Ended(Outcome::Reproduced));
            assert_eq!(verified, verify);
            assert!(judge(&event, verify, verified).is_ok());
            assert!(judge(&event, true, false).is_err());
        }
    }

    #[test]
    fn a_changed_anchor_is_a_divergence() {
        let rom = synthetic_cartridge();
        let mut movie = record(&Source::file(Path::new("game.md")), &rom, 5).unwrap();
        let last = movie.anchors.last_mut().unwrap();
        last.seats[0].as_mut().unwrap().edge += 1;
        for verify in [false, true] {
            let (event, verified) = play(&rom, movie.clone(), verify).unwrap();
            assert!(matches!(event, MovieEvent::Diverged(_)), "{event:?}");
            assert!(judge(&event, verify, verified).is_err());
        }
    }

    #[test]
    fn a_movie_past_the_turn_limit_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let [rom_path, movie_path] = ["game.md", "long.topmovie"].map(|name| dir.path().join(name));
        let rom = synthetic_cartridge();
        fs::write(&rom_path, &rom).unwrap();
        let mut movie = record(&Source::file(Path::new("game.md")), &rom, 0).unwrap();
        movie.end = MAX_MOVIE_TURNS + 1;
        fs::write(&movie_path, movie.encode().unwrap()).unwrap();

        let error = run(
            &rom_path,
            &args(&["--movie-in", movie_path.to_str().unwrap()]),
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("turn limit"), "{error}");

        for verify in [false, true] {
            let error = play(&rom, movie.clone(), verify).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            assert!(error.to_string().contains("turn limit"), "{error}");
        }
    }

    #[test]
    fn an_oversized_movie_file_is_refused_without_being_read_whole() {
        let dir = tempfile::tempdir().unwrap();
        let [rom_path, movie_path] = ["game.md", "huge.topmovie"].map(|name| dir.path().join(name));
        fs::write(&rom_path, synthetic_cartridge()).unwrap();
        let file = fs::File::create(&movie_path).unwrap();
        file.set_len(top_runtime::movie::MAX_MOVIE_FILE_BYTES + 1)
            .unwrap();
        drop(file);

        let error = run(
            &rom_path,
            &args(&["--movie-in", movie_path.to_str().unwrap()]),
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("byte limit"), "{error}");
    }
}
