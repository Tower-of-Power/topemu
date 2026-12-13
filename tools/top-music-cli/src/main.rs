// SPDX-License-Identifier: MPL-2.0
use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fs::{self, create_dir_all};
use std::io::{self, BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use top_music::{
    RenderProfile, Song, System, compiler,
    driver::{DAC_TAIL, Tick, Write},
    format::load_song,
    render::{
        Channel, MdChannel, Options, OutputSource, RATE, Renderer, SmsChannel, resample_44100, wav,
    },
    rom, vgm,
};

const USAGE: &str = "Usage:
  top-music render <song.topsong> -o out.wav [--subsong N] [--loops N]
                   [--fade-ms N] [--rate 48000|44100] [--stems DIR]
  top-music export <song.topsong> (--vgm out.vgm | --vgz out.vgz) [--subsong N]
  top-music export <song.topsong> --rom out.bin [--subsong N] [--region ntsc|pal]
  top-music export <song.topsong> --package DIR [--subsong N]  (DIR must not exist)
                   [--region ntsc|pal] [--host-reserve N]
  top-music check <song.topsong>";

const STEMS: [(&str, MdChannel); 11] = [
    ("fm1", MdChannel::Fm1),
    ("fm2", MdChannel::Fm2),
    ("fm3", MdChannel::Fm3),
    ("fm4", MdChannel::Fm4),
    ("fm5", MdChannel::Fm5),
    ("fm6", MdChannel::Fm6),
    ("dac", MdChannel::Dac),
    ("psg1", MdChannel::Psg1),
    ("psg2", MdChannel::Psg2),
    ("psg3", MdChannel::Psg3),
    ("noise", MdChannel::Noise),
];

fn stems_for(song: &Song) -> Vec<(&'static str, Channel)> {
    use top_music::{Expansion, render::ExpansionChannel};
    let target = song.target;
    if target == System::Md {
        let mut stems: Vec<_> = STEMS
            .into_iter()
            .map(|(name, source)| (name, Channel::Md(source)))
            .collect();
        match song.expansion {
            Expansion::MegaCd => stems.extend(
                [
                    "pcm1", "pcm2", "pcm3", "pcm4", "pcm5", "pcm6", "pcm7", "pcm8",
                ]
                .into_iter()
                .zip(0..)
                .map(|(name, n)| (name, Channel::Expansion(ExpansionChannel::Pcm(n)))),
            ),
            Expansion::X32 => stems.extend([
                ("pwm-l", Channel::Expansion(ExpansionChannel::PwmLeft)),
                ("pwm-r", Channel::Expansion(ExpansionChannel::PwmRight)),
            ]),
            Expansion::None => (),
        }
        return stems;
    }
    let mut stems = ["psg1", "psg2", "psg3", "noise"]
        .into_iter()
        .zip(0..)
        .map(|(name, index)| (name, Channel::Sms(SmsChannel::Psg(index))))
        .collect::<Vec<_>>();
    if target.has_opll() {
        let n = if target == System::SmsFmRhythm { 6 } else { 9 };
        stems.extend(
            [
                "fm1", "fm2", "fm3", "fm4", "fm5", "fm6", "fm7", "fm8", "fm9",
            ]
            .into_iter()
            .take(n)
            .zip(0..)
            .map(|(name, index)| {
                (
                    name,
                    Channel::Sms(SmsChannel::Fm(OutputSource::Melody(index))),
                )
            }),
        );
    }
    if target == System::SmsFmRhythm {
        stems.extend(
            ["bass-drum", "snare", "tom", "cymbal", "hi-hat"]
                .into_iter()
                .zip(0..)
                .map(|(name, index)| {
                    (
                        name,
                        Channel::Sms(SmsChannel::Fm(OutputSource::Rhythm(index))),
                    )
                }),
        );
    }
    stems
}

fn numeric<T: std::str::FromStr>(arg: &OsStr, value: &OsStr) -> Result<T, String> {
    value
        .to_str()
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| {
            format!(
                "invalid {} value: {}",
                arg.to_string_lossy(),
                value.to_string_lossy()
            )
        })
}

fn options<'a>(
    mut args: impl Iterator<Item = OsString>,
    allowed: &[&'a str],
) -> Result<BTreeMap<&'a str, OsString>, String> {
    let mut options = BTreeMap::new();
    while let Some(arg) = args.next() {
        let Some(&flag) = allowed.iter().find(|&&flag| arg == flag) else {
            return Err(format!("unknown option {}", arg.to_string_lossy()));
        };
        if options.contains_key(flag) {
            return Err(format!("duplicate option {flag}"));
        }
        let value = args
            .next()
            .ok_or_else(|| format!("missing value for {flag}"))?;
        options.insert(flag, value);
    }
    Ok(options)
}

fn numeric_option<T: std::str::FromStr>(
    flags: &BTreeMap<&str, OsString>,
    flag: &str,
) -> Result<Option<T>, String> {
    flags
        .get(flag)
        .map(|value| numeric(OsStr::new(flag), value))
        .transpose()
}

fn render(song: &Song, args: impl Iterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let flags = options(
        args,
        &[
            "-o",
            "--stems",
            "--subsong",
            "--loops",
            "--fade-ms",
            "--rate",
        ],
    )?;
    let output = PathBuf::from(flags.get("-o").ok_or("render requires -o out.wav")?);
    let stems = flags.get("--stems").map(PathBuf::from);
    let subsong = numeric_option(&flags, "--subsong")?.unwrap_or_default();
    let options = Options {
        loops: numeric_option(&flags, "--loops")?.unwrap_or(std::num::NonZeroU32::MIN),
        fade_samples: numeric_option::<u64>(&flags, "--fade-ms")?
            .unwrap_or_default()
            .checked_mul(u64::from(RATE / 1_000))
            .ok_or("fade is too long")?,
        ..Options::default()
    };
    let rate = match flags.get("--rate") {
        None => wav::Rate::default(),
        Some(value) if value == "48000" => wav::Rate::Hz48000,
        Some(value) if value == "44100" => wav::Rate::Hz44100,
        _ => return Err("--rate must be 48000 or 44100".into()),
    };

    let renderer = Renderer::new(song, subsong, options)?;
    let format = wav::Format {
        rate,
        render_profile: song.render_profile,
        engine: song.engine,
    };
    format.validate_frame_count(rate.output_count(renderer.frame_count()))?;
    let channels = stems_for(song);
    if let Some(dir) = &stems {
        create_dir_all(dir)?;
        let stem_dir = dir.canonicalize()?;
        if parent_directory(&output).canonicalize()? == stem_dir
            && channels
                .iter()
                .any(|(name, _)| output.file_name() == Some(OsStr::new(&format!("{name}.wav"))))
        {
            return Err("mix path overlaps a stem output".into());
        }
    }
    write_output(&output, &renderer, format, None)?;
    if let Some(dir) = stems {
        for (name, channel) in channels {
            write_output(
                &dir.join(format!("{name}.wav")),
                &renderer,
                format,
                Some(channel),
            )?;
        }
    }
    Ok(())
}

fn write_output(
    path: &Path,
    renderer: &Renderer,
    format: wav::Format,
    channel: Option<Channel>,
) -> Result<(), Box<dyn Error>> {
    let frames = renderer.render_source(channel)?;
    let frames = match format.rate {
        wav::Rate::Hz48000 => frames,
        wav::Rate::Hz44100 => resample_44100(&frames),
    };
    write_atomic(path, |out| format.write(out, &frames))
}

fn export(song: &Song, args: impl Iterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let flags = options(
        args,
        &[
            "--vgm",
            "--vgz",
            "--rom",
            "--package",
            "--subsong",
            "--region",
            "--host-reserve",
        ],
    )?;
    let subsong = numeric_option(&flags, "--subsong")?.unwrap_or_default();
    let region = match flags.get("--region").map(OsString::as_os_str) {
        None => None,
        Some(value) if value == "ntsc" => Some(RenderProfile::Ntsc),
        Some(value) if value == "pal" => Some(RenderProfile::Pal),
        _ => return Err("--region must be ntsc or pal".into()),
    };
    if let Some(path) = flags.get("--package") {
        if ["--vgm", "--vgz", "--rom"]
            .iter()
            .any(|flag| flags.contains_key(flag))
        {
            return Err("choose one output format".into());
        }
        let host_reserve = numeric_option(&flags, "--host-reserve")?.unwrap_or_default();
        let path = Path::new(path);
        if path.symlink_metadata().is_ok() {
            return Err(format!("package directory already exists: {}", path.display()).into());
        }
        let package =
            rom::package::export(song, subsong, region, compiler::Options { host_reserve })?;
        let stage = tempfile::tempdir_in(parent_directory(path))?;
        for (name, bytes) in package {
            fs::write(stage.path().join(name), bytes)?;
        }
        fs::rename(stage.path(), path).map_err(|error| format!("{}: {error}", path.display()))?;
        return Ok(());
    }
    if flags.contains_key("--host-reserve") {
        return Err("--host-reserve requires --package".into());
    }
    let (path, bytes) = match (flags.get("--vgm"), flags.get("--vgz"), flags.get("--rom")) {
        (Some(path), None, None) if region.is_none() => {
            (path, vgm::export(song, subsong, vgm::Format::Vgm)?)
        }
        (None, Some(path), None) if region.is_none() => {
            (path, vgm::export(song, subsong, vgm::Format::Vgz)?)
        }
        (None, None, Some(path)) => (path, rom::export(song, subsong, region)?),
        (Some(_), None, None) | (None, Some(_), None) => {
            return Err("--region requires --rom or --package".into());
        }
        _ => return Err("export requires exactly one of --vgm, --vgz, --rom or --package".into()),
    };
    write_atomic(Path::new(path), |out| out.write_all(&bytes))
}

fn parent_directory(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn write_atomic(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<&mut fs::File>) -> io::Result<()>,
) -> Result<(), Box<dyn Error>> {
    let publish = || -> io::Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(parent_directory(path))?;
        {
            let mut out = BufWriter::new(file.as_file_mut());
            write(&mut out)?;
            out.flush()?;
        }
        match fs::metadata(path) {
            Ok(existing) => file.as_file().set_permissions(existing.permissions())?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    };
    publish().map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(())
}

fn check(song: &Song) -> ExitCode {
    let mut status = ExitCode::SUCCESS;
    for index in 0..song.subsongs.len() {
        if song.target != System::Md {
            match compiler::sms::compile(song, index, compiler::Options::default()) {
                Ok(compiled) => {
                    let peak = compiled.fields.iter().map(Vec::len).max().unwrap_or(0);
                    let capacity = compiler::sms::capacity(compiled.profile);
                    println!("subsong {index}");
                    println!("  budget: {peak}/{capacity} peak sound strobes per field");
                    println!("  conflicts: none");
                    match compiled.loop_field {
                        Some(field) => println!("  loop point: field {field}"),
                        None => println!("  loop point: none"),
                    }
                }
                Err(error) => {
                    eprintln!("subsong {index}: {error}");
                    status = ExitCode::FAILURE;
                }
            }
            continue;
        }
        match compiler::compile(song, index, compiler::Options::default()) {
            Ok(compiled) => {
                let driver = compiled.driver;
                let peak = driver
                    .ticks()
                    .iter()
                    .map(|tick| match tick {
                        Tick::Plain(writes) => writes.len().max(1),
                        Tick::Dac(slots) => slots
                            .iter()
                            .filter(|slot| slot.companion != Write::Idle)
                            .count(),
                    })
                    .max()
                    .unwrap_or(0);
                let capacity = driver.slot_capacity();
                println!("subsong {index}");
                if driver.uses_dac() {
                    println!(
                        "  budget: {capacity} DAC slots per field, {peak}/{} peak companion writes",
                        capacity.saturating_sub(DAC_TAIL)
                    );
                } else {
                    println!("  budget: {peak}/{capacity} peak plain slots per field");
                }
                println!("  conflicts: none");
                match driver.loop_tick() {
                    Some(field) => println!("  loop point: field {field}"),
                    None => println!("  loop point: none"),
                }
            }
            Err(error) => {
                eprintln!("subsong {index}: {error}");
                status = ExitCode::FAILURE;
            }
        }
    }
    status
}

fn run() -> Result<ExitCode, Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let command = args.next();
    if command.as_deref() == Some(OsStr::new("--help")) {
        println!("{USAGE}");
        return Ok(ExitCode::SUCCESS);
    }
    let Some(command @ ("render" | "export" | "check")) =
        command.as_deref().and_then(OsStr::to_str)
    else {
        return Err(USAGE.into());
    };
    let input = args.next().ok_or(USAGE)?;
    if input == "--help" {
        println!("{USAGE}");
        return Ok(ExitCode::SUCCESS);
    }
    let input = Path::new(&input);
    let song = load_song(input).map_err(|error| format!("{}: {error}", input.display()))?;
    if command == "check" {
        if args.next().is_some() {
            return Err(USAGE.into());
        }
        Ok(check(&song))
    } else {
        if command == "render" {
            render(&song, args)?;
        } else {
            export(&song, args)?;
        }
        Ok(ExitCode::SUCCESS)
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(status) => status,
        Err(error) => {
            eprintln!("top-music: {error}");
            ExitCode::FAILURE
        }
    }
}
