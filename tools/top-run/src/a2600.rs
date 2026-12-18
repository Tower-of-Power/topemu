// SPDX-License-Identifier: MPL-2.0
//! Headless Atari 2600 runner: resolve the cartridge with the shared
//! `top_cart::a2600` resolver, power on an `A2600Session` and print one line
//! of canonical digests per detected field (ADR-0020).
use std::{
    ffi::OsString,
    fs,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use top_core::{
    a2600::{BootBanks, Config, Controller, EEPROM_LEN, Scheme, VideoStandard},
    cartridge::a2600::{self, MapperSource},
};
use top_host_api::{
    AudioSink, CoreSession, EffectSink, ExecutionPhase, FrameOutputs, HostEvent, HostEventKind,
    RunControl, RunOutcome, VideoOut,
};
use top_session::{A2600Session, A2600Settings, Layout, Window, WriteAck};

pub(super) const USAGE: &str = "top-run --a2600 IMAGE FIELDS [--scheme ID] [--pal | --secam] [--left DEVICE] [--right DEVICE] [--seed N] [--seeded-banks] [--eeprom-in PATH] [--eeprom-out PATH] [--pad FIELD:PORT:HEX]... [--ram-cheat ADDRESS:VALUE]... [--rom-cheat OFFSET:VALUE]...\n  DEVICE: nothing joystick paddles driving keypad booster-grip sega-pad joystick-2b-plus savekey atarivox";

struct Pad {
    field: u64,
    port: u32,
    buttons: u16,
}

struct Options {
    image: PathBuf,
    fields: u64,
    scheme: Option<Scheme>,
    standard: Option<VideoStandard>,
    controllers: [Controller; 2],
    seed: Option<u64>,
    seeded_banks: bool,
    eeprom_in: Option<PathBuf>,
    eeprom_out: Option<PathBuf>,
    pads: Vec<Pad>,
    ram: Vec<top_cheats::Patch>,
    rom: Vec<top_cheats::Patch>,
}

fn device(name: &str) -> Option<Controller> {
    Some(match name {
        "nothing" => Controller::Disconnected,
        "joystick" => Controller::Joystick,
        "paddles" => Controller::Paddles,
        "driving" => Controller::Driving,
        "keypad" => Controller::Keypad,
        "booster-grip" => Controller::BoosterGrip,
        "sega-pad" => Controller::SegaPad,
        "joystick-2b-plus" => Controller::Joy2BPlus,
        "savekey" => Controller::SaveKey,
        "atarivox" => Controller::AtariVox,
        _ => return None,
    })
}

fn pad(text: &str) -> Option<Pad> {
    let mut parts = text.split(':');
    let pad = Pad {
        field: parts.next()?.parse().ok()?,
        port: parts.next()?.parse().ok()?,
        buttons: u16::from_str_radix(parts.next()?, 16).ok()?,
    };
    (parts.next().is_none() && pad.port < 2).then_some(pad)
}

fn cheat(kind: top_cheats::Kind, text: &str) -> Result<top_cheats::Patch, String> {
    let patch = top_cheats::decode(top_cheats::System::Atari2600, kind, text)
        .map_err(|error| format!("cheat {text}: {error}"))?;
    top_cheats::validate(top_cheats::System::Atari2600, patch)
        .map_err(|error| format!("cheat {text}: {error}"))?;
    Ok(patch)
}

impl Options {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let text = |arg: Option<OsString>| {
            arg.and_then(|arg| arg.into_string().ok())
                .ok_or_else(|| USAGE.to_string())
        };
        let mut out = Self {
            image: args.next().ok_or(USAGE)?.into(),
            fields: text(args.next())?.parse().map_err(|_| USAGE.to_string())?,
            scheme: None,
            standard: None,
            controllers: [Controller::Joystick; 2],
            seed: None,
            seeded_banks: false,
            eeprom_in: None,
            eeprom_out: None,
            pads: Vec::new(),
            ram: Vec::new(),
            rom: Vec::new(),
        };
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--scheme") => {
                    let id = text(args.next())?;
                    out.scheme = Some(Scheme::from_id(&id).ok_or(format!("unknown scheme {id}"))?);
                }
                Some("--pal") => out.standard = Some(VideoStandard::Pal),
                Some("--secam") => out.standard = Some(VideoStandard::Secam),
                Some("--left") => out.controllers[0] = device(&text(args.next())?).ok_or(USAGE)?,
                Some("--right") => out.controllers[1] = device(&text(args.next())?).ok_or(USAGE)?,
                Some("--seed") => out.seed = Some(text(args.next())?.parse().map_err(|_| USAGE)?),
                Some("--seeded-banks") => out.seeded_banks = true,
                Some("--eeprom-in") => out.eeprom_in = Some(text(args.next())?.into()),
                Some("--eeprom-out") => out.eeprom_out = Some(text(args.next())?.into()),
                Some("--pad") => {
                    let pad = pad(&text(args.next())?).ok_or("expected --pad FIELD:PORT:HEX")?;
                    out.pads.push(pad);
                }
                Some("--ram-cheat") => {
                    out.ram
                        .push(cheat(top_cheats::Kind::Ram, &text(args.next())?)?);
                }
                Some("--rom-cheat") => {
                    out.rom
                        .push(cheat(top_cheats::Kind::Rom, &text(args.next())?)?);
                }
                _ => return Err(USAGE.into()),
            }
        }
        if out.fields == 0 {
            return Err("FIELDS must be at least 1".into());
        }
        if out.pads.iter().any(|pad| pad.field >= out.fields) {
            return Err("every --pad FIELD must fall within the run".into());
        }
        if out.eeprom_out.is_some()
            && !matches!(
                out.controllers[1],
                Controller::SaveKey | Controller::AtariVox
            )
        {
            return Err("--eeprom-out needs --right savekey or --right atarivox".into());
        }
        out.pads.sort_by_key(|pad| pad.field);
        Ok(out)
    }
}

/// The television standard a catalogue console column names, if it is certain.
fn catalogue_standard(console: &str) -> Option<VideoStandard> {
    if console.ends_with('?') {
        return None;
    }
    // PAL-60 keeps PAL clocks and colours, NTSC-50 keeps NTSC's.
    match console {
        "NTSC" | "NTSC50" => Some(VideoStandard::Ntsc),
        "PAL" | "PAL60" => Some(VideoStandard::Pal),
        "SECAM" => Some(VideoStandard::Secam),
        _ => None,
    }
}

/// The raster class a catalogue display-format column names, if it is certain.
fn catalogue_layout(display: &str) -> Option<Layout> {
    match display {
        "NTSC" | "PAL60" => Some(Layout::Hz60),
        "PAL" | "SECAM" | "NTSC50" => Some(Layout::Hz50),
        _ => None,
    }
}

#[derive(Default)]
struct Sink {
    effects: usize,
}

impl AudioSink for Sink {
    fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
}

impl EffectSink for Sink {
    fn stage(&mut self, _: top_host_api::Effect) {
        self.effects += 1;
    }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|err| format!("{}: {err}", path.display()))
}

pub(super) fn dispatch(args: impl Iterator<Item = OsString>) -> Result<(), String> {
    for line in run(&Options::parse(args)?)? {
        println!("{line}");
    }
    Ok(())
}

/// Resolve the image and power the console on with the options' cheats.
fn power_on(opts: &Options) -> Result<A2600Session, String> {
    let mut image = read(&opts.image)?;
    let extension = opts.image.extension().and_then(|ext| ext.to_str());
    let resolution = a2600::resolve(&image, extension, opts.scheme)
        .map_err(|error| format!("{}: {error}", opts.image.display()))?;
    let source = match resolution.source {
        MapperSource::Explicit => "explicit",
        MapperSource::Catalogue => "catalogue",
        MapperSource::Extension => "file extension",
        MapperSource::Signature => "signature",
        MapperSource::Size => "size",
    };
    eprintln!("scheme {:?} ({source})", resolution.scheme);
    if resolution.conflicting_hints {
        eprintln!("note: mapper hints disagree; the first source in the ADR order won");
    }
    let known = resolution
        .catalogue
        .and_then(|row| catalogue_standard(row.console));
    let standard = opts.standard.or(known).unwrap_or(VideoStandard::Ntsc);
    let mut config = Config {
        standard,
        scheme: resolution.scheme,
        controllers: opts.controllers,
        boot_banks: if opts.seeded_banks {
            BootBanks::Seeded
        } else {
            BootBanks::Documented
        },
        ..Config::default()
    };
    if let Some(seed) = opts.seed {
        config.seed = seed;
    }
    let rom_cheats = top_cheats::Patches::from_patches(opts.rom.iter().copied());
    let eeprom = opts
        .eeprom_in
        .as_deref()
        .map(read)
        .transpose()?
        .map(|bytes| {
            if bytes.len() == EEPROM_LEN {
                Ok(bytes.into_boxed_slice())
            } else {
                Err(format!("an EEPROM image is {EEPROM_LEN} bytes"))
            }
        })
        .transpose()?;
    config.eeprom_slot = eeprom.is_some() || opts.eeprom_out.is_some();
    let mut settings = A2600Settings {
        catalogue_window: resolution
            .catalogue
            .and_then(|row| Window::from_catalogue(row.visible_window)),
        forced_standard: opts.standard.is_some() && known.is_some_and(|known| known != standard),
        layout: resolution
            .catalogue
            .and_then(|row| catalogue_layout(row.display)),
        ..A2600Settings::new(config)
    };
    // Patch and record in one step, so the integrity report cannot miss it.
    let patched = settings.patch_rom(&mut image, &rom_cheats);
    if !opts.rom.is_empty() && patched == 0 {
        return Err("no --rom-cheat changed the image: every offset is past its end or already holds the value".into());
    }
    let mut session =
        A2600Session::new(settings, image.into_boxed_slice(), eeprom, NonZeroU64::MIN)
            .map_err(|error| error.to_string())?;
    session.set_cheats(top_cheats::Patches::from_patches(opts.ram.iter().copied()));
    Ok(session)
}

/// Run the console and return one report line per field.
fn run(opts: &Options) -> Result<Vec<String>, String> {
    let mut session = power_on(opts)?;
    let mut report = Vec::new();
    let mut pads = opts.pads.iter().peekable();
    for index in 0..opts.fields {
        while let Some(pad) = pads.next_if(|pad| pad.field == index) {
            session
                .push_event(HostEvent {
                    at: None,
                    kind: HostEventKind::Pad {
                        port: pad.port,
                        buttons: pad.buttons,
                    },
                })
                .map_err(|error| format!("field {index}: pad refused: {error:?}"))?;
        }
        let mut sink = Sink::default();
        let mut effects = Sink::default();
        let (outcome, field) = {
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut sink,
                effects: &mut effects,
            };
            let outcome = session.run_frame(
                RunControl {
                    video: true,
                    audio: true,
                    audio_never_needed: false,
                    phase: ExecutionPhase::Retained,
                },
                &mut out,
            );
            let field = match &out.video {
                VideoOut::Software(frame) => frame.field.copied(),
                _ => None,
            };
            (outcome, field)
        };
        if outcome != RunOutcome::FrameDone {
            return Err(format!("field {index}: {outcome:?}"));
        }
        let info = field.ok_or_else(|| format!("field {index}: no picture"))?;
        let digests = session.digests();
        report.push(format!(
            "{index} {}..{} lines={} video={} audio={} aligned={}",
            info.start.edge,
            info.end.edge,
            (info.end.edge - info.start.edge) / top_core::a2600::LINE_TICKS,
            digests.map_or_else(|| "-".into(), |d| format!("{:016x}", d.vid2)),
            digests.map_or_else(|| "-".into(), |d| format!("{:016x}", d.aud1)),
            info.aligned,
        ));
    }
    if let Some(path) = &opts.eeprom_out {
        while let Some(write) = session.save_write().cloned() {
            session.acknowledge_save(write.id(), WriteAck::Complete);
        }
        let bytes = session
            .persisted_eeprom()
            .ok_or("this console has no EEPROM to write")?;
        fs::write(path, bytes).map_err(|err| format!("{}: {err}", path.display()))?;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(code: &[u8]) -> Vec<u8> {
        let mut image = vec![0xea; 4096];
        image[..code.len()].copy_from_slice(code);
        image[0xffc..0xffe].copy_from_slice(&0xf000_u16.to_le_bytes());
        image
    }

    fn args(path: &Path, rest: &[&str]) -> Options {
        let mut all = vec![OsString::from(path), OsString::from("2")];
        all.extend(rest.iter().map(OsString::from));
        Options::parse(all.into_iter()).unwrap()
    }

    #[test]
    fn a_program_without_sync_reports_ceiling_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("jam.a26");
        fs::write(&path, image(&[0x02])).unwrap();
        let report = run(&args(&path, &[])).unwrap();
        assert_eq!(report.len(), 2);
        for line in &report {
            assert!(line.contains("lines=67"), "{line}");
        }
        // The same run twice gives the same digests.
        assert_eq!(report, run(&args(&path, &[])).unwrap());
    }

    #[test]
    fn rom_and_ram_cheats_and_flags_are_applied_and_validated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cheat.a26");
        // Background colour $5A, then a jam: the cheat turns it into $A5.
        fs::write(&path, image(&[0xa9, 0x5a, 0x85, 0x09, 0x02])).unwrap();
        let plain = run(&args(&path, &[])).unwrap();
        let patched = run(&args(&path, &["--rom-cheat", "1:A5", "--seeded-banks"])).unwrap();
        assert_ne!(plain, patched);
        assert_eq!(patched.len(), 2);
        let pal = run(&args(&path, &["--pal", "--right", "paddles"])).unwrap();
        assert_ne!(plain, pal);
        for bad in [
            vec!["--ram-cheat", "7F:00"],
            vec!["--rom-cheat", "zz:00"],
            vec!["--pad", "0:3:1"],
            vec!["--left", "toaster"],
            vec!["--scheme", "nope"],
        ] {
            let mut all = vec![OsString::from(&path), OsString::from("1")];
            all.extend(bad.iter().map(OsString::from));
            assert!(Options::parse(all.into_iter()).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_savekey_image_is_written_back_through_the_confirmed_store() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("jam.a26");
        fs::write(&path, image(&[0x02])).unwrap();
        let out = dir.path().join("key.bin");
        let out_text = out.to_str().unwrap();
        run(&args(
            &path,
            &["--right", "savekey", "--eeprom-out", out_text],
        ))
        .unwrap();
        assert_eq!(fs::read(&out).unwrap(), vec![0xff; EEPROM_LEN]);
        // A wrong-sized input is refused.
        let short = dir.path().join("short.bin");
        fs::write(&short, [0; 3]).unwrap();
        let short_text = short.to_str().unwrap();
        assert!(
            run(&args(
                &path,
                &["--right", "savekey", "--eeprom-in", short_text]
            ))
            .is_err()
        );
    }
}
