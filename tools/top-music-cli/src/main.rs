// SPDX-License-Identifier: MPL-2.0
use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fs::{self, create_dir_all};
use std::io::{self, BufWriter, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use top_music::{
    Id, Instrument, RenderProfile, Song, System, compiler,
    driver::{DAC_TAIL, Tick, Write},
    echo,
    format::load_song,
    midi::{ExportOptions as MidiExportOptions, ImportOptions},
    patch::{PatchFormat, Y12Metadata},
    render::{
        Channel, GbChannel, LynxChannel, MdChannel, NeoGeoChannel, NgcdChannel, Options,
        OutputSource, RATE, Renderer, SmsChannel, TiaChannel, resample_44100, wav,
    },
    rom, vgm, xgm,
};

const USAGE: &str = "Usage:
  top-music render <song.topsong> -o out.wav [--subsong N] [--loops N]
                   [--fade-ms N] [--rate 48000|44100] [--stems DIR]
  top-music export <song.topsong> (--vgm out.vgm | --vgz out.vgz) [--subsong N]
  top-music export <song.topsong> --rom out.bin [--subsong N] [--region ntsc|pal]
  top-music export <song.topsong> --package DIR [--subsong N]  (DIR must not exist)
                   [--region ntsc|pal] [--host-reserve N]
  top-music export <song.topsong> --midi out.mid [--subsong N] [--loops N]
  top-music export <song.topsong> (--xgm out.xgm | --xgz out.xgz | --xgm2 out.xgm)
                   [--subsong N]
  top-music export <song.topsong> --echo DIR [--subsong N] [--echo-pcm-rate HZ]
                   (DIR must not exist)
  top-music import-midi <in.mid> -o out.topsong
                   [--target md|sms|gg|sg1000|sms-fm|sms-fm-rhythm|ngcd|neogeo|a2600|a7800|ngp|lynx|gb]
                   [--profile ntsc|pal|sms-ntsc|sms-pal|sms-fm-ntsc|gg-ntsc|sg-ntsc|ngcd-v1|neogeo-mvs-v1|neogeo-aes-v1|a2600-ntsc|a2600-pal|a7800-ntsc|a7800-pal|ngp-v1|lynx1-v1|lynx2-v1|gb-dmg-v1|gb-cgb-v1]
                   [--speed N] [--rows N]
  top-music patch export <song.topsong> --instrument ID -o out.(tfi|vgi|eif|y12)
                   [--name S] [--dumper S] [--game S]
  top-music patch import <in.(tfi|vgi|eif|y12)> <song.topsong> -o out.topsong
                   [--instrument ID]
  top-music check <song.topsong>";

const EXPORT_FORMATS: [&str; 9] = [
    "--vgm",
    "--vgz",
    "--rom",
    "--package",
    "--midi",
    "--xgm",
    "--xgz",
    "--xgm2",
    "--echo",
];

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

#[allow(clippy::too_many_lines)] // Keep the per-system stem catalog together.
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
    if target == System::Ngcd {
        return vec![
            ("fm1", Channel::Ngcd(NgcdChannel::Fm(0))),
            ("fm2", Channel::Ngcd(NgcdChannel::Fm(1))),
            ("fm3", Channel::Ngcd(NgcdChannel::Fm(2))),
            ("fm4", Channel::Ngcd(NgcdChannel::Fm(3))),
            ("ssg1", Channel::Ngcd(NgcdChannel::Ssg(0))),
            ("ssg2", Channel::Ngcd(NgcdChannel::Ssg(1))),
            ("ssg3", Channel::Ngcd(NgcdChannel::Ssg(2))),
            ("adpcm-a1", Channel::Ngcd(NgcdChannel::AdpcmA(0))),
            ("adpcm-a2", Channel::Ngcd(NgcdChannel::AdpcmA(1))),
            ("adpcm-a3", Channel::Ngcd(NgcdChannel::AdpcmA(2))),
            ("adpcm-a4", Channel::Ngcd(NgcdChannel::AdpcmA(3))),
            ("adpcm-a5", Channel::Ngcd(NgcdChannel::AdpcmA(4))),
            ("adpcm-a6", Channel::Ngcd(NgcdChannel::AdpcmA(5))),
        ];
    }
    if target == System::NeoGeo {
        return vec![
            ("fm1", Channel::NeoGeo(NeoGeoChannel::Fm(0))),
            ("fm2", Channel::NeoGeo(NeoGeoChannel::Fm(1))),
            ("fm3", Channel::NeoGeo(NeoGeoChannel::Fm(2))),
            ("fm4", Channel::NeoGeo(NeoGeoChannel::Fm(3))),
            ("ssg1", Channel::NeoGeo(NeoGeoChannel::Ssg(0))),
            ("ssg2", Channel::NeoGeo(NeoGeoChannel::Ssg(1))),
            ("ssg3", Channel::NeoGeo(NeoGeoChannel::Ssg(2))),
            ("adpcm-a1", Channel::NeoGeo(NeoGeoChannel::AdpcmA(0))),
            ("adpcm-a2", Channel::NeoGeo(NeoGeoChannel::AdpcmA(1))),
            ("adpcm-a3", Channel::NeoGeo(NeoGeoChannel::AdpcmA(2))),
            ("adpcm-a4", Channel::NeoGeo(NeoGeoChannel::AdpcmA(3))),
            ("adpcm-a5", Channel::NeoGeo(NeoGeoChannel::AdpcmA(4))),
            ("adpcm-a6", Channel::NeoGeo(NeoGeoChannel::AdpcmA(5))),
            ("adpcm-b", Channel::NeoGeo(NeoGeoChannel::AdpcmB)),
        ];
    }
    if target == System::A7800 {
        return ["tia0", "tia1", "pokey1", "pokey2", "pokey3", "pokey4"]
            .into_iter()
            .zip(0..)
            .map(|(name, column)| (name, Channel::A7800(column)))
            .collect();
    }
    if target == System::A2600 {
        return vec![
            ("aud0", Channel::Tia(TiaChannel::Tia0)),
            ("aud1", Channel::Tia(TiaChannel::Tia1)),
        ];
    }
    if target == System::Ngp {
        return Vec::new();
    }
    if target == System::Lynx {
        return vec![
            ("aud0", Channel::Lynx(LynxChannel::Aud0)),
            ("aud1", Channel::Lynx(LynxChannel::Aud1)),
            ("aud2", Channel::Lynx(LynxChannel::Aud2)),
            ("aud3", Channel::Lynx(LynxChannel::Aud3)),
        ];
    }
    if target == System::Gb {
        return vec![
            ("pulse1", Channel::Gb(GbChannel::Pulse1)),
            ("pulse2", Channel::Gb(GbChannel::Pulse2)),
            ("wave", Channel::Gb(GbChannel::Wave)),
            ("noise", Channel::Gb(GbChannel::Noise)),
        ];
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
    if stems.is_some() && song.target == System::Ngp {
        return Err("per-voice stems are not supported for Neo Geo Pocket".into());
    }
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
            "--midi",
            "--xgm",
            "--xgz",
            "--xgm2",
            "--echo",
            "--subsong",
            "--region",
            "--host-reserve",
            "--loops",
            "--echo-pcm-rate",
        ],
    )?;
    let subsong = numeric_option(&flags, "--subsong")?.unwrap_or_default();
    let region = match flags.get("--region").map(OsString::as_os_str) {
        None => None,
        Some(value) if value == "ntsc" => Some(RenderProfile::Ntsc),
        Some(value) if value == "pal" => Some(RenderProfile::Pal),
        _ => return Err("--region must be ntsc or pal".into()),
    };
    validate_export_flags(&flags, region)?;
    if let Some(path) = flags.get("--package") {
        let host_reserve = numeric_option(&flags, "--host-reserve")?.unwrap_or_default();
        let path = Path::new(path);
        ensure_directory_absent(path, "package")?;
        let package =
            rom::package::export(song, subsong, region, compiler::Options { host_reserve })?;
        let files: Vec<(String, std::borrow::Cow<'_, [u8]>)> = package
            .into_iter()
            .map(|(name, bytes)| (name.to_owned(), bytes))
            .collect();
        return publish_directory(path, &files);
    }
    if let Some(path) = flags.get("--echo") {
        let ewf_pcm_rate: Option<u32> = numeric_option(&flags, "--echo-pcm-rate")?;
        let path = Path::new(path);
        ensure_directory_absent(path, "echo")?;
        let bundle = echo::export_song(song, subsong, echo::ExportOptions { ewf_pcm_rate })?;
        let mut files: Vec<(String, std::borrow::Cow<'_, [u8]>)> = vec![(
            "song.esf".to_owned(),
            std::borrow::Cow::Borrowed(&bundle.esf),
        )];
        files.extend(bundle.instruments.iter().map(|entry| {
            (
                format!("{:02x}.{}", entry.index, entry.kind.extension()),
                std::borrow::Cow::Borrowed(entry.bytes.as_slice()),
            )
        }));
        return publish_directory(path, &files);
    }
    let (path, bytes) = if let Some(path) = flags.get("--midi") {
        let loops =
            numeric_option::<u8>(&flags, "--loops")?.unwrap_or(MidiExportOptions::default().loops);
        (
            path,
            top_music::midi::export_smf(song, subsong, MidiExportOptions { loops })?,
        )
    } else if let Some(path) = flags.get("--xgm") {
        (path, xgm::export(song, subsong, xgm::Format::Xgm)?)
    } else if let Some(path) = flags.get("--xgz") {
        (path, xgm::export(song, subsong, xgm::Format::Xgz)?)
    } else if let Some(path) = flags.get("--xgm2") {
        (path, xgm::export(song, subsong, xgm::Format::Xgm2)?)
    } else if let Some(path) = flags.get("--vgm") {
        (path, vgm::export(song, subsong, vgm::Format::Vgm)?)
    } else if let Some(path) = flags.get("--vgz") {
        (path, vgm::export(song, subsong, vgm::Format::Vgz)?)
    } else if let Some(path) = flags.get("--rom") {
        (path, rom::export(song, subsong, region)?)
    } else {
        return Err("export requires exactly one output format".into());
    };
    write_atomic(Path::new(path), |out| out.write_all(&bytes))
}

fn read_bounded(path: &Path, max_bytes: usize) -> Result<Vec<u8>, Box<dyn Error>> {
    let file = fs::File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let limit = u64::try_from(max_bytes)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let mut bytes = Vec::new();
    file.take(limit)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(bytes)
}

fn validate_export_flags(
    flags: &BTreeMap<&str, OsString>,
    region: Option<RenderProfile>,
) -> Result<(), Box<dyn Error>> {
    if EXPORT_FORMATS
        .iter()
        .filter(|flag| flags.contains_key(**flag))
        .count()
        != 1
    {
        return Err(
            "export requires exactly one of --vgm, --vgz, --rom, --package, --midi, --xgm, \
             --xgz, --xgm2 or --echo"
                .into(),
        );
    }
    if flags.contains_key("--loops") && !flags.contains_key("--midi") {
        return Err("--loops requires --midi".into());
    }
    if flags.contains_key("--echo-pcm-rate") && !flags.contains_key("--echo") {
        return Err("--echo-pcm-rate requires --echo".into());
    }
    if flags.contains_key("--host-reserve") && !flags.contains_key("--package") {
        return Err("--host-reserve requires --package".into());
    }
    if region.is_some() && !flags.contains_key("--rom") && !flags.contains_key("--package") {
        return Err(if flags.contains_key("--midi") {
            "--region is not supported with --midi".into()
        } else {
            "--region requires --rom or --package".into()
        });
    }
    Ok(())
}

fn ensure_directory_absent(path: &Path, noun: &str) -> Result<(), Box<dyn Error>> {
    if path.symlink_metadata().is_ok() {
        return Err(format!("{noun} directory already exists: {}", path.display()).into());
    }
    Ok(())
}

fn publish_directory(
    path: &Path,
    files: &[(String, std::borrow::Cow<'_, [u8]>)],
) -> Result<(), Box<dyn Error>> {
    let stage = tempfile::tempdir_in(parent_directory(path))?;
    for (name, bytes) in files {
        fs::write(stage.path().join(name), bytes)?;
    }
    fs::rename(stage.path(), path).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(())
}

fn parse_system(value: &OsStr) -> Result<System, String> {
    if value == "md" {
        Ok(System::Md)
    } else if value == "sms" {
        Ok(System::Sms)
    } else if value == "gg" {
        Ok(System::Gg)
    } else if value == "sg1000" {
        Ok(System::Sg1000)
    } else if value == "sms-fm" {
        Ok(System::SmsFm)
    } else if value == "sms-fm-rhythm" {
        Ok(System::SmsFmRhythm)
    } else if value == "ngcd" {
        Ok(System::Ngcd)
    } else if value == "neogeo" {
        Ok(System::NeoGeo)
    } else if value == "a2600" {
        Ok(System::A2600)
    } else if value == "a7800" {
        Ok(System::A7800)
    } else if value == "ngp" {
        Ok(System::Ngp)
    } else if value == "lynx" {
        Ok(System::Lynx)
    } else if value == "gb" {
        Ok(System::Gb)
    } else {
        Err(format!(
            "invalid --target value: {} (expected md|sms|gg|sg1000|sms-fm|sms-fm-rhythm|ngcd|neogeo|a2600|a7800|ngp|lynx|gb)",
            value.to_string_lossy()
        ))
    }
}

fn parse_profile(value: &OsStr) -> Result<RenderProfile, String> {
    if value == "ntsc" {
        Ok(RenderProfile::Ntsc)
    } else if value == "pal" {
        Ok(RenderProfile::Pal)
    } else if value == "sms-ntsc" {
        Ok(RenderProfile::SmsNtsc)
    } else if value == "sms-pal" {
        Ok(RenderProfile::SmsPal)
    } else if value == "gg-ntsc" {
        Ok(RenderProfile::GgNtsc)
    } else if value == "sg-ntsc" {
        Ok(RenderProfile::SgNtsc)
    } else if value == "sms-fm-ntsc" {
        Ok(RenderProfile::SmsFmNtsc)
    } else if value == "ngcd-v1" {
        Ok(RenderProfile::NgcdV1)
    } else if value == "neogeo-mvs-v1" {
        Ok(RenderProfile::NeoGeoMvs)
    } else if value == "neogeo-aes-v1" {
        Ok(RenderProfile::NeoGeoAes)
    } else if value == "a2600-ntsc" {
        Ok(RenderProfile::A2600Ntsc)
    } else if value == "a2600-pal" {
        Ok(RenderProfile::A2600Pal)
    } else if value == "a7800-ntsc" {
        Ok(RenderProfile::A7800Ntsc)
    } else if value == "a7800-pal" {
        Ok(RenderProfile::A7800Pal)
    } else if value == "ngp-v1" {
        Ok(RenderProfile::NgpV1)
    } else if value == "lynx1-v1" {
        Ok(RenderProfile::Lynx1V1)
    } else if value == "lynx2-v1" {
        Ok(RenderProfile::Lynx2V1)
    } else if value == "gb-dmg-v1" {
        Ok(RenderProfile::GbDmg)
    } else if value == "gb-cgb-v1" {
        Ok(RenderProfile::GbCgb)
    } else {
        Err(format!(
            "invalid --profile value: {} (expected \
             ntsc|pal|sms-ntsc|sms-pal|sms-fm-ntsc|gg-ntsc|sg-ntsc|ngcd-v1|neogeo-mvs-v1|neogeo-aes-v1|a2600-ntsc|a2600-pal|a7800-ntsc|a7800-pal|ngp-v1|lynx1-v1|lynx2-v1|gb-dmg-v1|gb-cgb-v1)",
            value.to_string_lossy()
        ))
    }
}

fn default_profile(target: System) -> RenderProfile {
    match target {
        System::Md => RenderProfile::Ntsc,
        System::Sms => RenderProfile::SmsNtsc,
        System::Gg => RenderProfile::GgNtsc,
        System::Sg1000 => RenderProfile::SgNtsc,
        System::SmsFm | System::SmsFmRhythm => RenderProfile::SmsFmNtsc,
        System::Ngcd => RenderProfile::NgcdV1,
        System::NeoGeo => RenderProfile::NeoGeoMvs,
        System::A2600 => RenderProfile::A2600Ntsc,
        System::A7800 => RenderProfile::A7800Ntsc,
        System::Ngp => RenderProfile::NgpV1,
        System::Lynx => RenderProfile::Lynx2V1,
        System::Gb => RenderProfile::GbDmg,
    }
}

fn parse_instrument_id(value: &OsStr) -> Result<u8, String> {
    let text = value
        .to_str()
        .ok_or_else(|| format!("invalid --instrument value: {}", value.to_string_lossy()))?;
    let parsed = if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        u8::from_str_radix(hex, 16)
    } else {
        text.parse::<u8>()
    };
    parsed.map_err(|_| format!("invalid --instrument value: {text}"))
}

fn import_midi(args: impl Iterator<Item = OsString>) -> Result<ExitCode, Box<dyn Error>> {
    let mut args = args;
    let input = args.next().ok_or(USAGE)?;
    if input == "--help" {
        println!("{USAGE}");
        return Ok(ExitCode::SUCCESS);
    }
    let input = PathBuf::from(input);
    let flags = options(args, &["-o", "--target", "--profile", "--speed", "--rows"])?;
    let output = PathBuf::from(
        flags
            .get("-o")
            .ok_or("import-midi requires -o out.topsong")?,
    );
    let defaults = ImportOptions::default();
    let target = match flags.get("--target") {
        None => defaults.target,
        Some(value) => parse_system(value)?,
    };
    let render_profile = match flags.get("--profile") {
        None => default_profile(target),
        Some(value) => parse_profile(value)?,
    };
    let import_options = ImportOptions {
        target,
        render_profile,
        speed: numeric_option(&flags, "--speed")?.unwrap_or(defaults.speed),
        rows_per_pattern: numeric_option::<u16>(&flags, "--rows")?
            .unwrap_or(defaults.rows_per_pattern),
        quantize_delays: defaults.quantize_delays,
    };
    let bytes = read_bounded(&input, 16 * 1024 * 1024)?;
    let result = top_music::midi::import_smf(&bytes, import_options)?;
    // `save_song` validates and publishes atomically (same-directory
    // temp file, sync and persist) — the library has no `write_song`
    // returning bytes, so this is the canonical atomic song writer.
    top_music::format::save_song(&output, &result.song)
        .map_err(|error| format!("{}: {error}", output.display()))?;
    let report = &result.report;
    println!(
        "imported MIDI: notes_imported={} dropped_polyphony={} clamped_pitches={} \
         truncated={} tracks_read={}",
        report.notes_imported,
        report.notes_dropped_polyphony,
        report.notes_clamped_pitch,
        report.truncated_orders,
        report.tracks_read
    );
    Ok(ExitCode::SUCCESS)
}

fn patch_format_for(path: &Path) -> Result<PatchFormat, Box<dyn Error>> {
    let extension = path.extension().and_then(OsStr::to_str);
    extension
        .and_then(PatchFormat::from_extension)
        .ok_or_else(|| {
            format!(
                "unknown patch format for {}: extension must be tfi, vgi, eif or y12",
                path.display()
            )
            .into()
        })
}

fn flag_string(flags: &BTreeMap<&str, OsString>, flag: &str) -> Result<Option<String>, String> {
    flags
        .get(flag)
        .map(|value| {
            value
                .to_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("invalid {flag} value: not valid UTF-8"))
        })
        .transpose()
}

fn patch(args: impl Iterator<Item = OsString>) -> Result<ExitCode, Box<dyn Error>> {
    let mut args = args;
    let Some(subcommand) = args.next() else {
        return Err(USAGE.into());
    };
    if subcommand == "--help" {
        println!("{USAGE}");
        return Ok(ExitCode::SUCCESS);
    }
    match subcommand.to_str() {
        Some("export") => patch_export(args),
        Some("import") => patch_import(args),
        _ => Err(USAGE.into()),
    }
}

fn patch_export(args: impl Iterator<Item = OsString>) -> Result<ExitCode, Box<dyn Error>> {
    let mut args = args;
    let input = args.next().ok_or(USAGE)?;
    if input == "--help" {
        println!("{USAGE}");
        return Ok(ExitCode::SUCCESS);
    }
    let input = PathBuf::from(input);
    let flags = options(
        args,
        &["--instrument", "-o", "--name", "--dumper", "--game"],
    )?;
    let instrument_value = flags
        .get("--instrument")
        .ok_or("patch export requires --instrument ID")?;
    let instrument_id = parse_instrument_id(instrument_value)?;
    let output = PathBuf::from(flags.get("-o").ok_or("patch export requires -o out")?);
    let format = patch_format_for(&output)?;
    let has_metadata = ["--name", "--dumper", "--game"]
        .iter()
        .any(|flag| flags.contains_key(flag));
    if has_metadata && format != PatchFormat::Y12 {
        return Err("--name/--dumper/--game require a .y12 patch".into());
    }
    let song = load_song(&input).map_err(|error| format!("{}: {error}", input.display()))?;
    let instrument = song.instruments.get(&Id(instrument_id)).ok_or_else(|| {
        format!(
            "instrument {} not found in {}",
            instrument_id,
            input.display()
        )
    })?;
    let Instrument::Fm(fm) = instrument else {
        return Err(format!(
            "instrument {} in {} is not an FM instrument",
            instrument_id,
            input.display()
        )
        .into());
    };
    let bytes = if format == PatchFormat::Y12 {
        let metadata = Y12Metadata {
            name: flag_string(&flags, "--name")?.unwrap_or_default(),
            dumper: flag_string(&flags, "--dumper")?.unwrap_or_default(),
            game: flag_string(&flags, "--game")?.unwrap_or_default(),
        };
        top_music::patch::export_y12(fm, &metadata)?
    } else {
        top_music::patch::export_patch(format, fm)?
    };
    write_atomic(&output, |out| out.write_all(&bytes))?;
    Ok(ExitCode::SUCCESS)
}

fn patch_import(args: impl Iterator<Item = OsString>) -> Result<ExitCode, Box<dyn Error>> {
    let mut args = args;
    let patch_input = args.next().ok_or(USAGE)?;
    if patch_input == "--help" {
        println!("{USAGE}");
        return Ok(ExitCode::SUCCESS);
    }
    let patch_input = PathBuf::from(patch_input);
    let song_input = args.next().ok_or(USAGE)?;
    if song_input == "--help" {
        println!("{USAGE}");
        return Ok(ExitCode::SUCCESS);
    }
    let song_input = PathBuf::from(song_input);
    let flags = options(args, &["-o", "--instrument"])?;
    let output = PathBuf::from(
        flags
            .get("-o")
            .ok_or("patch import requires -o out.topsong")?,
    );
    let format = patch_format_for(&patch_input)?;
    let bytes = read_bounded(&patch_input, format.byte_len())?;
    let imported = top_music::patch::import_patch(format, &bytes)?;
    let mut song =
        load_song(&song_input).map_err(|error| format!("{}: {error}", song_input.display()))?;
    if !matches!(song.target, System::Md | System::Ngcd | System::NeoGeo) {
        return Err(format!(
            "patch import requires an MD, Neo Geo CD or Neo Geo cartridge song, {} is not MD, NGCD or Neo Geo",
            song_input.display()
        )
        .into());
    }
    let instrument_id = match flags.get("--instrument") {
        Some(value) => {
            let id = parse_instrument_id(value)?;
            if song.instruments.contains_key(&Id(id)) {
                return Err(format!("instrument 0x{id:02x} already exists").into());
            }
            id
        }
        None => (0_u16..=255)
            .find_map(|id| {
                let id = u8::try_from(id).ok()?;
                (!song.instruments.contains_key(&Id(id))).then_some(id)
            })
            .ok_or("all 256 instrument IDs are taken")?,
    };
    song.instruments
        .insert(Id(instrument_id), Instrument::Fm(imported.instrument));
    top_music::format::validate_song(&song)
        .map_err(|error| format!("{}: {error}", output.display()))?;
    top_music::format::save_song(&output, &song)
        .map_err(|error| format!("{}: {error}", output.display()))?;
    println!("imported instrument 0x{instrument_id:02x}");
    Ok(ExitCode::SUCCESS)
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

#[allow(clippy::too_many_lines)] // Keep the per-target subsong diagnostics together.
fn check(song: &Song) -> ExitCode {
    let mut status = ExitCode::SUCCESS;
    for index in 0..song.subsongs.len() {
        if song.target == System::A2600 {
            match rom::export(song, index, None) {
                Ok(_) => println!("subsong {index} fits the Atari 2600 cartridge"),
                Err(error) => {
                    eprintln!("subsong {index}: {error}");
                    status = ExitCode::FAILURE;
                }
            }
            continue;
        }
        if song.target == System::A7800 {
            match rom::a7800::export(song, index, None, compiler::Options::default()) {
                Ok(_) => println!("subsong {index} fits the Atari 7800 replay stream"),
                Err(error) => {
                    eprintln!("subsong {index}: {error}");
                    status = ExitCode::FAILURE;
                }
            }
            continue;
        }
        if song.target == System::Ngcd {
            match compiler::ngcd::compile(song, index, compiler::Options::default()) {
                Ok(compiled) => {
                    let peak = compiled.fields.iter().map(Vec::len).max().unwrap_or(0);
                    let capacity = compiler::ngcd::capacity(compiled.profile);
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
        if song.target == System::NeoGeo {
            match compiler::neogeo::compile(song, index, compiler::Options::default()) {
                Ok(compiled) => {
                    let peak = compiled.fields.iter().map(Vec::len).max().unwrap_or(0);
                    let capacity = compiler::neogeo::capacity(compiled.profile);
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
        if song.target == System::Ngp {
            match compiler::ngp::compile(song, index, compiler::Options::default()) {
                Ok(compiled) => {
                    let peak = compiled.fields.iter().map(Vec::len).max().unwrap_or(0);
                    let capacity = compiler::ngp::MAX_WRITES;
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
        if song.target == System::Lynx {
            match compiler::lynx::compile(song, index, compiler::Options::default()) {
                Ok(compiled) => {
                    let peak = compiled.fields.iter().map(Vec::len).max().unwrap_or(0);
                    let capacity = compiler::lynx::MAX_WRITES;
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
        if song.target == System::Gb {
            match compiler::gb::compile(song, index, compiler::Options::default()) {
                Ok(compiled) => {
                    let peak = compiled.fields.iter().map(Vec::len).max().unwrap_or(0);
                    let capacity = compiler::gb::MAX_WRITES;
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
    if command.as_deref() == Some(OsStr::new("import-midi")) {
        return import_midi(args);
    }
    if command.as_deref() == Some(OsStr::new("patch")) {
        return patch(args);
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
