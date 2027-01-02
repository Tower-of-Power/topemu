// SPDX-License-Identifier: MPL-2.0
//! Pure-disc 32X CD runner. All media and firmware pass normal admission.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    fmt, fs, io,
    num::NonZeroU64,
    ops::Range,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};
use top_content::firmware::{Folder, S32xCdFirmwareError, Slot};
use top_core::{
    Board, CdLoadError, CdToc, PortId, S32xCd, S32xCdFirmware, S32xCdProfile, System, Time,
};
use top_runtime::performance::{STAGES, Stage, X32CdGroup, measure};
use top_session::{NativeSession, X32CdCapture, X32CdCheckpoint, X32CdField, X32CdRunError};

pub const USAGE: &str = "top-run --32xcd DISC_OR_M3U FIELDS [--bios-dir DIR] [--cd-bios PATH] [--x32-m68k PATH] [--x32-master PATH] [--x32-slave PATH] [--c2-firmware] [--board usa|japan|europe] [--profile auto|exact|play] [--inputs FILE] [--warmup FIELDS | --range FIRST:END] [--expect-dreq-bytes N] [--measure] [--profile-groups] [--interpreter]";

#[derive(Debug)]
pub enum Error {
    Arguments(String),
    Io(PathBuf, io::Error),
    Import(PathBuf, top_content::DiscError),
    Firmware(S32xCdFirmwareError),
    Launch(CdLoadError),
    Script(PathBuf, usize),
    Input(u64, String),
    Run {
        field: u64,
        last: Time,
        error: X32CdRunError,
    },
    State(Time, top_core::StateError),
    Diverged {
        field: u64,
        cut: Time,
        pass: &'static str,
    },
    Timeout {
        cut: Time,
        last_lba: Option<i32>,
        bytes: u64,
        minimum: u64,
    },
    Pmu,
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Arguments(reason) => write!(out, "{reason}\n{USAGE}"),
            Self::Io(path, source) => write!(out, "{}: {source}", path.display()),
            Self::Import(path, source) => write!(out, "disc import {}: {source}", path.display()),
            Self::Firmware(error) => write!(out, "32X CD firmware: {error:?}"),
            Self::Launch(error) => write!(out, "32X CD power-on: {error:?}"),
            Self::Script(path, line) => write!(
                out,
                "{}:{line}: expected FIELD pad PORT MASK, FIELD swap INDEX, or FIELD cut MD_TICK",
                path.display()
            ),
            Self::Input(field, error) => write!(out, "field {field} input: {error}"),
            Self::Run { field, last, error } => {
                write!(out, "field {field}, last completed cut {last:?}: {error:?}")
            }
            Self::State(cut, error) => write!(out, "state hash at {cut:?}: {error:?}"),
            Self::Diverged { field, cut, pass } => {
                write!(out, "{pass} diverged at field {field}, cut {cut:?}")
            }
            Self::Timeout {
                cut,
                last_lba,
                bytes,
                minimum,
            } => write!(
                out,
                "DREQ timeout at {cut:?}: {bytes} of {minimum} required read bytes, last decoded LBA {last_lba:?}"
            ),
            Self::Pmu => write!(
                out,
                "retired user instructions unavailable (Linux PMU denied, lost, or multiplexed)"
            ),
        }
    }
}

struct Options {
    disc: PathBuf,
    fields: u64,
    range: Range<u64>,
    bios_dir: Option<PathBuf>,
    slots: [Option<PathBuf>; 4],
    c2_firmware: bool,
    board: Board,
    profile: S32xCdProfile,
    script: Option<PathBuf>,
    expected_dreq: Option<u64>,
    measure: bool,
    profile_groups: bool,
    interpreter: bool,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Self, Error> {
        let disc = args
            .next()
            .map(PathBuf::from)
            .ok_or_else(|| argument("disc path"))?;
        let fields = number(args.next(), "field count")?;
        let mut options = Self {
            disc,
            fields,
            range: 0..fields,
            bios_dir: None,
            slots: Default::default(),
            c2_firmware: false,
            board: Board::EARLY_NTSC,
            profile: preferred_profile(),
            script: None,
            expected_dreq: None,
            measure: false,
            profile_groups: false,
            interpreter: false,
        };
        let mut range_set = false;
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--bios-dir") => options.bios_dir = Some(path(&mut args, "--bios-dir")?),
                Some("--cd-bios") => options.slots[0] = Some(path(&mut args, "--cd-bios")?),
                Some("--x32-m68k") => options.slots[1] = Some(path(&mut args, "--x32-m68k")?),
                Some("--x32-master") => options.slots[2] = Some(path(&mut args, "--x32-master")?),
                Some("--x32-slave") => options.slots[3] = Some(path(&mut args, "--x32-slave")?),
                Some("--c2-firmware") => options.c2_firmware = true,
                Some("--inputs") => options.script = Some(path(&mut args, "--inputs")?),
                Some("--measure") => options.measure = true,
                Some("--profile-groups") => options.profile_groups = true,
                Some("--interpreter") => options.interpreter = true,
                Some("--expect-dreq-bytes") => {
                    options.expected_dreq = Some(number(args.next(), "--expect-dreq-bytes")?);
                }
                Some("--board") => match args.next().as_deref().and_then(|s| s.to_str()) {
                    Some("usa") => options.board = Board::EARLY_NTSC,
                    Some("japan") => {
                        options.board = Board {
                            overseas: false,
                            ..Board::EARLY_NTSC
                        }
                    }
                    Some("europe") => {
                        options.board = Board {
                            pal: true,
                            ..Board::EARLY_NTSC
                        }
                    }
                    _ => return Err(argument("--board")),
                },
                Some("--profile") => {
                    options.profile = match args.next().as_deref().and_then(|s| s.to_str()) {
                        Some("auto") => preferred_profile(),
                        Some("exact") => S32xCdProfile::Exact,
                        Some("play") => S32xCdProfile::Play,
                        _ => return Err(argument("--profile")),
                    };
                }
                Some("--warmup") if !range_set => {
                    options.range.start = number(args.next(), "--warmup")?;
                    range_set = true;
                }
                Some("--range") if !range_set => {
                    let bounds = args.next().ok_or_else(|| argument("--range"))?;
                    let (start, end) = bounds
                        .to_str()
                        .and_then(|s| s.split_once(':'))
                        .ok_or_else(|| argument("--range"))?;
                    options.range = start.parse().map_err(|_| argument("--range"))?
                        ..end.parse().map_err(|_| argument("--range"))?;
                    range_set = true;
                }
                _ => {
                    return Err(Error::Arguments(format!(
                        "unexpected argument {}",
                        arg.display()
                    )));
                }
            }
        }
        if options.range.is_empty() || options.range.end > fields {
            return Err(argument("half-open field range within FIELDS"));
        }
        if !options.profile.available() {
            return Err(Error::Launch(CdLoadError::InvalidProfile));
        }
        if options.profile_groups && options.profile != S32xCdProfile::Play {
            return Err(Error::Arguments("--profile-groups requires Play".into()));
        }
        Ok(options)
    }
}

fn preferred_profile() -> S32xCdProfile {
    if S32xCdProfile::Play.available() {
        S32xCdProfile::Play
    } else {
        S32xCdProfile::Exact
    }
}

fn argument(name: &str) -> Error {
    Error::Arguments(format!("missing or invalid {name}"))
}

fn number(arg: Option<OsString>, name: &str) -> Result<u64, Error> {
    arg.and_then(|s| s.to_str()?.parse().ok())
        .ok_or_else(|| argument(name))
}

fn path(args: &mut impl Iterator<Item = OsString>, name: &str) -> Result<PathBuf, Error> {
    args.next().map(PathBuf::from).ok_or_else(|| argument(name))
}

struct Prepared {
    board: Board,
    profile: S32xCdProfile,
    firmware: S32xCdFirmware,
    discs: Vec<CdToc>,
    inserted: u32,
    /// Play runs the SH-2s as host code.
    native: bool,
}

impl Prepared {
    fn admit(options: &Options) -> Result<Self, Error> {
        let region = top_core::cd_region_from_board(options.board)
            .ok_or(Error::Firmware(S32xCdFirmwareError::UnsupportedBoard))?;
        let slots = [
            Slot::for_cd(region),
            Slot::Mars68k,
            Slot::MarsMaster,
            Slot::MarsSlave,
        ];
        let folder = options
            .bios_dir
            .as_ref()
            .map(|dir| Folder::scan_for(dir, &slots).map_err(|error| Error::Io(dir.clone(), error)))
            .transpose()?
            .unwrap_or_default();
        let override_path = |slot| {
            slots
                .iter()
                .position(|&id| id == slot)
                .and_then(|i| options.slots[i].clone())
        };
        let firmware = if options.c2_firmware {
            folder.x32cd_firmware_with_c2_doubles(options.board, override_path)
        } else {
            folder.x32cd_firmware(options.board, override_path)
        }
        .map_err(Error::Firmware)?;
        let (paths, inserted) = top_runtime::mdcd::disc_set_selection(&options.disc)
            .map_err(|error| Error::Io(options.disc.clone(), error))?;
        let discs = paths
            .into_iter()
            .map(|path| {
                top_content::stream_disc(
                    &path,
                    &top_content::ImportOptions::default(),
                    &top_content::StreamOptions::default(),
                )
                .map(|disc| disc.into_parts().0)
                .map_err(|error| Error::Import(path, error))
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            board: options.board,
            profile: options.profile,
            firmware,
            discs,
            inserted: u32::try_from(inserted).expect("validated disc set"),
            native: options.profile == S32xCdProfile::Play && !options.interpreter,
        })
    }

    fn session(&self) -> Result<NativeSession<S32xCd>, Error> {
        let system = System::<S32xCd>::power_on_32xcd_disc_with_profile(
            self.board,
            top_core::MdOptions::default(),
            self.profile,
            self.firmware.clone(),
            self.discs.clone(),
            Some(self.inserted),
            NonZeroU64::MIN,
        )
        .map_err(Error::Launch)?;
        let mut session = NativeSession::new_x32cd(system);
        if self.native {
            session.set_sh2_engines(top_runtime::launch::sh2::engines());
        }
        Ok(session)
    }

    fn replay(&self, checkpoint: &X32CdCheckpoint) -> Result<NativeSession<S32xCd>, Error> {
        let mut session = self.session()?;
        session
            .restore_x32cd_checkpoint(checkpoint)
            .map_err(|error| Error::State(session.cut(), error))?;
        Ok(session)
    }
}

#[derive(Default)]
struct FieldCommands {
    events: Vec<Input>,
    cuts: Vec<Time>,
}

enum Input {
    Pad(PortId, u16),
    Swap(u32),
}

#[derive(Default)]
struct Script {
    fields: BTreeMap<u64, FieldCommands>,
    digest: [u8; 32],
}

impl Script {
    fn read(path: Option<&Path>, fields: u64) -> Result<Self, Error> {
        let mut script = Self {
            digest: Sha256::digest([]).into(),
            ..Self::default()
        };
        let Some(path) = path else { return Ok(script) };
        let text = fs::read_to_string(path).map_err(|error| Error::Io(path.into(), error))?;
        script.digest = Sha256::digest(text.as_bytes()).into();
        for (line, text) in text.lines().enumerate() {
            let error = || Error::Script(path.into(), line + 1);
            let mut words = text.split('#').next().unwrap_or("").split_whitespace();
            let Some(index) = words.next() else { continue };
            let index = index
                .parse()
                .ok()
                .filter(|&i| i < fields)
                .ok_or_else(error)?;
            let commands = script.fields.entry(index).or_default();
            match words.next() {
                Some("pad") => {
                    let port = match words.next() {
                        Some("1") => PortId::One,
                        Some("2") => PortId::Two,
                        _ => return Err(error()),
                    };
                    let mask = words.next().ok_or_else(error)?;
                    let pad = if let Some(hex) = mask.strip_prefix("0x") {
                        u16::from_str_radix(hex, 16)
                    } else {
                        mask.parse()
                    }
                    .map_err(|_| error())?;
                    commands.events.push(Input::Pad(port, pad));
                }
                Some("swap") => {
                    let index = words
                        .next()
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(error)?;
                    commands.events.push(Input::Swap(index));
                }
                Some("cut") => {
                    let edge = words
                        .next()
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(error)?;
                    commands.cuts.push(Time::md(edge));
                }
                _ => return Err(error()),
            }
            if words.next().is_some() {
                return Err(error());
            }
        }
        Ok(script)
    }
}

fn inputs(session: &mut NativeSession<S32xCd>, field: u64, events: &[Input]) -> Result<(), Error> {
    for input in events {
        match *input {
            Input::Pad(port, pressed) => session
                .submit_x32cd_pad(port, pressed)
                .map_err(|error| Error::Input(field, format!("{error:?}")))?,
            Input::Swap(index) => {
                let media = session.x32cd_media_control();
                if index >= media.image_count() {
                    return Err(Error::Input(
                        field,
                        format!("disc {index} is outside the playlist"),
                    ));
                }
                let refused = |error| Error::Input(field, format!("{error:?}"));
                media.set_ejected(true).map_err(refused)?;
                media.set_image_index(index).map_err(refused)?;
                media.set_ejected(false).map_err(refused)?;
            }
        }
    }
    Ok(())
}

#[derive(Debug, Eq, PartialEq)]
struct Report {
    field: X32CdField,
    state: u64,
}

#[derive(Clone, Copy)]
enum TimedPass {
    Plain(X32CdCapture),
    Groups,
}

impl TimedPass {
    fn capture(self) -> X32CdCapture {
        match self {
            Self::Plain(capture) => capture,
            Self::Groups => X32CdCapture::Layers,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Plain(X32CdCapture::Layers) => "layered A/V measurement",
            Self::Plain(X32CdCapture::Composite) => "composite A/V measurement",
            Self::Plain(X32CdCapture::Off) => "A/V-off measurement",
            Self::Groups => "performance group measurement",
        }
    }
}

fn run(
    mut session: NativeSession<S32xCd>,
    options: &Options,
    script: &Script,
    expected: Option<&[Report]>,
    timed: Option<TimedPass>,
) -> Result<(Vec<Report>, Vec<[u64; STAGES]>), Error> {
    let mut reports = Vec::new();
    let mut instructions = Vec::new();
    let capture = timed.map_or(X32CdCapture::Layers, TimedPass::capture);
    for field in 0..options.fields {
        let cuts = if let Some(commands) = script.fields.get(&field) {
            inputs(&mut session, field, &commands.events)?;
            commands.cuts.as_slice()
        } else {
            &[]
        };
        let last = session.cut();
        let measured = timed.filter(|_| options.range.contains(&field));
        let (result, count) = if let Some(pass) = measured {
            let (result, measurement) = match pass {
                TimedPass::Plain(_) => measure(true, Stage::Scheduler, |_| {
                    session.run_x32cd_field(cuts, capture, false)
                }),
                TimedPass::Groups => measure(true, Stage::Presentation, |hooks| {
                    session.set_profiling(Some(hooks));
                    let result = session.run_x32cd_field(cuts, capture, false);
                    session.set_profiling(None);
                    result
                }),
            };
            (result, measurement.instructions)
        } else {
            (
                session.run_x32cd_field(cuts, capture, timed.is_none()),
                None,
            )
        };
        let completed = result.map_err(|error| Error::Run { field, last, error })?;
        let state = session
            .x32cd_state_hash()
            .map_err(|error| Error::State(completed.end, error))?;
        let report = Report {
            field: completed,
            state,
        };
        if let Some(expected) = expected {
            let prior = &expected[usize::try_from(field).expect("recorded field")];
            let matches = if timed.is_some() {
                prior.state == report.state
                    && prior.field.start == report.field.start
                    && prior.field.end == report.field.end
                    && prior.field.sh_retired == report.field.sh_retired
                    && match capture {
                        X32CdCapture::Off => report.field.av.is_none(),
                        X32CdCapture::Layers => prior.field.av == report.field.av,
                        X32CdCapture::Composite => {
                            prior.field.av.map(|mut av| {
                                av.md = None;
                                av.mars = None;
                                av
                            }) == report.field.av
                        }
                    }
            } else {
                prior == &report
            };
            if !matches {
                let pass = timed.map_or("A/V replay", TimedPass::label);
                return Err(Error::Diverged {
                    field,
                    cut: report.field.end,
                    pass,
                });
            }
        } else {
            reports.push(report);
        }
        if measured.is_some() {
            instructions.push(count.ok_or(Error::Pmu)?);
        }
    }
    Ok((reports, instructions))
}

pub fn dispatch(args: impl Iterator<Item = OsString>) -> Result<(), Error> {
    let options = Options::parse(args)?;
    let script = Script::read(options.script.as_deref(), options.fields)?;
    let launch = Prepared::admit(&options)?;
    let mut session = launch.session()?;
    let (machine, media) = session.x32cd_identity();
    let start = session
        .x32cd_checkpoint()
        .map_err(|error| Error::State(session.cut(), error))?;
    println!(
        "32xcd profile={:?} machine={} media={} input_sha256={:x} fields={}..{}",
        launch.profile,
        hex(&machine),
        hex(&media),
        sha2::digest::Output::<Sha256>::from(script.digest),
        options.range.start,
        options.range.end,
    );
    if std::env::var_os("TOP_ONE_PASS").is_some() {
        for field in 0..options.fields {
            let cuts = if let Some(commands) = script.fields.get(&field) {
                inputs(&mut session, field, &commands.events)?;
                commands.cuts.as_slice()
            } else {
                &[]
            };
            let last = session.cut();
            let (result, measurement) = measure(true, Stage::Scheduler, |_| {
                session.run_x32cd_field(cuts, X32CdCapture::Composite, false)
            });
            let report = result.map_err(|error| Error::Run { field, last, error })?;
            let wall: std::time::Duration = measurement.wall.iter().sum();
            let count: u64 = measurement.instructions.map_or(0, |n| n.iter().sum());
            println!(
                "T {field} ns={} instructions={count} sh={:?}",
                wall.as_nanos(),
                report.sh_retired
            );
            for (cpu, row) in top_core::sh2_counts::COUNTS.iter().enumerate() {
                let row: Vec<String> = row
                    .iter()
                    .map(|n| n.load(std::sync::atomic::Ordering::Relaxed).to_string())
                    .collect();
                println!("K {field} {cpu} {}", row.join(" "));
            }
        }
        let state = session
            .x32cd_state_hash()
            .map_err(|error| Error::State(session.cut(), error))?;
        println!("T state={state:016x}");
        return Ok(());
    }
    let (expected, _) = run(session, &options, &script, None, None)?;
    run(
        launch.replay(&start)?,
        &options,
        &script,
        Some(&expected),
        None,
    )?;
    if let Some(minimum) = options.expected_dreq {
        let bytes = expected
            .iter()
            .map(|report| report.field.dreq_dma_read_bytes)
            .sum();
        if bytes < minimum {
            return Err(Error::Timeout {
                cut: expected.last().expect("nonempty field range").field.end,
                last_lba: expected
                    .iter()
                    .rev()
                    .find_map(|report| report.field.decoded_lbas.last().copied()),
                bytes,
                minimum,
            });
        }
    }
    for (index, record) in (0..)
        .zip(&expected)
        .filter(|(index, _)| options.range.contains(index))
    {
        let field = &record.field;
        let av = field.av.expect("capture enabled");
        println!(
            "{index} start={} end={} state={:016x} md={} mars={} composite={} pcm={} samples={} decoded_sectors={} lbas={:?} dreq_dma_read_bytes={} sh_retired={:?}",
            field.start.edge,
            field.end.edge,
            record.state,
            digest(av.md),
            digest(av.mars),
            digest(av.composite),
            digest(av.pcm),
            av.samples,
            field.decoded_lbas.len(),
            field.decoded_lbas,
            field.dreq_dma_read_bytes,
            field.sh_retired,
        );
    }
    if options.measure {
        let measure = |capture| {
            run(
                launch.replay(&start)?,
                &options,
                &script,
                Some(&expected),
                Some(TimedPass::Plain(capture)),
            )
            .map(|(_, counts)| counts.into_iter().map(|counts| counts.iter().sum::<u64>()))
        };
        let layered = measure(X32CdCapture::Layers)?;
        let composite = measure(X32CdCapture::Composite)?;
        let off = measure(X32CdCapture::Off)?;
        for (field, ((layered, composite), off)) in
            options.range.clone().zip(layered.zip(composite).zip(off))
        {
            let av_delta = i128::from(layered) - i128::from(off);
            let layer_delta = i128::from(layered) - i128::from(composite);
            println!(
                "{field} retired_layered={layered} retired_composite={composite} retired_av_off={off} av_delta={av_delta} layer_delta={layer_delta}"
            );
        }
    }
    if options.profile_groups {
        let (_, counts) = run(
            launch.replay(&start)?,
            &options,
            &script,
            Some(&expected),
            Some(TimedPass::Groups),
        )?;
        print_profile_groups(options.range.zip(counts));
    }
    Ok(())
}

fn print_profile_groups(fields: impl Iterator<Item = (u64, [u64; STAGES])>) {
    for (field, counts) in fields {
        let total: u64 = counts.iter().sum();
        let sh_total = X32CdGroup::ShMaster.sum(&counts) + X32CdGroup::ShSlave.sum(&counts);
        println!("{field} profiled_user_instructions={total} sh_user_instructions={sh_total}");
        for group in X32CdGroup::ALL {
            println!(
                "{field} group={:?} user_instructions={}",
                group.label(),
                group.sum(&counts)
            );
        }
        for (stage, count) in Stage::ALL.iter().zip(&counts) {
            if *count != 0 {
                println!("{field} stage={stage:?} user_instructions={count}");
            }
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    use fmt::Write;
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(text, "{byte:02x}").expect("write to string");
    }
    text
}

fn digest(value: Option<u64>) -> String {
    value.map_or_else(|| "-".into(), |value| format!("{value:016x}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::RunOutcome;

    struct Fixture {
        root: tempfile::TempDir,
        options: Options,
    }

    impl Fixture {
        fn new(fields: u64) -> Self {
            let from = PathBuf::from(
                std::env::var_os("TOP_32XCD_FIXTURE_DIR").expect("build testroms/32xcd first"),
            );
            let root = tempfile::tempdir().unwrap();
            for member in ["pure-disc.cue", "pure-disc.bin"] {
                fs::copy(from.join(member), root.path().join(member)).unwrap();
            }
            let doubles = from.join("doubles");
            let options = Options {
                disc: root.path().join("pure-disc.cue"),
                fields,
                range: 0..fields,
                bios_dir: None,
                slots: [
                    "cd-bios.bin",
                    "x32-vectors.bin",
                    "sh-master.bin",
                    "sh-slave.bin",
                ]
                .map(|name| Some(doubles.join(name))),
                c2_firmware: true,
                board: Board::EARLY_NTSC,
                profile: S32xCdProfile::Exact,
                script: None,
                expected_dreq: None,
                measure: false,
                profile_groups: false,
                interpreter: false,
            };
            Self { root, options }
        }
    }

    #[test]
    fn c2_firmware_flag_is_opt_in() {
        let parse = |extra| {
            Options::parse(
                ["test.cue", "1"]
                    .into_iter()
                    .chain(extra)
                    .map(OsString::from),
            )
            .unwrap()
            .c2_firmware
        };
        assert!(!parse(None));
        assert!(parse(Some("--c2-firmware")));
    }

    #[test]
    #[ignore = "build testroms/32xcd and set TOP_32XCD_FIXTURE_DIR"]
    fn replays_authored_stream_with_all_av_enabled() {
        check_authored_stream(S32xCdProfile::Exact);
    }

    #[test]
    #[ignore = "build testroms/32xcd and set TOP_32XCD_FIXTURE_DIR"]
    fn replays_authored_stream_in_play() {
        assert_eq!(preferred_profile(), S32xCdProfile::Play);
        check_authored_stream(S32xCdProfile::Play);
    }

    #[test]
    #[ignore = "build testroms/32xcd and set TOP_32XCD_FIXTURE_DIR"]
    fn play_groups_partition_the_field_and_preserve_the_stream() {
        let mut fixture = Fixture::new(19);
        fixture.options.profile = S32xCdProfile::Play;
        let launch = Prepared::admit(&fixture.options).unwrap();
        let mut plain = launch.session().unwrap();
        for _ in 0..18 {
            plain
                .run_x32cd_field(&[], X32CdCapture::Layers, true)
                .unwrap();
        }
        let mut profiled = launch.replay(&plain.x32cd_checkpoint().unwrap()).unwrap();
        let cut = [Time::md(plain.cut().edge + 1012)];
        let expected = plain
            .run_x32cd_field(&cut, X32CdCapture::Layers, true)
            .unwrap();
        assert_eq!(expected.dreq_dma_read_bytes, 64);
        for sampled in [false, true] {
            let checkpoint = profiled.x32cd_checkpoint().unwrap();
            let run = |hooks| {
                profiled.set_profiling(Some(hooks));
                let result = profiled.run_x32cd_field(&cut, X32CdCapture::Layers, true);
                profiled.set_profiling(None);
                result.unwrap()
            };
            let (field, measurement) = if sampled {
                top_runtime::performance::measure_sampled(Stage::Presentation, run)
            } else {
                measure(false, Stage::Presentation, run)
            };
            assert_eq!(field, expected);
            assert!(X32CdGroup::SubCpu.sum(&measurement.work) > 0);
            assert_eq!(X32CdGroup::XDevices.sum(&measurement.work), 64);
            assert_eq!(profiled.x32cd_state_hash(), plain.x32cd_state_hash());
            for (group, retired) in [X32CdGroup::ShMaster, X32CdGroup::ShSlave]
                .into_iter()
                .zip(expected.sh_retired)
            {
                assert!(retired > 0);
                assert_eq!(group.sum(&measurement.work), retired);
                assert!(!group.sum(&measurement.wall).is_zero());
            }
            assert_eq!(
                X32CdGroup::ALL
                    .into_iter()
                    .map(|g| g.sum(&measurement.wall))
                    .sum::<std::time::Duration>(),
                measurement.wall.iter().sum::<std::time::Duration>()
            );
            profiled.restore_x32cd_checkpoint(&checkpoint).unwrap();
        }
    }

    fn check_authored_stream(profile: S32xCdProfile) {
        let mut fixture = Fixture::new(24);
        fixture.options.profile = profile;
        fixture.options.c2_firmware = false;
        assert!(matches!(
            Prepared::admit(&fixture.options),
            Err(Error::Firmware(S32xCdFirmwareError::InvalidDump {
                slot: Slot::CdUsa,
                ..
            }))
        ));
        fixture.options.c2_firmware = true;
        let launch = Prepared::admit(&fixture.options).unwrap();
        let mut session = launch.session().unwrap();
        let mut bytes = 0;
        let mut lbas = Vec::new();
        for _ in 0..fixture.options.fields {
            let start = session.x32cd_checkpoint().unwrap();
            let split = [Time::md(session.cut().edge + 1012)];
            let row = session
                .run_x32cd_field(&split, X32CdCapture::Layers, true)
                .unwrap();
            let av = row.av.unwrap();
            assert!(av.samples > 0);
            if row.start == Time::md(0) {
                assert_eq!(
                    (av.md, av.mars, av.composite, av.pcm),
                    (None, None, None, None)
                );
            } else {
                assert!(av.md.is_some() && av.mars.is_some() && av.composite.is_some());
                assert!(av.pcm.is_some());
            }
            lbas.extend(row.decoded_lbas.iter().copied());
            if row.dreq_dma_read_bytes != 0 {
                let mut replay = launch.replay(&start).unwrap();
                assert_eq!(
                    replay
                        .run_x32cd_field(&split, X32CdCapture::Layers, true)
                        .unwrap(),
                    row,
                );
                assert_eq!(
                    replay.x32cd_state_hash().unwrap(),
                    session.x32cd_state_hash().unwrap()
                );
                bytes += row.dreq_dma_read_bytes;
                if bytes >= 64 {
                    break;
                }
            }
        }
        assert_eq!(bytes, 64);
        assert!(lbas.windows(4).any(|lbas| lbas == [4, 5, 6, 7]));
    }

    #[test]
    #[ignore = "build testroms/32xcd and set TOP_32XCD_FIXTURE_DIR"]
    fn reports_streamed_read_fault_at_the_same_committed_cut() {
        let fixture = Fixture::new(24);
        let launch = Prepared::admit(&fixture.options).unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(fixture.root.path().join("pure-disc.bin"))
            .unwrap()
            .set_len(0)
            .unwrap();
        let script = Script::read(None, fixture.options.fields).unwrap();
        let fault = || {
            let Err(Error::Run {
                field,
                last,
                error: X32CdRunError::Stopped { cut, outcome, .. },
            }) = run(
                launch.session().unwrap(),
                &fixture.options,
                &script,
                None,
                None,
            )
            else {
                panic!("short read must stop the runner");
            };
            let RunOutcome::MediaFault {
                cut: reported,
                fault,
            } = *outcome
            else {
                panic!("short read must stop with a media fault: {outcome:?}");
            };
            assert_eq!(cut, reported);
            assert_ne!(cut, last);
            assert_eq!(fault.container, "CUE/BIN/ISO");
            (field, cut, fault)
        };
        assert_eq!(fault(), fault());
    }

    #[test]
    #[ignore = "build testroms/32xcd and set TOP_32XCD_FIXTURE_DIR"]
    fn swaps_the_streamed_playlist_at_a_recorded_cut() {
        let mut fixture = Fixture::new(3);
        let root = fixture.root.path();
        // A distinct cooked member lets the same playlist exercise both import paths.
        fs::write(root.join("second.iso"), vec![0x4d; 2048 * 16]).unwrap();
        fixture.options.disc = root.join("two.m3u");
        fs::write(&fixture.options.disc, "pure-disc.cue\nsecond.iso\n").unwrap();
        let path = root.join("inputs.txt");
        fs::write(&path, "1 swap 1\n2 swap 0\n").unwrap();
        let script = Script::read(Some(&path), fixture.options.fields).unwrap();
        let launch = Prepared::admit(&fixture.options).unwrap();
        let mut session = launch.session().unwrap();
        let identity = session.x32cd_identity();
        let media = session.x32cd_media_control();
        assert_eq!(media.image_count(), 2);
        assert!(media.set_image_index(1).is_err());
        assert_eq!(media.image_index(), 0);
        session
            .run_x32cd_field(&[], X32CdCapture::Layers, true)
            .unwrap();
        inputs(&mut session, 1, &script.fields[&1].events).unwrap();
        let media = session.x32cd_media_control();
        assert_eq!(media.image_index(), 1);
        assert!(!media.ejected());
        assert_eq!(session.x32cd_identity(), identity);
        let (expected, _) = run(
            launch.session().unwrap(),
            &fixture.options,
            &script,
            None,
            None,
        )
        .unwrap();
        run(
            launch.session().unwrap(),
            &fixture.options,
            &script,
            Some(&expected),
            None,
        )
        .unwrap();
    }
}
