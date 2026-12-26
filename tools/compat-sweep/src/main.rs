// SPDX-License-Identifier: MPL-2.0
mod instructions;
mod run;

use std::{
    collections::{BTreeMap, HashSet},
    env, fs,
    io::{BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use sha2::Sha256;
use top_cart::{
    identify::{Family, FamilyChoice, FamilyError, FileName, Foreign, identify_family},
    sms::BoardChoice as SmsCartBoard,
};

const USAGE: &str = "usage:
  compat-sweep run --output DIR [--fields N] [--stuck-fields N] [--black-fields N]
                   [--silent-below N] [--script FILE] [--family auto|KEY] [--bios-dir DIR]
                   [--sg-manifest FILE]
                   [--boot direct|bios] [--pal] [--japan]
                   [--32x-bios M68000 MASTER SLAVE] [--svp-irom FILE]
                   [--wall-time] [--timeout-seconds N]
                   -- ROM_OR_DIRECTORY...
  SG/SC manifest: map full lowercase payload SHA-256 to {\"board\":\"sc-basic-iii-b\",\"peripheral\":\"cassette\"}.
  Both fields are optional. Supply only independently identified requirements.
  Peripheral values: cassette, tablet, multivision, sf7000.
  KEY is the short name of a system, such as md, 32x, sms or gamecom.
  --bios-dir has the firmware files of the systems without an option of their own.
  compat-sweep summary [--hashes] RESULTS.jsonl";

const EXTENSIONS: &[&str] = &[
    "bin", "md", "gen", "smd", "mdx", "sms", "gg", "32x", "sg", "sg1000", "sc", "sc3000", "a26",
    "a78", "sf", "tgc", "o2",
];

/// The SSP1601 internal program ROM, 1024 words.
const SVP_IROM_BYTES: usize = 2048;

struct Options {
    output: PathBuf,
    settings: run::Settings,
    family: FamilyChoice,
    timeout: Duration,
    sg_manifest: Option<BTreeMap<String, run::SgHints>>,
    inputs: Vec<PathBuf>,
}

fn read_sg_manifest(path: &Path) -> Result<BTreeMap<String, run::SgHints>, String> {
    let bytes = fs::read(path).map_err(|error| error.to_string())?;
    let manifest: BTreeMap<String, _> = serde_json::from_slice(&bytes)
        .map_err(|error| format!("invalid SG/SC manifest: {error}"))?;
    if manifest.keys().any(|key| {
        key.len() != 64
            || !key
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    }) {
        return Err("SG/SC manifest keys must be lowercase payload SHA-256".into());
    }
    Ok(manifest)
}

#[allow(clippy::too_many_lines)] // Command-line switch table.
fn options(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<Options, String> {
    let mut output = None;
    let mut settings = run::Settings {
        fields: 3600,
        stuck_fields: 600,
        black_fields: 600,
        silent_below: 32,
        pal: false,
        bios_boot: false,
        wall_time: false,
        script: run::default_script(),
        s32x_bios: None,
        svp_irom: None,
        firmware: PathBuf::new(),
        japan: false,
    };
    let mut family = FamilyChoice::Auto;
    let mut timeout = Duration::ZERO;
    let mut inputs = Vec::new();
    let mut sg_manifest = None;
    while let Some(arg) = args.next() {
        let mut next = || args.next().ok_or_else(|| USAGE.to_owned());
        let mut number = || {
            next()?
                .to_str()
                .and_then(|value| value.parse::<u64>().ok())
                .ok_or_else(|| "expected a nonnegative integer".to_owned())
        };
        match arg.to_str() {
            Some("--output") => output = Some(PathBuf::from(next()?)),
            Some("--fields") => settings.fields = number()?,
            Some("--stuck-fields") => {
                settings.stuck_fields =
                    usize::try_from(number()?).map_err(|_| "stuck window too large")?;
            }
            Some("--black-fields") => settings.black_fields = number()?,
            Some("--silent-below") => {
                settings.silent_below =
                    u16::try_from(number()?).map_err(|_| "PCM threshold too large")?;
            }
            Some("--32x-bios") => {
                settings.s32x_bios = Some([
                    PathBuf::from(next()?),
                    PathBuf::from(next()?),
                    PathBuf::from(next()?),
                ]);
            }
            Some("--svp-irom") => {
                let irom = fs::read(next()?).map_err(|error| error.to_string())?;
                if irom.len() != SVP_IROM_BYTES {
                    return Err(format!("the SVP internal ROM has {SVP_IROM_BYTES} bytes"));
                }
                settings.svp_irom = Some(irom.into());
            }
            Some("--bios-dir") => settings.firmware = PathBuf::from(next()?),
            Some("--japan") => settings.japan = true,
            Some("--pal") => settings.pal = true,
            Some("--family") => {
                let key = next()?;
                family = match key.to_str().ok_or(USAGE)? {
                    "auto" => FamilyChoice::Auto,
                    key => Family::from_key(key)
                        .map(FamilyChoice::Explicit)
                        .ok_or_else(|| {
                            let keys: Vec<_> = Family::ALL.iter().map(|it| it.key()).collect();
                            format!("expected family auto or one of {}", keys.join(", "))
                        })?,
                };
            }
            Some("--sg-manifest") => sg_manifest = Some(read_sg_manifest(Path::new(&next()?))?),
            Some("--boot") => {
                settings.bios_boot = match next()?.to_str() {
                    Some("direct") => false,
                    Some("bios") => true,
                    _ => return Err("expected boot mode direct or bios".into()),
                };
            }
            Some("--timeout-seconds") => timeout = Duration::from_secs(number()?),
            Some("--wall-time") => settings.wall_time = true,
            Some("--script") => {
                let script = fs::read(next()?).map_err(|error| error.to_string())?;
                settings.script =
                    serde_json::from_slice(&script).map_err(|error| error.to_string())?;
                if settings
                    .script
                    .iter()
                    .any(|change| change.port > 1 || change.buttons > 0x0fff)
                    || settings
                        .script
                        .windows(2)
                        .any(|pair| pair[0].field > pair[1].field)
                {
                    return Err("script needs sorted fields, ports 0–1 and MD button masks".into());
                }
            }
            Some("--") => {
                inputs.extend(args.map(PathBuf::from));
                break;
            }
            Some(flag) if flag.starts_with('-') => return Err(USAGE.into()),
            _ => inputs.push(PathBuf::from(arg)),
        }
    }
    if inputs.is_empty()
        || settings.fields == 0
        || settings.black_fields == 0
        || settings.stuck_fields == 0
    {
        return Err(USAGE.into());
    }
    Ok(Options {
        output: output.ok_or(USAGE)?,
        settings,
        family,
        timeout,
        sg_manifest,
        inputs,
    })
}

fn inside_repository(path: &Path) -> bool {
    path.ancestors().any(|parent| parent.join(".git").exists())
}

fn output_directory(path: &Path) -> Result<PathBuf, String> {
    let ancestor = path
        .ancestors()
        .find_map(|name| {
            if name.as_os_str().is_empty() {
                env::current_dir().ok()
            } else {
                name.canonicalize().ok()
            }
        })
        .ok_or("cannot locate output directory")?;
    if inside_repository(&ancestor) {
        return Err("output directory must be outside a Git working tree".into());
    }
    fs::create_dir_all(path).map_err(|error| error.to_string())?;
    let path = path.canonicalize().map_err(|error| error.to_string())?;
    if inside_repository(&path) {
        return Err("output directory must be outside a Git working tree".into());
    }
    Ok(path)
}

#[derive(Deserialize)]
struct Identity {
    sha1: Option<String>,
    sha256: Option<String>,
    run_key: Option<String>,
    family: Option<String>,
    class: String,
    idle: Option<IdleIdentity>,
    #[serde(default)]
    scripted: bool,
    #[serde(default)]
    input_sensitive: bool,
    environment: Option<String>,
    user_instructions_per_emulated_second: Option<u64>,
    #[serde(default)]
    strict: StrictIdentity,
}

#[derive(Deserialize)]
struct IdleIdentity {
    class: String,
}

impl Identity {
    fn valid(&self) -> bool {
        let hex =
            |text: &str, len| text.len() == len && text.bytes().all(|b| b.is_ascii_hexdigit());
        match (
            &self.sha1,
            &self.sha256,
            &self.run_key,
            self.family.as_deref(),
        ) {
            (Some(sha1), None, None, None | Some("md")) => hex(sha1, 40),
            (Some(sha1), None, Some(key), None | Some("md" | "32x")) => {
                hex(sha1, 40) && hex(key, 64)
            }
            (None, Some(sha256), Some(key), Some(family))
                if family == "unresolved" || Family::from_key(family).is_some() =>
            {
                hex(sha256, 64) && hex(key, 64)
            }
            _ => false,
        }
    }

    fn resume_key(self) -> Option<String> {
        if matches!(self.class.as_str(), "host_failure" | "host_timeout") {
            None
        } else {
            self.run_key.or(self.sha1)
        }
    }
}

#[derive(Default, serde::Deserialize)]
struct StrictIdentity {
    #[serde(default)]
    hypotheses: Vec<HypothesisIdentity>,
}

#[derive(serde::Deserialize)]
struct HypothesisIdentity {
    unknowns: Vec<String>,
}

fn records(path: &Path) -> Result<Vec<Identity>, String> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.to_string()),
    };
    BufReader::new(file)
        .lines()
        .enumerate()
        .map(|(index, line)| {
            let line = line.map_err(|error| error.to_string())?;
            let record: Identity = serde_json::from_str(&line)
                .map_err(|_| format!("invalid result at line {}", index + 1))?;
            if !record.valid() {
                return Err(format!("invalid result identity at line {}", index + 1));
            }
            Ok(record)
        })
        .collect()
}

fn private_file(path: &Path) -> Result<fs::File, String> {
    if path.is_symlink() {
        return Err("refusing symlink output".into());
    }
    let mut options = fs::OpenOptions::new();
    options.create(true).read(true).write(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path).map_err(|error| error.to_string())
}

fn journal(path: &Path) -> Result<fs::File, String> {
    let mut file = private_file(path)?;
    // A kill during append can leave a partial record. The newline is the
    // commit marker. Only repair the tail, so bad complete lines still fail.
    let mut end = file
        .seek(SeekFrom::End(0))
        .map_err(|error| error.to_string())?;
    let mut bytes = [0; 4096];
    while end != 0 {
        let start = end.saturating_sub(bytes.len() as u64);
        let chunk = &mut bytes[..usize::try_from(end - start).unwrap()];
        file.seek(SeekFrom::Start(start))
            .and_then(|_| file.read_exact(chunk))
            .map_err(|error| error.to_string())?;
        if let Some(newline) = chunk.iter().rposition(|&byte| byte == b'\n') {
            end = start + newline as u64 + 1;
            break;
        }
        end = start;
    }
    file.set_len(end)
        .and_then(|()| file.seek(SeekFrom::End(0)))
        .map_err(|error| error.to_string())?;
    Ok(file)
}

fn append(file: &mut fs::File, record: &impl Serialize) -> Result<(), String> {
    let mut json = serde_json::to_vec(record).map_err(|error| error.to_string())?;
    json.push(b'\n');
    file.write_all(&json)
        .and_then(|()| file.sync_data())
        .map_err(|error| error.to_string())
}

#[derive(Serialize)]
struct Record<'a> {
    #[serde(flatten)]
    identity: &'a OutputIdentity,
    #[serde(flatten)]
    report: serde_json::Value,
}

#[derive(Serialize)]
struct PrivateIndex<'a> {
    #[serde(flatten)]
    identity: &'a OutputIdentity,
    file_name: &'a str,
}

#[derive(Deserialize)]
struct IndexedName {
    sha256: Option<String>,
    file_name: String,
}

type IndexedNames = HashSet<(String, String)>;

fn indexed_names(index: &mut fs::File) -> Result<IndexedNames, String> {
    index.rewind().map_err(|error| error.to_string())?;
    let mut names = HashSet::new();
    for (number, line) in BufReader::new(index).lines().enumerate() {
        let line = line.map_err(|error| error.to_string())?;
        let entry: IndexedName = serde_json::from_str(&line)
            .map_err(|_| format!("invalid private index at line {}", number + 1))?;
        if let Some(hash) = entry.sha256 {
            names.insert((hash, entry.file_name));
        }
    }
    Ok(names)
}

fn append_discrete_alias(
    index: &mut fs::File,
    names: &mut Option<IndexedNames>,
    row: &PrivateIndex<'_>,
) -> Result<(), String> {
    if row.identity.sg_hints().is_some() {
        let names = match names {
            Some(names) => names,
            empty @ None => empty.insert(indexed_names(index)?),
        };
        if names.insert((row.identity.hash().to_owned(), row.file_name.to_owned())) {
            append(index, row)?;
        }
    }
    Ok(())
}

#[derive(Serialize)]
#[serde(untagged)]
enum OutputIdentity {
    S32x {
        sha1: String,
        family: &'static str,
        run_key: String,
        build: String,
        bios_sha256: [String; 3],
    },
    Md {
        sha1: String,
        /// Present when the run used a supplied SVP internal ROM.
        #[serde(flatten)]
        svp: Option<SvpIdentity>,
    },
    Family {
        sha256: String,
        family: &'static str,
        run_key: String,
        #[serde(flatten)]
        details: FamilyDetails,
    },
}

/// A run with the internal ROM is a different run from one without it.
#[derive(Serialize)]
struct SvpIdentity {
    run_key: String,
    svp_irom_sha256: String,
}

impl SvpIdentity {
    fn new(sha1: &str, irom: &[u8]) -> Self {
        let svp_irom_sha256 = format!("{:x}", Sha256::digest(irom));
        let run_key = format!(
            "{:x}",
            Sha256::digest(format!("md-svp-irom-v1 {sha1} {svp_irom_sha256}"))
        );
        Self {
            run_key,
            svp_irom_sha256,
        }
    }
}

#[derive(Serialize)]
#[serde(untagged)]
enum FamilyDetails {
    Sms {
        build: String,
        profile: run::SmsProfile,
        boot: &'static str,
        mapper: [u8; 2],
    },
    Discrete {
        build: String,
        profile: run::SmsProfile,
        boot: &'static str,
        mapper: Option<[u8; 2]>,
        manifest: run::SgHints,
        #[serde(skip_serializing_if = "Option::is_none")]
        media: Option<&'static str>,
    },
    /// Started through `top_runtime::family`.
    Declared {
        build: String,
        /// SHA-1 of each image in use. `None` when it cannot start.
        firmware: Option<Vec<&'static str>>,
    },
    Unavailable {
        status: run::Status,
    },
    Ambiguous {
        candidates: [&'static str; 2],
    },
}

impl OutputIdentity {
    fn sg_hints(&self) -> Option<&run::SgHints> {
        if let Self::Family {
            details: FamilyDetails::Discrete { manifest, .. },
            ..
        } = self
        {
            Some(manifest)
        } else {
            None
        }
    }

    fn hash(&self) -> &str {
        match self {
            Self::Md { sha1, .. } | Self::S32x { sha1, .. } => sha1,
            Self::Family { sha256, .. } => sha256,
        }
    }

    fn key(&self) -> &str {
        match self {
            Self::Md { sha1, svp } => svp.as_ref().map_or(sha1, |svp| &svp.run_key),
            Self::S32x { run_key, .. } | Self::Family { run_key, .. } => run_key,
        }
    }
}

#[derive(Clone, Copy)]
enum Route {
    Md,
    S32x,
    LegacyLoadError,
    Sms(run::SmsProfile),
    ScDisk(run::SmsProfile),
    Ambiguous([&'static str; 2]),
    AmbiguousAtari,
    Declared(Family),
    Unsupported(Family),
}

fn route(path: &Path, image: &[u8], choice: FamilyChoice, pal: bool) -> (Route, bool) {
    let filename = FileName {
        base: path.file_name().and_then(|name| name.to_str()),
        extension: path.extension().and_then(|extension| extension.to_str()),
    };
    let sc = if pal {
        run::SmsProfile::Sc3000Pal
    } else {
        run::SmsProfile::Sc3000Ntsc
    };
    if filename
        .extension
        .is_some_and(|ext| ext.eq_ignore_ascii_case("sf"))
        && matches!(
            choice,
            FamilyChoice::Auto | FamilyChoice::Explicit(Family::Sc3000)
        )
    {
        return (Route::ScDisk(sc), false);
    }
    let candidates = identify_family(filename, image, image.len() as u64, None);
    let route = match candidates.and_then(|candidate| candidate.resolve(choice)) {
        Ok(result) => {
            let route = match result.family {
                Family::MegaDrive => Route::Md,
                Family::MasterSystem => Route::Sms(run::SmsProfile::Sms2ExportNtsc),
                Family::GameGear => Route::Sms(run::SmsProfile::GameGear3155378Ntsc),
                Family::S32x => Route::S32x,
                Family::Sg1000 => Route::Sms(run::SmsProfile::Sg1000Ntsc),
                Family::Sc3000 => Route::Sms(sc),
                Family::NeoGeo
                | Family::NeoGeoCd
                | Family::NeoGeoPocket
                | Family::NeoGeoPocketColor
                | Family::GameBoy
                | Family::GameBoyColor
                | Family::Snes
                | Family::Nes
                | Family::Fds
                | Family::GameBoyAdvance
                | Family::PcEngine
                | Family::SuperGrafx => Route::LegacyLoadError,
                family if top_runtime::family::starting(family).is_some() => {
                    Route::Declared(family)
                }
                family => Route::Unsupported(family),
            };
            return (route, result.conflicting_hints);
        }
        Err(FamilyError::Ambiguous { first, second }) => {
            Route::Ambiguous([first.key(), second.key()])
        }
        Err(FamilyError::AmbiguousAtari) => Route::AmbiguousAtari,
        Err(FamilyError::Foreign(reason)) => {
            // The MD loader still validates its conventional formats. A
            // neutral file with no resolved family needs an explicit choice.
            let md_extension = filename.extension.is_some_and(|ext| {
                ["md", "gen", "smd", "mdx"]
                    .iter()
                    .any(|known| ext.eq_ignore_ascii_case(known))
            });
            if md_extension
                && candidates.is_ok_and(|candidate| candidate.sega_header.is_none())
                && matches!(reason, Foreign::NotCartridge | Foreign::InvalidImage(_))
            {
                Route::Md
            } else {
                Route::LegacyLoadError
            }
        }
    };
    (route, false)
}

fn executable_digest() -> Result<String, String> {
    // Hash the binary itself so local edits, Cargo profiles, and compiler
    // options cannot share old SMS/GG results just because HEAD matches.
    let digest = || -> std::io::Result<String> {
        let mut executable = fs::File::open(env::current_exe()?)?;
        let mut digest = Sha256::new();
        let mut bytes = [0; 8192];
        loop {
            let count = executable.read(&mut bytes)?;
            if count == 0 {
                break;
            }
            digest.update(&bytes[..count]);
        }
        Ok(format!("{:x}", digest.finalize()))
    };
    digest().map_err(|error| format!("cannot identify sweep build: {error}"))
}

fn identify_s32x(
    bytes: &[u8],
    settings: &run::Settings,
    build: &mut Option<String>,
) -> Result<OutputIdentity, String> {
    let sha1 = format!("{:x}", Sha1::digest(bytes));
    let build = build.get_or_insert(executable_digest()?);
    let mut bios_sha256 = [String::new(), String::new(), String::new()];
    if let Some(paths) = &settings.s32x_bios {
        for (hash, path) in bios_sha256.iter_mut().zip(paths) {
            *hash = format!(
                "{:x}",
                Sha256::digest(fs::read(path).map_err(|e| e.to_string())?)
            );
        }
    }
    let configuration =
        serde_json::to_vec(&("32x-sweep-v1", &sha1, &build, &bios_sha256, settings))
            .map_err(|e| e.to_string())?;
    Ok(OutputIdentity::S32x {
        sha1,
        family: "32x",
        run_key: format!("{:x}", Sha256::digest(configuration)),
        build: build.clone(),
        bios_sha256,
    })
}

#[allow(clippy::too_many_lines)] // Keep each route's output identity with its run-key inputs.
fn identify_run(
    route: Route,
    bytes: &[u8],
    settings: &run::Settings,
    build: &mut Option<String>,
    manifest: &BTreeMap<String, run::SgHints>,
) -> Result<OutputIdentity, String> {
    if matches!(route, Route::S32x) {
        return identify_s32x(bytes, settings, build);
    }
    let sha256;
    let (family, details) = match route {
        Route::Md | Route::S32x | Route::LegacyLoadError => {
            let sha1 = format!("{:x}", Sha1::digest(bytes));
            let svp = settings
                .svp_irom
                .as_deref()
                .filter(|_| matches!(route, Route::Md) && run::selects_svp(bytes))
                .map(|irom| SvpIdentity::new(&sha1, irom));
            return Ok(OutputIdentity::Md { sha1, svp });
        }
        Route::Sms(profile) | Route::ScDisk(profile) if profile.discrete() => {
            sha256 = format!("{:x}", Sha256::digest(bytes));
            if build.is_none() {
                *build = Some(executable_digest()?);
            }
            let disk = matches!(route, Route::ScDisk(_));
            let hints = if disk {
                run::SgHints::default()
            } else {
                manifest.get(&sha256).cloned().unwrap_or_default()
            };
            (
                profile.family(),
                FamilyDetails::Discrete {
                    build: build.as_ref().unwrap().clone(),
                    profile,
                    boot: if settings.bios_boot { "bios" } else { "direct" },
                    mapper: (!disk)
                        .then(|| profile.wiring(bytes.len() as u64, &hints).ok())
                        .flatten()
                        .map(top_cart::sms::Board::identity_bytes),
                    manifest: hints,
                    media: disk.then_some("sf7000_disk"),
                },
            )
        }
        Route::Sms(profile) => {
            sha256 = format!("{:x}", Sha256::digest(bytes));
            if build.is_none() {
                *build = Some(executable_digest()?);
            }
            (
                profile.family(),
                FamilyDetails::Sms {
                    build: build.as_ref().unwrap().clone(),
                    profile,
                    boot: if settings.bios_boot { "bios" } else { "direct" },
                    mapper: SmsCartBoard::default()
                        .select(bytes.len() as u64)
                        .board
                        .identity_bytes(),
                },
            )
        }
        // Disk routing only constructs an SC profile.
        Route::ScDisk(_) => unreachable!(),
        Route::AmbiguousAtari => {
            sha256 = format!("{:x}", Sha256::digest(bytes));
            (
                "unresolved",
                FamilyDetails::Unavailable {
                    status: run::Status::Ambiguous,
                },
            )
        }
        Route::Declared(family) => {
            sha256 = format!("{:x}", Sha256::digest(bytes));
            if build.is_none() {
                *build = Some(executable_digest()?);
            }
            let start = top_runtime::tool::prepare(family, bytes, &settings.firmware).ok();
            let firmware = start.map(|start| {
                let images = start.facts().firmware.into_iter();
                images.map(|(image, _)| image.sha1).collect()
            });
            (
                family.key(),
                FamilyDetails::Declared {
                    build: build.as_ref().unwrap().clone(),
                    firmware,
                },
            )
        }
        Route::Unsupported(family) => {
            sha256 = format!("{:x}", Sha256::digest(bytes));
            (
                family.key(),
                FamilyDetails::Unavailable {
                    status: run::Status::UnsupportedFamily,
                },
            )
        }
        Route::Ambiguous(candidates) => {
            sha256 = format!("{:x}", Sha256::digest(bytes));
            ("unresolved", FamilyDetails::Ambiguous { candidates })
        }
    };
    let run::Settings {
        fields,
        stuck_fields,
        black_fields,
        silent_below,
        pal,
        bios_boot,
        wall_time: _,
        s32x_bios: _,
        svp_irom: _,
        firmware: _,
        japan: _,
        script,
    } = settings;
    let emulated_options = (
        fields,
        stuck_fields,
        black_fields,
        silent_below,
        pal,
        bios_boot,
        script,
    );
    let configuration = if matches!(route, Route::Declared(_)) {
        // `run::declared` reads no other setting.
        let options = (fields, black_fields, silent_below);
        serde_json::to_vec(&("declared-sweep-v1", &sha256, family, &details, options))
    } else {
        serde_json::to_vec(&("sms-sweep-v2", &sha256, family, &details, emulated_options))
    }
    .map_err(|error| error.to_string())?;
    let run_key = format!("{:x}", Sha256::digest(configuration));
    Ok(OutputIdentity::Family {
        sha256,
        family,
        run_key,
        details,
    })
}

fn roms(inputs: Vec<PathBuf>) -> Result<Vec<PathBuf>, String> {
    let mut roms = Vec::new();
    for input in inputs {
        if !input.is_dir() {
            roms.push(input);
            continue;
        }
        let mut entries = Vec::new();
        for entry in fs::read_dir(input).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            let path = entry.path();
            if path.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
            {
                entries.push(path);
            }
        }
        entries.sort();
        roms.extend(entries);
    }
    if roms.is_empty() {
        return Err("no cartridge images found".into());
    }
    Ok(roms)
}

fn sms_worker() -> Result<(), String> {
    let mut input = std::io::stdin().lock();
    let mut request = String::new();
    input
        .read_line(&mut request)
        .map_err(|error| error.to_string())?;
    let (profile, settings, hints) =
        serde_json::from_str(&request).map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    input
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    let report = run::sms_sweep(bytes.into_boxed_slice(), profile, &settings, &hints);
    serde_json::to_writer(std::io::stdout().lock(), &report).map_err(|error| error.to_string())
}

fn timed_sms(
    bytes: &[u8],
    profile: run::SmsProfile,
    settings: &run::Settings,
    timeout: Duration,
    hints: &run::SgHints,
) -> serde_json::Value {
    let result = || -> Option<serde_json::Value> {
        let mut request = serde_json::to_vec(&(profile, settings, hints)).ok()?;
        request.push(b'\n');
        let mut child = Command::new(env::current_exe().ok()?)
            .arg("sms-worker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut input = child.stdin.take().expect("piped worker input");
        let start = Instant::now();
        std::thread::scope(|scope| {
            let send = scope.spawn(move || {
                input
                    .write_all(&request)
                    .and_then(|()| input.write_all(bytes))
            });
            let finished = loop {
                match child.try_wait() {
                    Ok(Some(status)) => break Some(status),
                    Ok(None) if start.elapsed() < timeout => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Ok(None) => break None,
                    Err(_) => {
                        let _ = child.kill();
                        let _ = child.wait();
                        return None;
                    }
                }
            };
            if let Some(status) = finished {
                if !status.success() || send.join().ok()?.is_err() {
                    return None;
                }
                // The worker writes a single bounded SMS report.
                serde_json::from_reader(child.stdout.take()?).ok()
            } else {
                let _ = child.kill();
                let _ = child.wait();
                serde_json::to_value(run::Report::with_status(run::Status::HostTimeout)).ok()
            }
        })
    };
    result().unwrap_or_else(|| {
        serde_json::to_value(run::Report::with_status(run::Status::HostFailure))
            .expect("serializable report")
    })
}

fn sweep(
    route: Route,
    bytes: Vec<u8>,
    output: &Path,
    hash: &str,
    settings: &run::Settings,
    timeout: Duration,
    hints: &run::SgHints,
) -> Result<serde_json::Value, String> {
    let report = match route {
        Route::S32x => {
            return std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run::s32x::sweep(&bytes, settings, output, hash))).unwrap_or_else(|_| Ok(serde_json::json!({"class":"panic","state":"nothing","normal":{"status":"panicked","fields":0},"strict":{"status":"not_applicable"}})));
        }
        Route::Md => {
            return serde_json::to_value(run::sweep(&bytes, settings, output, hash))
                .map_err(|error| error.to_string());
        }
        Route::LegacyLoadError => run::Report::with_status(run::Status::LoadError),
        Route::Ambiguous(_) | Route::AmbiguousAtari => {
            run::Report::with_status(run::Status::Ambiguous)
        }
        Route::Declared(family) => run::declared::sweep(family, &bytes, settings),
        Route::Unsupported(_) => run::Report::with_status(run::Status::UnsupportedFamily),
        Route::ScDisk(_) => run::Report::without_peripheral("sf7000"),
        Route::Sms(profile) if timeout.is_zero() => {
            run::sms_sweep(bytes.into_boxed_slice(), profile, settings, hints)
        }
        Route::Sms(profile) => return Ok(timed_sms(&bytes, profile, settings, timeout, hints)),
    };
    serde_json::to_value(report).map_err(|error| error.to_string())
}

fn print_result(hash: &str, class: &str, report: &serde_json::Value) {
    if let Some(idle) = report["idle"]["class"].as_str() {
        let mode = if report["scripted"] == true {
            "scripted"
        } else {
            "normal"
        };
        let environment = report["environment"].as_str().unwrap_or("md");
        println!("{hash} {environment} idle {idle} {mode} {class}");
    } else {
        println!("{hash} {class}");
    }
}

fn execute(options: Options) -> Result<(), String> {
    let inputs = roms(options.inputs)?;
    let output = output_directory(&options.output)?;
    #[cfg(any(unix, windows))]
    let _lock = {
        let lock = private_file(&output.join(".sweep.lock"))?;
        fs2::FileExt::try_lock_exclusive(&lock)
            .map_err(|error| format!("could not lock sweep output: {error}"))?;
        lock
    };
    let results_path = output.join("results.jsonl");
    let mut results = journal(&results_path)?;
    let mut index = journal(&output.join("private-index.jsonl"))?;
    let mut names = None;
    let mut seen: HashSet<_> = records(&results_path)?
        .into_iter()
        .filter_map(Identity::resume_key)
        .collect();
    // Rust invokes the panic hook even for caught panics. This process reports
    // them by hash and status so arbitrary panic text stays out of logs.
    std::panic::set_hook(Box::new(|_| {}));
    let mut build = None;
    let mut unreadable = 0;
    let empty_manifest = BTreeMap::new();
    let manifest = options.sg_manifest.as_ref().unwrap_or(&empty_manifest);
    let mut has_discrete_cartridge = false;
    for (number, path) in inputs.iter().enumerate() {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                unreadable += 1;
                eprintln!("input {} host_failure: {error}", number + 1);
                continue;
            }
        };
        let (route, conflicting_hints) = route(path, &bytes, options.family, options.settings.pal);
        has_discrete_cartridge |= matches!(route, Route::Sms(profile) if profile.discrete());
        if conflicting_hints {
            eprintln!(
                "input {}: selected family overrides conflicting hints",
                number + 1
            );
        }
        let identity = identify_run(route, &bytes, &options.settings, &mut build, manifest)?;
        let default_hints = run::SgHints::default();
        let hints = identity.sg_hints().unwrap_or(&default_hints);
        let file_name = path.file_name().unwrap_or_default().to_string_lossy();
        let hash = identity.hash();
        let index_row = PrivateIndex {
            identity: &identity,
            file_name: &file_name,
        };
        if seen.contains(identity.key()) {
            append_discrete_alias(&mut index, &mut names, &index_row)?;
            println!("{hash} skipped");
            continue;
        }
        let report = sweep(
            route,
            bytes,
            &output,
            hash,
            &options.settings,
            options.timeout,
            hints,
        )?;
        let class = report["class"]
            .as_str()
            .ok_or("sweep report is missing its class")?;
        print_result(hash, class, &report);
        if !matches!(class, "host_failure" | "host_timeout") {
            seen.insert(identity.key().to_owned());
        }
        append(&mut index, &index_row)?;
        if let Some(names) = &mut names
            && identity.sg_hints().is_some()
        {
            names.insert((hash.to_owned(), file_name.into_owned()));
        }
        append(
            &mut results,
            &Record {
                identity: &identity,
                report,
            },
        )?;
    }
    if options.sg_manifest.is_some() && !has_discrete_cartridge {
        eprintln!("warning: --sg-manifest applies only to SG/SC cartridges");
    }
    if unreadable == 0 {
        Ok(())
    } else {
        Err(format!("{unreadable} input(s) unreadable"))
    }
}

fn summary(path: &Path, hashes: bool) -> Result<(), String> {
    if !path.is_file() {
        return Err("results file is missing".into());
    }
    let mut by_class = BTreeMap::<_, Vec<_>>::new();
    let mut by_hypothesis = BTreeMap::<_, usize>::new();
    let mut ranked = Vec::new();
    for record in records(path)? {
        let id = record
            .sha1
            .or(record.sha256)
            .expect("validated result identity");
        let group = match record.family.as_deref() {
            None | Some("md") => {
                if let Some(idle) = record.idle {
                    let environment = record.environment.as_deref().unwrap_or("md");
                    by_class
                        .entry(format!("{environment} idle {}", idle.class))
                        .or_default()
                        .push(id.clone());
                    let mode = if record.scripted {
                        "scripted"
                    } else {
                        "normal"
                    };
                    let flag = if record.input_sensitive {
                        " (cleared at idle)"
                    } else {
                        ""
                    };
                    format!("{environment} {mode} {}{flag}", record.class)
                } else {
                    record.class
                }
            }
            Some(family) => format!("{family} {}", record.class),
        };
        let unknowns: std::collections::BTreeSet<_> = record
            .strict
            .hypotheses
            .into_iter()
            .flat_map(|hypothesis| hypothesis.unknowns)
            .collect();
        for unknown in unknowns {
            *by_hypothesis.entry(unknown).or_default() += 1;
        }
        if let Some(cost) = record.user_instructions_per_emulated_second {
            ranked.push((std::cmp::Reverse(cost), id.clone()));
        }
        by_class.entry(group).or_default().push(id);
    }
    for (class, mut ids) in by_class {
        println!("{class} {}", ids.len());
        if hashes {
            ids.sort_unstable();
            for id in ids {
                println!("  {id}");
            }
        }
    }
    if !by_hypothesis.is_empty() {
        println!("Registry-default hypotheses required by the strict replay");
        for (unknown, count) in by_hypothesis {
            println!("  {unknown} {count}");
        }
    }
    if ranked.is_empty() {
        println!("No instruction counts available");
    } else {
        println!("Most expensive by user instructions per emulated second");
        ranked.sort_unstable();
        for (std::cmp::Reverse(cost), hash) in ranked.into_iter().take(10) {
            println!("  {hash} {cost}");
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let result = match args.next().as_deref().and_then(|arg| arg.to_str()) {
        Some("run") => options(args).and_then(execute),
        Some("sms-worker") => {
            std::panic::set_hook(Box::new(|_| {}));
            sms_worker()
        }
        Some("summary") => {
            let first = args.next();
            let hashes = first.as_deref().is_some_and(|arg| arg == "--hashes");
            match (if hashes { args.next() } else { first }, args.next()) {
                (Some(path), None) => summary(Path::new(&path), hashes),
                _ => Err(USAGE.into()),
            }
        }
        Some("--help" | "-h") => {
            println!("{USAGE}");
            Ok(())
        }
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atari_routes_never_enter_a_legacy_runner() {
        let mut bytes = vec![0; 4096];
        bytes[0] = 0xff;

        let (named, _) = route(Path::new("game.a26"), &bytes, FamilyChoice::Auto, false);
        assert!(matches!(named, Route::Unsupported(Family::Atari2600)));

        let (undecided, _) = route(Path::new("game.bin"), &bytes, FamilyChoice::Auto, false);
        assert!(matches!(undecided, Route::AmbiguousAtari));

        let (forced, _) = route(
            Path::new("game.bin"),
            &bytes,
            FamilyChoice::Explicit(Family::Atari2600),
            false,
        );
        assert!(matches!(forced, Route::Unsupported(Family::Atari2600)));
    }

    #[test]
    fn a_declared_family_needs_its_firmware_and_its_row_reads_back() {
        let folder = std::env::temp_dir().join(format!("compat-sweep-{}", std::process::id()));
        let args = ["--output", "x", "--family", "gamecom", "--bios-dir"].map(Into::into);
        let args = args.into_iter().chain([folder.into(), "game.bin".into()]);
        let options = options(args).unwrap_or_else(|error| panic!("{error}"));
        let (bytes, settings) = (vec![0xa1; 0x8000], &options.settings);
        let (route, _) = route(Path::new("game.bin"), &bytes, options.family, false);
        assert!(matches!(route, Route::Declared(Family::Gamecom)));

        let identity = identify_run(route, &bytes, settings, &mut None, &BTreeMap::new()).unwrap();
        let hints = run::SgHints::default();
        let output = Path::new("");
        let report = sweep(route, bytes, output, "", settings, Duration::ZERO, &hints).unwrap();
        assert_eq!(report["class"], "unavailable_bios");
        let slots = report["needs_firmware"].as_array().unwrap();
        assert!(!slots.is_empty());

        let identity = &identity;
        let row = serde_json::to_string(&Record { identity, report }).unwrap();
        let read: Identity = serde_json::from_str(&row).unwrap();
        assert!(read.valid(), "{row}");
    }
}
