// SPDX-License-Identifier: MPL-2.0
//! Headless Lynx launch, using the cartridge resolver and production session.

use std::{
    ffi::OsString,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use top_content::{Family, FamilyChoice, Source};
use top_core::{
    cartridge::lynx::{self, BootMode, Format, Geometry, Model, ResolveOptions, Rotation},
    lynx::{LynxBoot, LynxConfig, LynxModel},
};
use top_host_api::{
    CoreSession, ExecutionPhase, FrameOutputs, HostEvent, HostEventKind, RunControl, RunOutcome,
    StateContext, VideoOut,
};
use top_runtime::{
    Command, CommandError, Event, MonotonicClock, NullAudioDevice, Reply, Runtime, RuntimeOptions,
    atomic_replace,
    firmware::Slot,
    launch::lynx::{LynxMedia, from_movie},
    movie::{BenchMovie, MovieCommand, MovieEvent, Outcome, Verification},
};
use top_session::{IntegrityClaim, LynxInitialSaves, LynxSaveStore, LynxSession, WriteAck};

pub(super) const USAGE: &str = "top-run --lynx IMAGE FIELDS [--lynx-boot PATH | --hle-boot] [--strict | --bll] [--format lnx|lnx2|lyx] [--geometry BANK0:BANK1[:audin]] [--rotation none|cw90|ccw90] [--model i|ii]\n  [--claim hardcore|ranked|verify] [--state-in PATH | --movie-in PATH] [--state-out PATH | --movie-out PATH] [--pad FIELD:HEX]...\n  [--eeprom PATH] [--nvram PATH] [--ram-cheat ADDRESS:VALUE]... [--rom-cheat BANK:PAGE:OFFSET:VALUE]...";

struct Options {
    image: PathBuf,
    fields: u64,
    resolve: ResolveOptions,
    boot: Option<PathBuf>,
    hle_boot: bool,
    direct_load: bool,
    claim: Option<IntegrityClaim>,
    load: Option<(bool, PathBuf)>,
    save: Option<(bool, PathBuf)>,
    eeprom: Option<PathBuf>,
    nvram: Option<PathBuf>,
    pads: Vec<(u64, u16)>,
    patches: Vec<top_cheats::Patch>,
}

impl Options {
    #[allow(clippy::too_many_lines)] // Keep the command's grammar in one place.
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let mut out = Self {
            image: args.next().ok_or(USAGE)?.into(),
            fields: args
                .next()
                .and_then(|n| n.to_str()?.parse().ok())
                .filter(|n| *n > 0)
                .ok_or(USAGE)?,
            resolve: ResolveOptions::default(),
            boot: None,
            hle_boot: false,
            direct_load: true,
            claim: None,
            load: None,
            save: None,
            eeprom: None,
            nvram: None,
            pads: Vec::new(),
            patches: Vec::new(),
        };
        let mut strict_choice = None;
        while let Some(flag) = args.next() {
            let mut next = || args.next().ok_or(USAGE);
            match flag.to_str() {
                Some("--lynx-boot") => out.boot = Some(PathBuf::from(next()?)),
                Some("--hle-boot") => out.hle_boot = true,
                Some("--eeprom") => out.eeprom = Some(PathBuf::from(next()?)),
                Some("--nvram") => out.nvram = Some(PathBuf::from(next()?)),
                Some("--strict" | "--bll") if strict_choice.is_none() => {
                    let direct = flag == "--bll";
                    strict_choice = Some(direct);
                    out.direct_load = direct;
                    if direct {
                        out.resolve.format = Some(Format::Bll);
                    }
                }
                Some("--format") if out.resolve.format.is_none() => {
                    out.resolve.format = Some(match arg_text(next()?)?.as_str() {
                        "lnx" => Format::Lnx,
                        "lnx2" => Format::Lnx2,
                        "lyx" => Format::Lyx,
                        _ => return Err(USAGE.into()),
                    });
                }
                Some("--rotation") => {
                    out.resolve.rotation = Some(match arg_text(next()?)?.as_str() {
                        "none" => Rotation::None,
                        "cw90" => Rotation::Cw90,
                        "ccw90" => Rotation::Ccw90,
                        _ => return Err(USAGE.into()),
                    });
                }
                Some("--model") => {
                    out.resolve.model = Some(match arg_text(next()?)?.as_str() {
                        "i" => Model::LynxI,
                        "ii" => Model::LynxII,
                        _ => return Err(USAGE.into()),
                    });
                }
                Some("--geometry") => {
                    out.resolve.geometry = Some(parse_geometry(&arg_text(next()?)?).ok_or(USAGE)?);
                }
                Some("--claim") => {
                    out.claim = Some(match arg_text(next()?)?.as_str() {
                        "hardcore" => IntegrityClaim::Hardcore,
                        "ranked" => IntegrityClaim::Ranked,
                        "verify" => IntegrityClaim::Verify,
                        _ => return Err(USAGE.into()),
                    });
                }
                Some("--movie-in" | "--state-in") if out.load.is_none() => {
                    out.load = Some((flag == "--movie-in", PathBuf::from(next()?)));
                }
                Some("--movie-out" | "--state-out") if out.save.is_none() => {
                    out.save = Some((flag == "--movie-out", PathBuf::from(next()?)));
                }
                Some("--pad") => {
                    let arg = arg_text(next()?)?;
                    let (field, pad) = arg.split_once(':').ok_or(USAGE)?;
                    let field = field
                        .parse::<u64>()
                        .ok()
                        .filter(|n| *n < out.fields)
                        .ok_or(USAGE)?;
                    out.pads
                        .push((field, u16::from_str_radix(pad, 16).map_err(|_| USAGE)?));
                }
                Some("--ram-cheat" | "--rom-cheat") => {
                    let kind = if flag == "--ram-cheat" {
                        top_cheats::Kind::Ram
                    } else {
                        top_cheats::Kind::Rom
                    };
                    out.patches.push(
                        top_cheats::decode(top_cheats::System::Lynx, kind, &arg_text(next()?)?)
                            .map_err(|error| error.to_string())?,
                    );
                }
                _ => return Err(USAGE.into()),
            }
        }
        let movie_in = out.load.as_ref().is_some_and(|(movie, _)| *movie);
        let movie_out = out.save.as_ref().is_some_and(|(movie, _)| *movie);
        if out.claim == Some(IntegrityClaim::Verify) && !movie_in {
            return Err("--claim verify requires --movie-in.".into());
        }
        if matches!(
            out.claim,
            Some(IntegrityClaim::Hardcore | IntegrityClaim::Ranked)
        ) && (movie_in || movie_out)
        {
            return Err(
                "--claim hardcore/ranked cannot be combined with movie playback or recording."
                    .into(),
            );
        }
        if movie_in && (!out.pads.is_empty() || movie_out) {
            return Err("Movie playback requires its recorded input log.".into());
        }
        if movie_out && !out.patches.is_empty() {
            return Err("Movie recording refuses preconfigured cheats.".into());
        }
        if movie_in && !out.patches.is_empty() {
            return Err("Movie playback refuses preconfigured cheats.".into());
        }
        if movie_in && out.save.as_ref().is_some_and(|(movie, _)| !*movie) {
            return Err("Saving a state during movie playback is not supported here.".into());
        }
        if out.eeprom.is_some() && out.eeprom == out.nvram {
            return Err("EEPROM and NVRAM require separate files.".into());
        }
        out.pads.sort_by_key(|&(field, _)| field);
        Ok(out)
    }
}

fn arg_text(arg: OsString) -> Result<String, &'static str> {
    arg.into_string().map_err(|_| USAGE)
}

fn parse_geometry(value: &str) -> Option<Geometry> {
    let mut parts = value.split(':');
    let bank0 = parts.next()?.parse().ok()?;
    let bank1 = parts.next()?.parse().ok()?;
    let audin = match parts.next() {
        Some("audin") => true,
        None => false,
        _ => return None,
    };
    parts
        .next()
        .is_none()
        .then(|| Geometry::standard(bank0, bank1, audin))
}

fn initial(path: Option<&Path>) -> Result<Option<Vec<u8>>, String> {
    let Some(path) = path else { return Ok(None) };
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

fn launch(
    image: &[u8],
    options: ResolveOptions,
    boot: Option<&Path>,
    hle_boot: bool,
    direct_load: bool,
    saves: LynxInitialSaves<'_>,
    claim: Option<IntegrityClaim>,
) -> Result<LynxSession, String> {
    let resolved =
        lynx::resolve(image, options).map_err(|error| format!("Lynx cartridge: {error:?}"))?;
    let config = LynxConfig {
        model: match resolved.model() {
            Some(Model::LynxI) => LynxModel::LynxI,
            Some(Model::LynxII) | None => LynxModel::LynxII,
        },
        bll_direct_load: direct_load,
        hle_boot,
        ..LynxConfig::default()
    };
    let bios = if resolved.boot_mode() == BootMode::StockBootRom {
        if let Some(path) = boot {
            let bytes = super::firmware(Slot::LynxBoot, path)?;
            Some(LynxBoot::from_slot(Some(&bytes)).map_err(|error| error.to_string())?)
        } else if hle_boot {
            None
        } else {
            return Err("Pass a verified stock boot ROM with --lynx-boot PATH.".into());
        }
    } else {
        None
    };
    LynxSession::boot(&resolved, config, bios, saves, claim, NonZeroU64::MIN)
        .map_err(|error| format!("Lynx launch: {error:?}"))
}

pub(super) fn dispatch(args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let opts = Options::parse(args)?;
    let (image, _, _) = Source::file(&opts.image)
        .read_family(FamilyChoice::Explicit(Family::Lynx), None)
        .map_err(|error| format!("{}: {error}", opts.image.display()))?;
    if let Some((true, path)) = &opts.load {
        let path = path.clone();
        return play_movie(&opts, &image, &path);
    }
    if let Some((true, path)) = &opts.save {
        let path = path.clone();
        return record_movie(opts, &image, &path);
    }
    let eeprom = initial(opts.eeprom.as_deref())?;
    let nvram = initial(opts.nvram.as_deref())?;
    let mut session = launch(
        &image,
        opts.resolve,
        opts.boot.as_deref(),
        opts.hle_boot,
        opts.direct_load,
        LynxInitialSaves {
            eeprom: eeprom.as_deref(),
            nvram: nvram.as_deref(),
        },
        opts.claim,
    )?;
    for warning in session.save_warnings().into_iter().flatten() {
        eprintln!("Lynx save import: {warning:?}");
    }
    if !opts.patches.is_empty() {
        session
            .set_patches(top_cheats::Patches::from_patches(opts.patches))
            .map_err(|error| format!("Lynx cheats: {error:?}"))?;
    }
    if let Some((false, path)) = &opts.load {
        let bytes = super::state_file(path)?;
        session
            .load_bytes(StateContext::File, &bytes)
            .map_err(state_error)?;
    }
    let mut pads = opts.pads.into_iter().peekable();
    for field in 0..opts.fields {
        while let Some((_, buttons)) = pads.next_if(|&(at, _)| at == field) {
            session
                .push_event(HostEvent {
                    at: None,
                    kind: HostEventKind::Pad { port: 0, buttons },
                })
                .map_err(|error| format!("Lynx input: {error:?}"))?;
        }
        run_field(&mut session, field)?;
    }
    if let Some((false, path)) = opts.save {
        let bytes = session
            .save_bytes(StateContext::File)
            .map_err(state_error)?;
        atomic_replace(&path, &bytes).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    flush(&mut session, LynxSaveStore::Eeprom, opts.eeprom.as_deref())?;
    flush(&mut session, LynxSaveStore::Nvram, opts.nvram.as_deref())
}

fn play_movie(opts: &Options, image: &[u8], path: &Path) -> Result<(), String> {
    let bytes = top_runtime::movie::read_file(path)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let movie = BenchMovie::decode(&bytes).map_err(|error| format!("Lynx movie: {error:?}"))?;
    let verify = opts.claim == Some(IntegrityClaim::Verify);
    let boot = opts
        .boot
        .as_deref()
        .map(|boot_path| super::firmware(Slot::LynxBoot, boot_path))
        .transpose()?;
    let rom = image.to_vec();
    let recipe = movie.clone();
    let mut machine = Machine::start(move || {
        from_movie(
            &recipe,
            LynxMedia {
                cartridge: &rom,
                boot: boot.as_deref(),
            },
            None,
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
    for _ in 0..opts.fields.min(turns) {
        machine.send(Command::RunField)?;
        if let Some(event) = machine.paused.take() {
            let verified = machine.verified();
            machine.shutdown()?;
            return judge_movie(&event, verify, verified);
        }
    }
    if turns <= opts.fields {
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
        return Err("Lynx movie did not finish within the requested fields.".into());
    }
    Ok(())
}

fn record_movie(opts: Options, image: &[u8], out_path: &Path) -> Result<(), String> {
    let from_here = opts.load.as_ref().is_some_and(|(movie, _)| !*movie);
    let eeprom = initial(opts.eeprom.as_deref())?;
    let nvram = initial(opts.nvram.as_deref())?;
    let mut session = launch(
        image,
        opts.resolve,
        opts.boot.as_deref(),
        opts.hle_boot,
        opts.direct_load,
        LynxInitialSaves {
            eeprom: eeprom.as_deref(),
            nvram: nvram.as_deref(),
        },
        opts.claim,
    )?;
    for warning in session.save_warnings().into_iter().flatten() {
        eprintln!("Lynx save import: {warning:?}");
    }
    if let Some((false, path)) = &opts.load {
        let bytes = super::state_file(path)?;
        session
            .load_bytes(StateContext::File, &bytes)
            .map_err(state_error)?;
    }
    let mut machine = Machine::start(move || Ok(session))?;
    let command = if from_here {
        MovieCommand::RecordFromHere {
            system: "lynx".into(),
        }
    } else {
        MovieCommand::RecordFromPowerOn {
            system: "lynx".into(),
        }
    };
    machine.send(Command::Movie(command))?;
    let mut pads = opts.pads.into_iter().peekable();
    for field in 0..opts.fields {
        while let Some((_, buttons)) = pads.next_if(|&(at, _)| at == field) {
            machine.send(Command::Input(HostEvent {
                at: None,
                kind: HostEventKind::Pad { port: 0, buttons },
            }))?;
        }
        machine.send(Command::RunField)?;
    }
    let reply = machine.send(Command::Movie(MovieCommand::Stop))?;
    machine.shutdown()?;
    let Reply::Movie(movie) = reply else {
        return Err("No Lynx recording".into());
    };
    let bytes = movie
        .encode()
        .map_err(|error| format!("Lynx movie: {error:?}"))?;
    atomic_replace(out_path, &bytes).map_err(|error| format!("{}: {error}", out_path.display()))?;
    println!("movie: recorded {} fields", opts.fields);
    Ok(())
}

/// `verified`: the runtime held the claim to the end of the movie.
fn judge_movie(event: &MovieEvent, verify: bool, verified: bool) -> Result<(), String> {
    match event {
        MovieEvent::Ended(Outcome::Reproduced) if verify && !verified => {
            Err("Lynx movie: the claim did not hold to the end".into())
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
                Err("Lynx movie: nothing confirms the whole movie".into())
            } else {
                Ok(())
            }
        }
        MovieEvent::Ended(Outcome::Diverged { turn }) => {
            Err(format!("Lynx movie diverged at turn {turn}"))
        }
        MovieEvent::Diverged(divergence) => Err(format!(
            "Lynx movie diverged at turn {}: {divergence:?}",
            divergence.at.turns
        )),
        MovieEvent::Refused { turn, error } => Err(format!(
            "Lynx movie refused input at turn {turn}: {error:?}"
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
        build: impl FnOnce() -> std::io::Result<LynxSession> + Send + 'static,
    ) -> Result<Self, String> {
        let options = RuntimeOptions {
            audio_device: Box::<NullAudioDevice>::default(),
            ..RuntimeOptions::default()
        };
        let (runtime, _) =
            Runtime::spawn_with(MonotonicClock::default(), None, options, move |_| build())
                .map_err(|error| format!("Lynx runtime: {error}"))?;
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
            .map_err(|error| format!("Lynx runtime: {error}"))?;
        loop {
            match self
                .runtime
                .events()
                .recv()
                .map_err(|error| format!("Lynx runtime: {error}"))?
            {
                Event::Command { tag, result } if tag == self.tag => {
                    return result.map_err(|error| match error {
                        CommandError::Movie(refusal) => format!("Lynx movie: {refusal}"),
                        error => format!("Lynx runtime: {error:?}"),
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
            .map_err(|error| format!("Lynx runtime: {error}"))
    }
}

struct Sink;

impl top_host_api::AudioSink for Sink {
    fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
}

impl top_host_api::EffectSink for Sink {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

fn run_field(session: &mut LynxSession, field: u64) -> Result<(), String> {
    let mut output = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Sink,
        effects: &mut Sink,
    };
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    if let RunOutcome::Stopped(reason) = session.run_frame(control, &mut output) {
        return Err(format!("Lynx stopped at {}", reason.cut.edge));
    }
    let rate = session.av_info();
    let state = session.state_hash().map_err(state_error)?;
    let cut = session.cut().edge;
    if let Some(digest) = session.digests() {
        println!(
            "lynx field={field} cut={cut} size={}x{} fps={}/{} vid2={:016x} aud1={:016x} state={state:016x}",
            rate.width,
            rate.height,
            rate.fps.numerator,
            rate.fps.denominator,
            digest.vid2,
            digest.aud1
        );
    } else {
        println!("lynx field={field} cut={cut} incomplete state={state:016x}");
    }
    Ok(())
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn state_error(error: top_host_api::StateError) -> String {
    format!("Lynx state or movie: {error:?}")
}

fn flush(
    session: &mut LynxSession,
    store: LynxSaveStore,
    path: Option<&Path>,
) -> Result<(), String> {
    let Some(path) = path else { return Ok(()) };
    let Some(write) = session.save_write(store).cloned() else {
        return Ok(());
    };
    let mut bytes = session.persisted_save(store).to_vec();
    for page in write.pages() {
        bytes[page.offset..page.offset + page.bytes.len()].copy_from_slice(&page.bytes);
    }
    let result = atomic_replace(path, &bytes);
    let ack = if result.is_ok() {
        WriteAck::Complete
    } else {
        WriteAck::Incomplete
    };
    assert!(session.acknowledge_save(store, write.id(), ack));
    result.map_err(|error| format!("{}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lynx_headless_uses_shared_resolver() {
        let image = [0x80, 8, 2, 0, 0, 12, b'B', b'S', b'9', b'3', 0x80, 0xfe];
        let options = ResolveOptions {
            rotation: Some(Rotation::Cw90),
            ..ResolveOptions::default()
        };
        let resolved = lynx::resolve(&image, options).unwrap();
        assert_eq!(resolved.format(), Format::Bll);
        let mut session = launch(
            &image,
            options,
            None,
            false,
            true,
            LynxInitialSaves::default(),
            None,
        )
        .unwrap();
        assert_eq!(session.av_info().width, 102);
        run_field(&mut session, 0).unwrap();
        assert!(session.digests().is_some());
        assert!(
            launch(
                &image,
                options,
                None,
                false,
                false,
                LynxInitialSaves::default(),
                None
            )
            .is_err()
        );
    }

    #[test]
    fn lynx_headless_parses_hle_boot_flag() {
        let default_opts =
            Options::parse(["cart.lnx", "1"].into_iter().map(OsString::from)).unwrap();
        assert!(!default_opts.hle_boot);
        let hle_opts = Options::parse(
            ["cart.lnx", "1", "--hle-boot"]
                .into_iter()
                .map(OsString::from),
        )
        .unwrap();
        assert!(hle_opts.hle_boot);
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
