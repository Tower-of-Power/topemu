// SPDX-License-Identifier: MPL-2.0
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fs::{File, create_dir_all};
use std::io::{BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use top_music::{
    Song, compiler,
    driver::{DAC_TAIL, Tick, Write},
    format::load_song,
    render::{MdChannel, Options, RATE, Renderer, resample_44100, wav},
};

const USAGE: &str = "Usage:
  top-music render <song.topsong> -o out.wav [--subsong N] [--loops N]
                   [--fade-ms N] [--rate 48000|44100] [--stems DIR]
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

fn render(song: &Song, mut args: impl Iterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let mut output = None;
    let mut stems = None;
    let mut subsong = 0;
    let mut options = Options::default();
    let mut rate = wav::Rate::default();
    while let Some(arg) = args.next() {
        let value = args
            .next()
            .ok_or_else(|| format!("missing value for {}", arg.to_string_lossy()))?;
        match arg.to_str() {
            Some("-o") => output = Some(PathBuf::from(value)),
            Some("--stems") => stems = Some(PathBuf::from(value)),
            Some("--subsong") => subsong = numeric(&arg, &value)?,
            Some("--loops") => options.loops = numeric(&arg, &value)?,
            Some("--fade-ms") => {
                let ms: u64 = numeric(&arg, &value)?;
                options.fade_samples = ms
                    .checked_mul(u64::from(RATE / 1_000))
                    .ok_or("fade is too long")?;
            }
            Some("--rate") => {
                rate = match value.to_str() {
                    Some("48000") => wav::Rate::Hz48000,
                    Some("44100") => wav::Rate::Hz44100,
                    _ => return Err("--rate must be 48000 or 44100".into()),
                };
            }
            _ => return Err(format!("unknown option {}", arg.to_string_lossy()).into()),
        }
    }

    let output = output.ok_or("render requires -o out.wav")?;
    let renderer = Renderer::new(song, subsong, options)?;
    let format = wav::Format {
        rate,
        render_profile: song.render_profile,
        engine: song.engine,
    };
    format.validate_frame_count(rate.output_count(renderer.frame_count()))?;
    if let Some(dir) = &stems {
        create_dir_all(dir)?;
        let parent = output
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let stem_dir = dir.canonicalize()?;
        if parent.canonicalize()? == stem_dir
            && STEMS
                .iter()
                .any(|(name, _)| output.file_name() == Some(OsStr::new(&format!("{name}.wav"))))
        {
            return Err("mix path overlaps a stem output".into());
        }
    }
    write_output(&output, &renderer, format, None)?;
    if let Some(dir) = stems {
        for (name, channel) in STEMS {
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
    channel: Option<MdChannel>,
) -> Result<(), Box<dyn Error>> {
    let frames = renderer.render(channel)?;
    let frames = match format.rate {
        wav::Rate::Hz48000 => frames,
        wav::Rate::Hz44100 => resample_44100(&frames),
    };
    let write = || -> std::io::Result<()> {
        let mut out = BufWriter::new(File::create(path)?);
        format.write(&mut out, &frames)?;
        out.flush()
    };
    write().map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(())
}

fn check(song: &Song) -> ExitCode {
    let mut status = ExitCode::SUCCESS;
    for index in 0..song.subsongs.len() {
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
    let Some(command @ ("render" | "check")) = command.as_deref().and_then(OsStr::to_str) else {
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
        render(&song, args)?;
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
