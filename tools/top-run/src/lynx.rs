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
use top_runtime::{atomic_replace, firmware::Slot};
use top_session::{
    IntegrityClaim, LynxInitialSaves, LynxMovie, LynxSaveStore, LynxSession, WriteAck,
};

pub(super) const USAGE: &str = "top-run --lynx IMAGE FIELDS [--lynx-boot PATH] [--strict | --bll] [--format lnx|lnx2|lyx] [--geometry BANK0:BANK1[:audin]] [--rotation none|cw90|ccw90] [--model i|ii]\n  [--claim hardcore|ranked|verify] [--state-in PATH | --movie-in PATH] [--state-out PATH | --movie-out PATH] [--pad FIELD:HEX]...\n  [--eeprom PATH] [--nvram PATH] [--ram-cheat ADDRESS:VALUE]... [--rom-cheat BANK:PAGE:OFFSET:VALUE]...";

struct Options {
    image: PathBuf,
    fields: u64,
    resolve: ResolveOptions,
    boot: Option<PathBuf>,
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
        if out.load.as_ref().is_some_and(|(movie, _)| *movie)
            && (!out.pads.is_empty() || out.save.as_ref().is_some_and(|(movie, _)| *movie))
        {
            return Err("Movie playback requires its recorded input log.".into());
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
        ..LynxConfig::default()
    };
    let bios = if resolved.boot_mode() == BootMode::StockBootRom {
        let path = boot.ok_or("Pass a verified stock boot ROM with --lynx-boot PATH.")?;
        let bytes = super::firmware(Slot::LynxBoot, path)?;
        Some(LynxBoot::from_slot(Some(&bytes)).map_err(|error| error.to_string())?)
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
    let eeprom = initial(opts.eeprom.as_deref())?;
    let nvram = initial(opts.nvram.as_deref())?;
    let mut session = launch(
        &image,
        opts.resolve,
        opts.boot.as_deref(),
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
    let movie = if let Some((movie, path)) = &opts.load {
        let read = if *movie {
            super::read
        } else {
            super::state_file
        };
        let bytes = read(path)?;
        if *movie {
            let movie = LynxMovie::decode(&bytes).map_err(state_error)?;
            movie.restore_start(&mut session).map_err(state_error)?;
            Some(movie)
        } else {
            session
                .load_bytes(StateContext::File, &bytes)
                .map_err(state_error)?;
            None
        }
    } else {
        None
    };
    if opts.save.as_ref().is_some_and(|(movie, _)| *movie) {
        session.begin_movie().map_err(state_error)?;
    }
    let mut cursor = 0;
    let mut pads = opts.pads.into_iter().peekable();
    for field in 0..opts.fields {
        if let Some(movie) = &movie
            && opts.claim != Some(IntegrityClaim::Verify)
        {
            movie
                .replay_due(&mut session, &mut cursor)
                .map_err(|error| format!("Lynx replay: {error:?}"))?;
        }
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
    if let Some((movie, path)) = opts.save {
        let bytes = if movie {
            session
                .finish_movie()
                .ok_or("Lynx recording ended early.")?
                .encode()
        } else {
            session.save_bytes(StateContext::File)
        }
        .map_err(state_error)?;
        atomic_replace(&path, &bytes).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    flush(&mut session, LynxSaveStore::Eeprom, opts.eeprom.as_deref())?;
    flush(&mut session, LynxSaveStore::Nvram, opts.nvram.as_deref())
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
                LynxInitialSaves::default(),
                None
            )
            .is_err()
        );
    }
}
