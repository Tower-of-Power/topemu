// SPDX-License-Identifier: MPL-2.0
//! Headless entry to the production Atari 5200 session.

use std::{
    ffi::OsString,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use top_content::{Family, FamilyChoice, Source};
use top_core::{
    a5200::{Config, Device, FirmwareRole, Model},
    cartridge::a5200::Scheme,
};
use top_host_api::{
    CoreSession, ExecutionPhase, FrameOutputs, HostEvent, HostEventKind, RunControl, RunOutcome,
    StateContext, StateSource, TrackballInput, VideoOut,
};
use top_runtime::{
    Command, CommandError, Event, MonotonicClock, NullAudioDevice, Reply, Runtime, RuntimeOptions,
    atomic_replace,
    launch::a5200::{A5200Media, boot_session, fresh_seed, from_movie, movie_firmware_role},
    movie::{BenchMovie, MovieCommand, MovieEvent, Outcome, Verification},
};
use top_session::{A5200Seed, A5200Session, IntegrityClaim};

pub(super) const USAGE: &str = "top-run --a5200 IMAGE FIELDS [--bios FILE | --open-bios | --testboot FILE] [--cart-type ID] [--model 4port|2port|original] [--trackball] [--motion FIELD:DX:DY:FIRE]... [--seed default|DECIMAL] [--hardcore | --verify] [--state-in FILE | --movie-in FILE] [--state-out FILE | --movie-out FILE] [--ram-cheat ADDRESS:VALUE]... [--rom-cheat BANK:ADDRESS:VALUE]...";

#[derive(Default)]
struct Launch {
    bios: Option<(FirmwareRole, Option<PathBuf>)>,
    scheme: Option<Scheme>,
    model: Option<Model>,
    trackball: bool,
    motion: Vec<(u64, TrackballInput)>,
    seed: Option<A5200Seed>,
    claim: Option<IntegrityClaim>,
    load: Option<(bool, PathBuf)>,
    save: Option<(bool, PathBuf)>,
    patches: Vec<top_cheats::Patch>,
}

impl Launch {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let mut launch = Self::default();
        while let Some(flag) = args.next() {
            let path = |args: &mut dyn Iterator<Item = OsString>| {
                args.next().map(PathBuf::from).ok_or(USAGE)
            };
            let text = |args: &mut dyn Iterator<Item = OsString>| {
                args.next()
                    .and_then(|arg| arg.into_string().ok())
                    .ok_or(USAGE)
            };
            match flag.to_str() {
                Some("--bios" | "--testboot") if launch.bios.is_none() => {
                    let role = if flag == "--bios" {
                        FirmwareRole::Stock
                    } else {
                        FirmwareRole::Testboot
                    };
                    launch.bios = Some((role, Some(path(&mut args)?)));
                }
                Some("--open-bios") if launch.bios.is_none() => {
                    launch.bios = Some((FirmwareRole::Open, None));
                }
                Some("--model") if launch.model.is_none() => {
                    launch.model = Some(match text(&mut args)?.as_str() {
                        "original" => Model::OriginalFourPort,
                        "4port" => Model::UniversalFourPort,
                        "2port" => Model::UniversalTwoPort,
                        _ => return Err(USAGE.into()),
                    });
                }
                Some("--trackball") => launch.trackball = true,
                Some("--motion") => launch.motion.push(parse_motion(&text(&mut args)?)?),
                Some("--seed") if launch.seed.is_none() => {
                    let seed = text(&mut args)?;
                    launch.seed = Some(if seed == "default" {
                        A5200Seed::Default
                    } else {
                        A5200Seed::User(seed.parse().map_err(|_| USAGE)?)
                    });
                }
                Some("--cart-type") if launch.scheme.is_none() => {
                    let id = text(&mut args)?.parse().map_err(|_| USAGE)?;
                    launch.scheme =
                        Some(Scheme::from_cart_type(id).ok_or("Unsupported Atari 5200 CART type")?);
                }
                Some("--hardcore" | "--verify") if launch.claim.is_none() => {
                    launch.claim = Some(if flag == "--hardcore" {
                        IntegrityClaim::Hardcore
                    } else {
                        IntegrityClaim::Verify
                    });
                }
                Some("--state-in" | "--movie-in") if launch.load.is_none() => {
                    launch.load = Some((flag == "--movie-in", path(&mut args)?));
                }
                Some("--state-out" | "--movie-out") if launch.save.is_none() => {
                    launch.save = Some((flag == "--movie-out", path(&mut args)?));
                }
                Some("--ram-cheat" | "--rom-cheat") => {
                    let kind = if flag == "--ram-cheat" {
                        top_cheats::Kind::Ram
                    } else {
                        top_cheats::Kind::Rom
                    };
                    let code =
                        top_cheats::decode(top_cheats::System::Atari5200, kind, &text(&mut args)?)
                            .map_err(|error| error.to_string())?;
                    launch.patches.push(code);
                }
                _ => return Err(USAGE.into()),
            }
        }
        launch.validate()?;
        launch.motion.sort_by_key(|&(field, _)| field);
        Ok(launch)
    }

    fn validate(&self) -> Result<(), String> {
        let movie_in = self.load.as_ref().is_some_and(|(movie, _)| *movie);
        let movie_out = self.save.as_ref().is_some_and(|(movie, _)| *movie);
        if self.claim == Some(IntegrityClaim::Verify) && !movie_in {
            return Err("--verify requires --movie-in".into());
        }
        if self.claim == Some(IntegrityClaim::Hardcore) && (movie_in || movie_out) {
            return Err("--hardcore cannot be combined with movie playback or recording.".into());
        }
        if movie_in && movie_out {
            return Err("--movie-in and --movie-out cannot be combined.".into());
        }
        if movie_in && self.save.as_ref().is_some_and(|(movie, _)| !*movie) {
            return Err("--movie-in and --state-out cannot be combined.".into());
        }
        if movie_in && (self.model.is_some() || self.trackball || self.scheme.is_some()) {
            return Err(
                "The movie manifest supplies --model, --trackball, and --cart-type.".into(),
            );
        }
        if (movie_in || movie_out) && !self.patches.is_empty() {
            return Err("Cheats cannot be combined with movie playback or recording.".into());
        }
        if !self.motion.is_empty() && (!self.trackball || self.claim.is_some() || movie_in) {
            return Err(
                "--motion requires --trackball with a local, unclaimed input source.".into(),
            );
        }
        Ok(())
    }

    fn start(self, image: &[u8]) -> Result<A5200Session, String> {
        let loaded = self
            .load
            .as_ref()
            .map(|(movie, path)| {
                let read = if *movie {
                    super::read
                } else {
                    super::state_file
                };
                read(path).map(|bytes| (*movie, bytes))
            })
            .transpose()?;
        if loaded.as_ref().is_some_and(|(movie, _)| *movie) {
            return Err("Movies launch through the common movie container.".into());
        }
        let seed = match self.seed {
            Some(seed) => seed,
            None if loaded.is_some() => {
                return Err("Supply the saved power-on seed with --seed for --state-in.".into());
            }
            None => fresh_seed().map_err(|error| format!("Atari 5200 seed: {error}"))?,
        };
        let (role, firmware) = if let Some((role, path)) = self.bios {
            (role, path.as_deref().map(super::read).transpose()?)
        } else {
            (FirmwareRole::Stock, None)
        };
        let mut config = Config {
            model: self.model.unwrap_or_default(),
            ..Config::default()
        };
        if self.trackball {
            config.jacks[0] = Device::Trackball;
        }
        let mut session = boot_session(
            image,
            self.scheme,
            config,
            role,
            firmware.as_deref(),
            seed,
            NonZeroU64::MIN,
        )
        .map_err(|error| format!("Atari 5200 launch: {error:?}"))?;
        if self.claim == Some(IntegrityClaim::Hardcore) {
            session
                .enter_integrity_claim(IntegrityClaim::Hardcore, None)
                .map_err(|error| format!("Atari 5200 claim: {error:?}"))?;
        }
        if let Some((false, bytes)) = loaded {
            session
                .load_state(StateContext::File, StateSource::Bytes(&bytes))
                .map_err(state_error)?;
        }
        if !self.patches.is_empty() {
            session
                .set_patches(top_cheats::Patches::from_patches(self.patches))
                .map_err(|error| format!("Atari 5200 cheats: {error:?}"))?;
        }
        Ok(session)
    }

    fn play_movie(self, image: &[u8], count: u64, path: &Path) -> Result<(), String> {
        if self.seed.is_some() {
            return Err("The movie supplies its power-on seed.".into());
        }
        let bytes = top_runtime::movie::read_file(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let movie =
            BenchMovie::decode(&bytes).map_err(|error| format!("Atari 5200 movie: {error:?}"))?;
        let verify = self.claim == Some(IntegrityClaim::Verify);
        let role = movie_firmware_role(&movie);
        if let Some((chosen_role, _)) = &self.bios
            && role != Some(*chosen_role)
        {
            return Err("The chosen firmware role does not match the movie manifest.".into());
        }
        let firmware = self
            .bios
            .as_ref()
            .and_then(|(_, path)| path.as_deref())
            .map(super::read)
            .transpose()?;
        let rom = image.to_vec();
        let recipe = movie.clone();
        let mut machine = Machine::start(move || {
            from_movie(
                &recipe,
                A5200Media {
                    cartridge: &rom,
                    firmware: firmware.as_deref(),
                },
            )
            .map_err(|error| std::io::Error::other(error.to_string()))
        })?;
        let turns = movie.end.saturating_sub(movie.start.turns());
        let movie = Box::new(movie);
        machine.send(Command::Movie(if verify {
            MovieCommand::Verify { movie }
        } else {
            MovieCommand::Play {
                movie,
                unchecked: false,
            }
        }))?;
        for _ in 0..count.min(turns) {
            machine.send(Command::RunField)?;
            if let Some(event) = machine.paused.take() {
                let verified = machine.verified();
                machine.shutdown()?;
                return judge_movie(&event, verify, verified);
            }
        }
        if turns <= count {
            // Process Cue::End without executing an extra guest field.
            machine.send(Command::RunField)?;
            if let Some(event) = machine.paused.take() {
                let verified = machine.verified();
                machine.shutdown()?;
                return judge_movie(&event, verify, verified);
            }
        }
        machine.shutdown()?;
        if verify {
            return Err("Atari 5200 movie did not finish within the requested fields.".into());
        }
        Ok(())
    }

    fn record_movie(mut self, image: &[u8], count: u64, out_path: &Path) -> Result<(), String> {
        let from_here = self.load.as_ref().is_some_and(|(movie, _)| !*movie);
        let motion = std::mem::take(&mut self.motion);
        let session = self.start(image)?;
        println!("a5200 power-on seed={}", session.power_on_seed().value());
        let mut machine = Machine::start(move || Ok(session))?;
        let command = if from_here {
            MovieCommand::RecordFromHere {
                system: "a5200".into(),
            }
        } else {
            MovieCommand::RecordFromPowerOn {
                system: "a5200".into(),
            }
        };
        machine.send(Command::Movie(command))?;
        let mut motion = motion.into_iter().peekable();
        let mut previous = TrackballInput::default();
        for field in 0..count {
            let mut reported = false;
            while motion.peek().is_some_and(|&(at, _)| at == field) {
                let (_, input) = motion.next().ok_or("Missing Trak-Ball report")?;
                machine.send(Command::Input(HostEvent {
                    at: None,
                    kind: HostEventKind::Trackball { port: 0, input },
                }))?;
                previous = input;
                reported = true;
            }
            if !reported && previous.delta != [0; 2] {
                previous.delta = [0; 2];
                machine.send(Command::Input(HostEvent {
                    at: None,
                    kind: HostEventKind::Trackball {
                        port: 0,
                        input: previous,
                    },
                }))?;
            }
            machine.send(Command::RunField)?;
        }
        let reply = machine.send(Command::Movie(MovieCommand::Stop))?;
        machine.shutdown()?;
        let Reply::Movie(movie) = reply else {
            return Err("No Atari 5200 recording".into());
        };
        let bytes = movie
            .encode()
            .map_err(|error| format!("Atari 5200 movie: {error:?}"))?;
        atomic_replace(out_path, &bytes)
            .map_err(|error| format!("{}: {error}", out_path.display()))?;
        println!("movie: recorded {count} fields");
        Ok(())
    }
}

/// `verified`: the runtime held the claim to the end of the movie.
fn judge_movie(event: &MovieEvent, verify: bool, verified: bool) -> Result<(), String> {
    match event {
        MovieEvent::Ended(Outcome::Reproduced) if verify && !verified => {
            Err("Atari 5200 movie: the claim did not hold to the end".into())
        }
        MovieEvent::Ended(Outcome::Reproduced) if verify => {
            println!("movie: verified");
            Ok(())
        }
        MovieEvent::Ended(Outcome::Reproduced) => {
            println!("movie: reproduced");
            Ok(())
        }
        MovieEvent::Ended(Outcome::Unchecked) => {
            println!("movie: unchecked");
            if verify {
                Err("Atari 5200 movie: nothing confirms the whole movie".into())
            } else {
                Ok(())
            }
        }
        MovieEvent::Ended(Outcome::Diverged { turn }) => {
            Err(format!("Atari 5200 movie diverged at turn {turn}"))
        }
        MovieEvent::Diverged(divergence) => Err(format!(
            "Atari 5200 movie diverged at turn {}: {divergence:?}",
            divergence.at.turns
        )),
        MovieEvent::Refused { turn, error } => Err(format!(
            "Atari 5200 movie refused input at turn {turn}: {error:?}"
        )),
    }
}

struct Machine {
    runtime: Runtime,
    tag: u64,
    paused: Option<MovieEvent>,
}

impl Machine {
    fn start(
        build: impl FnOnce() -> std::io::Result<A5200Session> + Send + 'static,
    ) -> Result<Self, String> {
        let options = RuntimeOptions {
            audio_device: Box::<NullAudioDevice>::default(),
            ..RuntimeOptions::default()
        };
        let (runtime, _) =
            Runtime::spawn_with(MonotonicClock::default(), None, options, move |_| build())
                .map_err(|error| format!("Atari 5200 runtime: {error}"))?;
        Ok(Self {
            runtime,
            tag: 0,
            paused: None,
        })
    }

    fn send(&mut self, command: Command) -> Result<Reply, String> {
        self.tag += 1;
        self.runtime
            .send(self.tag, command)
            .map_err(|error| format!("Atari 5200 runtime: {error}"))?;
        loop {
            match self
                .runtime
                .events()
                .recv()
                .map_err(|error| format!("Atari 5200 runtime: {error}"))?
            {
                Event::Command { tag, result } if tag == self.tag => {
                    return result.map_err(|error| match error {
                        CommandError::Movie(refusal) => format!("Atari 5200 movie: {refusal}"),
                        error => format!("Atari 5200 runtime: {error:?}"),
                    });
                }
                Event::Movie(event) => self.paused = Some(event),
                _ => {}
            }
        }
    }

    fn verified(&self) -> bool {
        let movie = self.runtime.status().movie;
        movie.is_some_and(|movie| movie.verification == Some(Verification::Verified))
    }

    fn shutdown(self) -> Result<(), String> {
        self.runtime
            .shutdown()
            .map_err(|error| format!("Atari 5200 runtime: {error}"))
    }
}

pub(super) fn dispatch(mut args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let image = PathBuf::from(args.next().ok_or(USAGE)?);
    let count: u64 = args
        .next()
        .and_then(|arg| arg.to_str()?.parse().ok())
        .filter(|&count| count > 0)
        .ok_or(USAGE)?;
    let mut launch = Launch::parse(args)?;
    if launch
        .motion
        .last()
        .is_some_and(|&(field, _)| field >= count)
    {
        return Err("Trak-Ball input field is outside the requested run.".into());
    }
    let (bytes, _, _) = Source::file(&image)
        .read_family(FamilyChoice::Explicit(Family::Atari5200), None)
        .map_err(|error| format!("{}: {error}", image.display()))?;
    if let Some((true, path)) = launch.load.clone() {
        return launch.play_movie(&bytes, count, &path);
    }
    if let Some((true, path)) = launch.save.clone() {
        return launch.record_movie(&bytes, count, &path);
    }
    let motion = std::mem::take(&mut launch.motion);
    let save = launch.save.clone();
    let mut session = launch.start(&bytes)?;
    println!("a5200 power-on seed={}", session.power_on_seed().value());
    let control = RunControl {
        video: false,
        audio: false,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    let mut motion = motion.into_iter().peekable();
    let mut previous = TrackballInput::default();
    for field in 0..count {
        let mut reported = false;
        while motion.peek().is_some_and(|&(at, _)| at == field) {
            let (_, input) = motion.next().ok_or("Missing Trak-Ball report")?;
            send_motion(&mut session, input)?;
            previous = input;
            reported = true;
        }
        if !reported && previous.delta != [0; 2] {
            previous.delta = [0; 2];
            send_motion(&mut session, previous)?;
        }
        let mut output = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Sink,
            effects: &mut Sink,
        };
        if let RunOutcome::Stopped(reason) = session.run_frame(control, &mut output) {
            return Err(format!(
                "Atari 5200 stopped at tick {} (field {field})",
                reason.cut.edge
            ));
        }
        let cut = session.cut().edge;
        let hash = session.state_hash().map_err(state_error)?;
        if let Some(digest) = session.digests() {
            println!(
                "a5200 field={field} cut={cut} state={hash:016x} vid2={:016x} aud1={:016x}",
                digest.vid2, digest.aud1
            );
        } else {
            println!("a5200 field={field} cut={cut} state={hash:016x} incomplete");
        }
    }
    if let Some((false, path)) = save {
        let mut sink = SinkBytes::default();
        session
            .save_state(StateContext::File, &mut sink)
            .map_err(state_error)?;
        atomic_replace(&path, &sink.0).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    Ok(())
}

fn parse_motion(value: &str) -> Result<(u64, TrackballInput), &'static str> {
    let mut parts = value.split(':');
    let field = parts.next().and_then(|n| n.parse().ok()).ok_or(USAGE)?;
    let x = parts.next().and_then(|n| n.parse().ok()).ok_or(USAGE)?;
    let y = parts.next().and_then(|n| n.parse().ok()).ok_or(USAGE)?;
    let buttons = parts
        .next()
        .and_then(|n| n.parse().ok())
        .filter(|&n| n <= 3)
        .ok_or(USAGE)?;
    if parts.next().is_some() {
        return Err(USAGE);
    }
    Ok((
        field,
        TrackballInput {
            delta: [x, y],
            buttons,
        },
    ))
}

fn send_motion(session: &mut A5200Session, input: TrackballInput) -> Result<(), String> {
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Trackball { port: 0, input },
        })
        .map_err(|error| format!("Atari 5200 Trak-Ball report: {error:?}"))
}

fn state_error(error: top_host_api::StateError) -> String {
    format!("Atari 5200 state: {error:?}")
}

struct Sink;
impl top_host_api::AudioSink for Sink {
    fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
}

impl top_host_api::EffectSink for Sink {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

#[derive(Default)]
struct SinkBytes(Vec<u8>);
impl top_host_api::StateSink for SinkBytes {
    fn write(&mut self, bytes: &[u8]) -> Result<(), top_host_api::StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a5200_launch_requires_the_resolver_to_decide_the_mapper() {
        let options = Launch {
            seed: Some(A5200Seed::Default),
            ..Launch::default()
        };
        assert!(
            options
                .start(&[0; 16 * 1024])
                .err()
                .unwrap()
                .contains("Ambiguous")
        );
        let options = Launch {
            seed: Some(A5200Seed::Default),
            scheme: Some(Scheme::Linear16TwoChip),
            ..Launch::default()
        };
        assert!(
            options
                .start(&[0; 16 * 1024])
                .err()
                .unwrap()
                .contains("MissingFirmware")
        );
    }

    #[test]
    fn a5200_open_bios_is_an_explicit_exclusive_choice() {
        let options = Launch::parse(["--open-bios"].map(OsString::from).into_iter()).unwrap();
        assert_eq!(options.bios, Some((FirmwareRole::Open, None)));
        for flags in [
            ["--open-bios", "--bios", "stock"],
            ["--testboot", "fixture", "--open-bios"],
        ] {
            assert!(Launch::parse(flags.map(OsString::from).into_iter()).is_err());
        }
    }

    #[test]
    fn a5200_motion_uses_signed_guest_units_and_two_fire_bits() {
        assert_eq!(
            parse_motion("7:-123:456:3"),
            Ok((
                7,
                TrackballInput {
                    delta: [-123, 456],
                    buttons: 3,
                }
            ))
        );
        assert!(parse_motion("0:0:0:4").is_err());
    }

    #[test]
    fn a5200_movie_flags_reject_incompatible_combinations() {
        for flags in [
            &["--verify"][..],
            &["--hardcore", "--movie-in", "a"][..],
            &["--hardcore", "--movie-out", "a"][..],
            &["--movie-in", "a", "--movie-out", "b"][..],
            &["--movie-in", "a", "--state-out", "b"][..],
            &["--movie-in", "a", "--model", "2port"][..],
            &["--movie-in", "a", "--trackball"][..],
            &["--movie-in", "a", "--cart-type", "16"][..],
            &["--movie-in", "a", "--ram-cheat", "0000:01"][..],
            &["--movie-out", "a", "--ram-cheat", "0000:01"][..],
        ] {
            assert!(
                Launch::parse(flags.iter().copied().map(OsString::from)).is_err(),
                "{flags:?}"
            );
        }
    }

    #[test]
    fn a_reproduced_movie_is_verified_only_under_the_claim() {
        let reproduced = MovieEvent::Ended(Outcome::Reproduced);
        assert!(judge_movie(&reproduced, false, false).is_ok());
        assert!(judge_movie(&reproduced, true, true).is_ok());
        assert!(judge_movie(&reproduced, true, false).is_err());
        let unchecked = MovieEvent::Ended(Outcome::Unchecked);
        assert!(judge_movie(&unchecked, false, false).is_ok());
        assert!(judge_movie(&unchecked, true, false).is_err());
    }
}
