// SPDX-License-Identifier: MPL-2.0
//! The retail windows of the Dreamcast measurements
//! (`docs/research/dc/performance.md`), headless: what a field costs with the
//! reference loop, with cached SH-4 blocks and with those blocks as host code,
//! and whether the three give the same picture, sound and state.
//!
//! ```text
//! dc-windows --boot FILE [--disc FILE] [--engine accurate|blocks|native]...
//!            [--window NAME]... [--states DIR | --save-states DIR] [--cut]
//!            [--cache-blocks N] [--shared-drawing] [--fields]
//! ```
//!
//! Without `--engine` all three run. The first one named is the reference of
//! the others. Without `--window` every window runs that the media allow.
//!
//! `--save-states` runs the reference loop from power on and writes the state
//! before each window. When the folder has the state of an earlier window, it
//! goes on from there, so the work can be split over several short runs with
//! `--window`. Use a new folder for other media or another version of the
//! console. `--states` starts each window from its file, so a later run needs
//! only the fields of the windows. Without either, each engine runs from power
//! on. A state file holds guest memory: keep it out of the repository.
//!
//! `--cut` saves and loads at a third of each window, and at two thirds goes
//! back to that state and runs the middle third again. The digests must not
//! change. The cost per field then counts the fields that ran twice.
//!
//! `--cache-blocks` sets how many blocks the block engine keeps, to compare
//! sizes with one executable. It changes the cost and nothing else. `--fields`
//! also prints every field, to find out which one is the worst and why.
//!
//! `--shared-drawing` draws with the threads of a session too. The instructions
//! are then only those of the emulation thread, with its own part of the
//! drawing. Without it they are all there are, so the two together give the
//! share that other threads took.
//!
//! Each window of the engine `native` says whether its blocks ran as host code.
//! When the host refuses to make a backend, that engine is left out, with the
//! reason. When the backend is lost in the middle of a run, the interpreter runs
//! the rest, and the reason stands under that window and all later ones. The
//! other engines are compared in both cases.
//!
//! The exit code is a failure when an engine differs from the first one, when
//! a digest is not the one of the page, or when host code was asked for and
//! was refused or lost. A digest that differs from the page in the reference
//! loop too means that the page is out of date, or that the media are others.

use std::{
    collections::BTreeSet,
    fs::File,
    io::Read,
    num::NonZeroU64,
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};

use sha1::Sha1;
use sha2::{Digest, Sha256};
use top_content::{ImportOptions, StreamOptions, stream_disc};
use top_core::{
    FileError, RunOutcome, Slot, System,
    av::{FrameSink, PcmBatch, PixelCode, Span},
    dc::{
        ConsoleProfile, ConsoleRegion, ControllerCondition, Dc, DcBlockRunner, DcExt, DiscSet,
        FillProfile, Machine, NativeBlocks, NativeFailure, NativeStatus, PowerOn, Setup,
        Sh4PlayConfig, run::RunSinks,
    },
};
use top_host_api::DevicePath;
use top_runtime::{
    launch::dc::{CivilTime, drawing, native_blocks},
    performance::{self, Stage},
};
use top_state::file::Directory;

/// SHA-1 of the boot ROM behind the digests of the page.
const BOOT_SHA1: &str = "8951d1bb219ab2ff8583033d2119c899cc81f18c";
/// Sound and picture go to the caller, so this stage is all that is measured.
const STAGE: Stage = Stage::Scheduler;

/// Some fields in a row of one run from power on. The first field is 1.
#[derive(Clone, Copy)]
struct Window {
    name: &'static str,
    /// Whether the run has the disc in the drive.
    disc: bool,
    first: u64,
    last: u64,
    /// First 16 digits of the digests of the page: picture and sound.
    page: Option<[&'static str; 2]>,
}

const fn window(
    name: &'static str,
    disc: bool,
    first: u64,
    last: u64,
    video: &'static str,
    pcm: &'static str,
) -> Window {
    Window {
        name,
        disc,
        first,
        last,
        page: Some([video, pcm]),
    }
}

const WINDOWS: [Window; 15] = [
    window("boot", false, 1, 60, "5193ab9f548cc70a", "f5bb1bbc134da1dd"),
    window(
        "menu",
        false,
        421,
        450,
        "ae281805c697305d",
        "9884ac5d93f3872e",
    ),
    window(
        "disc",
        true,
        241,
        300,
        "89a1590959438908",
        "fb076f7e6d9740c9",
    ),
    Window {
        name: "at-550",
        disc: true,
        first: 550,
        last: 550,
        page: None,
    },
    Window {
        name: "at-850",
        disc: true,
        first: 850,
        last: 850,
        page: None,
    },
    Window {
        name: "at-1150",
        disc: true,
        first: 1150,
        last: 1150,
        page: None,
    },
    window(
        "arcade",
        true,
        1351,
        1380,
        "ec0f13400c6ca2f2",
        "ec2923b146bafd78",
    ),
    Window {
        name: "at-1650",
        disc: true,
        first: 1650,
        last: 1650,
        page: None,
    },
    Window {
        name: "at-1950",
        disc: true,
        first: 1950,
        last: 1950,
        page: None,
    },
    window(
        "select",
        true,
        2251,
        2280,
        "db81459707ee7af4",
        "3c5036e0d487ea76",
    ),
    Window {
        name: "at-2550",
        disc: true,
        first: 2550,
        last: 2550,
        page: None,
    },
    Window {
        name: "at-2850",
        disc: true,
        first: 2850,
        last: 2850,
        page: None,
    },
    Window {
        name: "at-3150",
        disc: true,
        first: 3150,
        last: 3150,
        page: None,
    },
    window(
        "loaded",
        true,
        3361,
        3420,
        "093ba1867a4f08ab",
        "544d2a45d0a9c4cc",
    ),
    window(
        "stage1",
        true,
        3601,
        3660,
        "161863d74e30cde2",
        "9469bae0d27e238e",
    ),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Engine {
    /// The reference loop.
    Accurate,
    /// Cached blocks in the interpreter.
    Blocks,
    /// Cached blocks as host code.
    Native,
}

/// The pixel codes and the sound of one field, as the page hashes them.
#[derive(Default)]
struct Sink {
    video: Vec<u8>,
    pcm: Vec<u8>,
}

impl FrameSink for Sink {
    fn span(&mut self, _: Span, codes: &[PixelCode]) {
        for code in codes {
            self.video.extend_from_slice(&code.0.to_le_bytes());
        }
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        for sample in batch.frames.iter().flatten() {
            self.pcm.extend_from_slice(&sample.to_le_bytes());
        }
    }
}

/// Host cost of the fields that ran in a window.
#[derive(Default)]
struct Cost {
    fields: u32,
    wall: Duration,
    /// Sum and worst field. `None` without a performance counter.
    instructions: Option<[u64; 2]>,
}

impl Cost {
    fn add(&mut self, wall: Duration, instructions: Option<u64>) {
        let before = if self.fields == 0 {
            Some([0; 2])
        } else {
            self.instructions
        };
        self.instructions = before
            .zip(instructions)
            .map(|([sum, worst], n)| [sum + n, worst.max(n)]);
        self.fields += 1;
        self.wall += wall;
    }
}

/// Counts of SH-4 instructions.
#[derive(Clone, Copy, Default)]
struct Guest {
    /// Ran in blocks, as host code or not.
    blocks: u64,
    /// Those of the blocks that ran as host code.
    native: u64,
    /// Single steps of the reference interpreter, where no block can run.
    exact: u64,
    /// Turns of idle loops that were skipped.
    idle: u64,
}

impl Guest {
    const fn since(self, start: Self) -> Self {
        Self {
            blocks: self.blocks - start.blocks,
            native: self.native - start.native,
            exact: self.exact - start.exact,
            idle: self.idle - start.idle,
        }
    }
}

/// Makes the backend for host code, or says why the host has none.
type MakeNative = fn() -> Result<Box<dyn NativeBlocks>, String>;

/// What one engine gave for one window.
struct Row {
    engine: Engine,
    /// First 16 digits of the digests of picture and sound.
    digests: [String; 2],
    state: u64,
    cost: Cost,
    guest: Guest,
    /// Whether blocks ran as host code. `None` for the other engines.
    native: Option<NativeStatus>,
    /// Counters of the block engine since power on.
    counters: Vec<String>,
    /// What each field cost, in the order in which they ran.
    fields: Vec<String>,
}

struct Rig {
    system: System<Dc>,
    recovery: Slot<Machine>,
    blocks: Option<DcBlockRunner>,
    disc: bool,
    /// The button that is down. `None` when a loaded state may hold another.
    held: Option<u16>,
    /// Whether the threads of a session help to draw.
    shared: bool,
}

impl Rig {
    /// The engine `Native` needs the backend. The others have none.
    fn new(
        engine: Engine,
        backend: Option<Box<dyn NativeBlocks>>,
        config: Sh4PlayConfig,
        boot: &[u8],
        discs: DiscSet,
    ) -> Result<Self, String> {
        let disc = !discs.discs().is_empty();
        let setup = Setup {
            profile: ConsoleProfile::retail(ConsoleRegion::NorthAmerica),
            boot: boot.into(),
            flash: None,
            discs,
            date: CivilTime::new(1_000_000_000).ok_or("the date does not exist")?,
            power: PowerOn {
                seed: 0,
                profile: FillProfile::Zeros,
            },
        };
        let system = Dc::power_on(setup, NonZeroU64::MIN)
            .map_err(|error| format!("no console: {error:?}"))?;
        let mut blocks = (engine != Engine::Accurate).then(|| DcBlockRunner::new(config));
        if let Some(blocks) = &mut blocks {
            blocks.set_native_blocks(backend);
        }
        Ok(Self {
            recovery: system.slot(),
            system,
            blocks,
            disc,
            held: None,
            shared: false,
        })
    }

    /// The buttons of the page before the next field.
    fn input(&mut self) -> Result<(), String> {
        let done = self.system.dc_fields_completed();
        let down = self.disc && done % 48 < 6;
        let button = if down && (960..=2213).contains(&done) {
            ControllerCondition::START
        } else if down && (2256..=3365).contains(&done) {
            ControllerCondition::A
        } else {
            0
        };
        if self.held != Some(button) {
            let mut pad = ControllerCondition::idle();
            pad.buttons &= !button;
            self.system
                .dc_set_controller(DevicePath::port(0), Some(pad))
                .map_err(|error| format!("no controller: {error:?}"))?;
            self.held = Some(button);
        }
        Ok(())
    }

    /// Runs one field into `sink`. Only the run calls count as its cost.
    fn field(&mut self, sink: &mut Sink) -> Result<(Duration, Option<u64>), String> {
        self.input()?;
        let before = self.system.dc_fields_completed();
        let (mut wall, mut instructions) = (Duration::ZERO, Some(0));
        while self.system.dc_fields_completed() == before {
            let target = self
                .system
                .dc_field_candidate()
                .ok_or("the program leaves no field to end")?;
            let mut exec = drawing(self.shared);
            let (outcome, sample) = performance::measure(true, STAGE, |_| {
                if let Some(blocks) = &mut self.blocks {
                    let sinks = RunSinks {
                        frame: &mut *sink,
                        aux: None::<&mut ()>,
                        traffic: None,
                    };
                    self.system.run_dc_blocks(
                        &mut exec,
                        target,
                        &mut self.recovery,
                        sinks,
                        blocks,
                        None,
                    )
                } else {
                    self.system
                        .run_dc_with_output(&mut exec, target, &mut self.recovery, sink)
                }
            });
            if outcome != RunOutcome::Reached(target) {
                return Err(format!("field {} stopped: {outcome:?}", before + 1));
            }
            wall += sample.wall[STAGE as usize];
            instructions = instructions
                .zip(sample.instructions)
                .map(|(sum, n)| sum + n[STAGE as usize]);
        }
        Ok((wall, instructions))
    }

    fn save(&self) -> Result<Vec<u8>, String> {
        let refused = |error: FileError| format!("the state was not saved: {error:?}");
        let mut scratch = self.system.state_scratch();
        let (length, _) = self
            .system
            .dc_file_requirements(&mut scratch)
            .map_err(refused)?;
        let mut state = vec![0; length];
        let length = self
            .system
            .dc_save_file(&mut state, &mut scratch)
            .map_err(refused)?;
        state.truncate(length);
        Ok(state)
    }

    fn load(&mut self, state: &[u8]) -> Result<(), String> {
        let refused = |error: FileError| format!("the state was not loaded: {error:?}");
        let mut scratch = self.system.state_scratch();
        let (_, entries) = self
            .system
            .dc_file_requirements(&mut scratch)
            .map_err(refused)?;
        let mut directory = Directory::try_new(entries).map_err(refused)?;
        self.system
            .dc_load_file(state, &mut scratch, &mut directory)
            .map_err(refused)?;
        self.held = None;
        Ok(())
    }

    fn hash(&mut self) -> Result<u64, String> {
        let (mut scratch, mut cache) = self.system.hash_tools();
        self.system
            .state_hash(&mut scratch, &mut cache)
            .map_err(|error| format!("the state has no hash: {error:?}"))
    }

    fn guest(&self) -> Guest {
        self.blocks
            .as_ref()
            .map(|blocks| {
                let engine = blocks.engine();
                let stats = engine.stats();
                Guest {
                    blocks: stats.block_instructions,
                    native: engine.native_stats().instructions,
                    exact: stats.exact_instructions,
                    idle: stats.idle_instructions,
                }
            })
            .unwrap_or_default()
    }

    /// Lookups in the block cache, blocks built and blocks evicted.
    fn cache(&self) -> [u64; 3] {
        self.blocks
            .as_ref()
            .map(|blocks| {
                let stats = blocks.engine().cache_stats();
                [stats.hits + stats.misses, stats.insertions, stats.evictions]
            })
            .unwrap_or_default()
    }

    fn counters(&self) -> Vec<String> {
        self.blocks
            .as_ref()
            .map(|blocks| {
                let engine = blocks.engine();
                vec![
                    format!("{:?}", engine.stats()),
                    format!("{:?}", engine.fast_mem_stats()),
                    format!("{:?}", engine.cache_stats()),
                    format!("{:?}", engine.native_stats()),
                ]
            })
            .unwrap_or_default()
    }

    /// Runs the fields of `window`, whose first one is the next.
    fn run(&mut self, engine: Engine, window: &Window, cut: bool) -> Result<Row, String> {
        let start = self.guest();
        let count = usize::try_from(window.last - window.first + 1).map_err(|e| e.to_string())?;
        let third = count / 3;
        let mut cost = Cost::default();
        let mut fields: Vec<[[u8; 32]; 2]> = Vec::with_capacity(count);
        let mut kept: Option<Vec<u8>> = None;
        let mut returned = !cut;
        let mut lines = Vec::with_capacity(count);
        while fields.len() < count {
            if cut && kept.is_none() && fields.len() == third {
                let state = self.save()?;
                self.load(&state)?;
                kept = Some(state);
            }
            if !returned && fields.len() == 2 * third {
                self.load(kept.as_deref().unwrap_or_default())?;
                fields.truncate(third);
                returned = true;
            }
            let mut sink = Sink::default();
            let (before, cache) = (self.guest(), self.cache());
            let (wall, instructions) = self.field(&mut sink)?;
            cost.add(wall, instructions);
            let (guest, after) = (self.guest().since(before), self.cache());
            let [lookups, built, evicted] = [0, 1, 2].map(|part| after[part] - cache[part]);
            lines.push(format!(
                "field {}: {} k instructions, {} SH-4 in blocks, {} in single steps, \
                 {lookups} lookups, {built} blocks built, {evicted} evicted",
                self.system.dc_fields_completed(),
                instructions.unwrap_or(0) / 1000,
                guest.blocks,
                guest.exact,
            ));
            fields.push([&sink.video, &sink.pcm].map(|bytes| Sha256::digest(bytes).into()));
        }
        let digests = [0, 1].map(|part| {
            let mut all = Sha256::new();
            for field in &fields {
                all.update(field[part]);
            }
            format!("{:x}", all.finalize())[..16].to_owned()
        });
        let blocks = self.blocks.as_ref();
        let native = blocks.map(|blocks| blocks.engine().native_status());
        Ok(Row {
            engine,
            digests,
            guest: self.guest().since(start),
            native: native.filter(|_| engine == Engine::Native),
            state: self.hash()?,
            cost,
            counters: self.counters(),
            fields: lines,
        })
    }
}

/// Where the state before a window comes from or goes to.
#[derive(Clone, Copy)]
enum States<'a> {
    None,
    /// The windows are those whose states the run may go on from.
    Save(&'a Path, &'a [Window]),
    Load(&'a Path),
}

fn state_file(folder: &Path, window: &Window) -> PathBuf {
    folder.join(format!("{}.state", window.name))
}

/// The file in `folder` that is nearest before `window`, or its own. Only files
/// after `done` fields count.
fn latest(folder: &Path, known: &[Window], window: &Window, done: u64) -> Option<PathBuf> {
    known
        .iter()
        .filter(|known| known.disc == window.disc)
        .filter(|known| known.first > done + 1 && known.first <= window.first)
        .map(|known| (known.first, state_file(folder, known)))
        .filter(|(_, path)| path.exists())
        .max_by_key(|&(first, _)| first)
        .map(|(_, path)| path)
}

/// Runs `windows`, in the order of their fields, in the console of `rig`.
fn measure(
    mut rig: Rig,
    engine: Engine,
    windows: &[Window],
    states: States<'_>,
    cut: bool,
) -> Result<Vec<Row>, String> {
    let mut rows = Vec::new();
    for window in windows {
        let problem = |path: &Path, error: std::io::Error| format!("{}: {error}", path.display());
        let from = match states {
            States::Load(folder) if window.first > 1 => Some(state_file(folder, window)),
            States::Save(folder, known) => {
                latest(folder, known, window, rig.system.dc_fields_completed())
            }
            _ => None,
        };
        if let Some(path) = from {
            rig.load(&std::fs::read(&path).map_err(|error| problem(&path, error))?)?;
        }
        while rig.system.dc_fields_completed() + 1 < window.first {
            rig.field(&mut Sink::default())?;
        }
        if rig.system.dc_fields_completed() + 1 != window.first {
            return Err(format!("window {} starts at another field", window.name));
        }
        if let (States::Save(folder, _), 2..) = (states, window.first) {
            // A run that is stopped here leaves no half of a state to go on from.
            let path = state_file(folder, window);
            let part = path.with_extension("part");
            std::fs::write(&part, rig.save()?)
                .and_then(|()| std::fs::rename(&part, &path))
                .map_err(|error| problem(&path, error))?;
        }
        rows.push(rig.run(engine, window, cut)?);
    }
    Ok(rows)
}

/// What is wrong with the rows of one window. The first is the reference.
fn differences(window: &Window, rows: &[Row]) -> Vec<String> {
    let mut found = Vec::new();
    let Some(reference) = rows.first() else {
        return found;
    };
    for row in rows {
        let name = format!("{} {:?}", window.name, row.engine);
        if (&row.digests, row.state) != (&reference.digests, reference.state) {
            found.push(format!("{name}: differs from {:?}", reference.engine));
        }
        if window.page.is_some_and(|page| row.digests != page) {
            found.push(format!("{name}: not the digests of the page"));
        }
        if let Some(NativeStatus::Failed(NativeFailure(reason))) = row.native {
            found.push(format!("{name}: lost its host code: {reason}"));
        }
    }
    found
}

fn print(window: &Window, row: &Row, fields: bool) {
    let count = row.cost.fields;
    let cost = row.cost.instructions.map_or_else(
        || "no instruction counter".to_owned(),
        |[sum, worst]| {
            let mean = sum / u64::from(count) / 1_000_000;
            format!("{mean} M instructions/field, worst {} M", worst / 1_000_000)
        },
    );
    println!(
        "{} {}-{} {:?}: video {} pcm {} state {:016x}",
        window.name,
        window.first,
        window.last,
        row.engine,
        row.digests[0],
        row.digests[1],
        row.state
    );
    println!(
        "  {count} fields: {cost}, {:.1} ms/field",
        (row.cost.wall / count).as_secs_f64() * 1000.0
    );
    let guest = row.guest;
    if let Some(share) = (guest.native * 1000).checked_div(guest.blocks) {
        println!(
            "  {} SH-4 instructions in blocks, {}.{} % of them as host code",
            guest.blocks,
            share / 10,
            share % 10
        );
        println!(
            "  {} more in single steps, {} in idle loops that were skipped",
            guest.exact, guest.idle
        );
    }
    match row.native {
        None => {}
        Some(NativeStatus::Active) => println!("  host code: active"),
        Some(NativeStatus::Failed(NativeFailure(reason))) => {
            println!("  host code: lost, {reason}");
        }
        Some(status) => println!("  host code: {status:?}"),
    }
    for line in &row.counters {
        println!("  since power on: {line}");
    }
    for line in row.fields.iter().filter(|_| fields) {
        println!("  {line}");
    }
}

fn sha1(path: &Path) -> Result<String, String> {
    let problem = |error: std::io::Error| format!("{}: {error}", path.display());
    let mut file = File::open(path).map_err(problem)?;
    let mut hash = Sha1::new();
    let mut block = vec![0; 1 << 20];
    loop {
        let length = file.read(&mut block).map_err(problem)?;
        if length == 0 {
            return Ok(format!("{:x}", hash.finalize()));
        }
        hash.update(&block[..length]);
    }
}

#[derive(Default)]
struct Options {
    boot: Option<PathBuf>,
    disc: Option<PathBuf>,
    engines: Vec<Engine>,
    windows: BTreeSet<String>,
    states: Option<PathBuf>,
    save_states: Option<PathBuf>,
    cut: bool,
    fields: bool,
    /// Blocks that the block engine keeps. `None` leaves its default.
    cache_blocks: Option<usize>,
    shared_drawing: bool,
}

impl Options {
    fn parse(mut arguments: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut options = Self::default();
        while let Some(name) = arguments.next() {
            if name == "--cut" {
                options.cut = true;
                continue;
            }
            if name == "--shared-drawing" {
                options.shared_drawing = true;
                continue;
            }
            if name == "--fields" {
                options.fields = true;
                continue;
            }
            let value = arguments
                .next()
                .ok_or_else(|| format!("{name} needs a value, or does not exist"))?;
            match name.as_str() {
                "--boot" => options.boot = Some(value.into()),
                "--disc" => options.disc = Some(value.into()),
                "--states" => options.states = Some(value.into()),
                "--save-states" => options.save_states = Some(value.into()),
                "--cache-blocks" => {
                    let blocks = value.parse();
                    options.cache_blocks = Some(blocks.map_err(|_| format!("no number {value}"))?);
                }
                "--window" => {
                    if !WINDOWS.iter().any(|window| window.name == value) {
                        return Err(format!("no window {value}"));
                    }
                    options.windows.insert(value);
                }
                "--engine" => options.engines.push(match value.as_str() {
                    "accurate" => Engine::Accurate,
                    "blocks" => Engine::Blocks,
                    "native" => Engine::Native,
                    _ => return Err(format!("no engine {value}")),
                }),
                _ => return Err(format!("no option {name}")),
            }
        }
        if options.save_states.is_some() {
            if options.states.is_some() || !options.engines.is_empty() {
                return Err("--save-states goes with neither --states nor --engine".into());
            }
            options.engines = vec![Engine::Accurate];
        }
        if options.engines.is_empty() {
            options.engines = vec![Engine::Accurate, Engine::Blocks, Engine::Native];
        }
        Ok(options)
    }

    fn config(&self) -> Sh4PlayConfig {
        let config = Sh4PlayConfig::new();
        self.cache_blocks
            .map_or(config, |blocks| config.with_cache_capacity(blocks))
    }

    /// The windows to run with the disc in the drive, or without it.
    fn windows(&self, disc: bool) -> Vec<Window> {
        WINDOWS
            .into_iter()
            .filter(|window| window.disc == disc)
            .filter(|window| self.windows.is_empty() || self.windows.contains(window.name))
            .collect()
    }
}

/// Runs `windows` with every engine of the options and prints them. Gives
/// everything that is wrong.
fn compare(
    options: &Options,
    boot: &[u8],
    discs: &DiscSet,
    windows: &[Window],
    make: MakeNative,
) -> Result<Vec<String>, String> {
    let states = match (&options.states, &options.save_states) {
        (Some(folder), _) => States::Load(folder),
        (_, Some(folder)) => States::Save(folder, &WINDOWS),
        _ => States::None,
    };
    let mut wrong = Vec::new();
    let mut table: Vec<Vec<Row>> = windows.iter().map(|_| Vec::new()).collect();
    for &engine in &options.engines {
        let backend = match (engine == Engine::Native).then(make).transpose() {
            Ok(backend) => backend,
            Err(reason) => {
                let line = format!("{engine:?}: the host refused host code: {reason}");
                println!("{line}");
                wrong.push(line);
                continue;
            }
        };
        let mut rig = Rig::new(engine, backend, options.config(), boot, discs.clone())?;
        rig.shared = options.shared_drawing;
        let rows = measure(rig, engine, windows, states, options.cut)?;
        for ((window, all), row) in windows.iter().zip(&mut table).zip(rows) {
            print(window, &row, options.fields);
            all.push(row);
        }
    }
    for (window, rows) in windows.iter().zip(&table) {
        wrong.extend(differences(window, rows));
    }
    Ok(wrong)
}

/// Runs what the options ask for. Gives everything that is wrong.
fn run(options: &Options) -> Result<Vec<String>, String> {
    let path = options.boot.as_deref().ok_or("--boot is missing")?;
    let boot = std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let hash = sha1(path)?;
    if hash != BOOT_SHA1 {
        return Err(format!("the boot ROM is {hash}, not {BOOT_SHA1}"));
    }
    let mut runs = vec![(DiscSet::default(), options.windows(false))];
    if let Some(path) = &options.disc {
        println!("disc SHA-1 {}", sha1(path)?);
        let disc = stream_disc(path, &ImportOptions::new(), &StreamOptions::default())
            .map_err(|error| format!("{}: {error:?}", path.display()))?;
        let discs = DiscSet::new(Box::new([disc.into_parts().0])).ok_or("too many discs")?;
        runs.push((discs, options.windows(true)));
    } else if !options.windows.is_empty() && !options.windows(true).is_empty() {
        return Err("a window that was named needs --disc".into());
    }
    let mut wrong = Vec::new();
    for (discs, windows) in runs {
        if !windows.is_empty() {
            wrong.extend(compare(options, &boot, &discs, &windows, native_blocks)?);
        }
    }
    Ok(wrong)
}

fn main() -> ExitCode {
    match Options::parse(std::env::args().skip(1)).and_then(|options| run(&options)) {
        Ok(wrong) if wrong.is_empty() => {
            println!("no differences");
            ExitCode::SUCCESS
        }
        Ok(wrong) => {
            for line in wrong {
                eprintln!("{line}");
            }
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("dc-windows: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(all(test, any(target_arch = "x86_64", target_arch = "aarch64")))]
mod tests {
    use top_core::dc::{CompiledBlock, NativeCompile, NativeContext, NativeHandle};

    use super::*;

    /// Shows a picture in short fields of 64 lines. A loop in main memory writes
    /// a new first pixel 4,096 times after each vertical blank and then sleeps.
    /// The short fields and the sleep keep the time of the tests down.
    fn boot_rom() -> Vec<u8> {
        const STORES: [(u32, u32); 21] = [
            (0xA05F_8008, 0),           // SOFTRESET
            (0xA05F_80D8, 0x003F_0359), // SPG_LOAD: 64 lines
            (0xA05F_80D0, 0x100),       // SPG_CONTROL
            (0xA05F_80D4, 0x007E_0345), // SPG_HBLANK
            (0xA05F_80DC, 0x0008_003C), // SPG_VBLANK: lines 60 to 8
            (0xA05F_80CC, 0x0015_003E), // SPG_VBLANK_INT: in at line 62
            (0xA05F_80EC, 0xAC),        // VO_STARTX
            (0xA05F_80F0, 0x000A_000A), // VO_STARTY
            (0xA05F_80E8, 0x0016_0000), // VO_CONTROL
            (0xA05F_805C, 0x0010_7D3F), // FB_R_SIZE: 32 lines
            (0xA05F_8050, 0x0010_0000), // FB_R_SOF1
            (0xA05F_8054, 0x0010_0000), // FB_R_SOF2
            (0xA05F_8044, 0x0080_0005), // FB_R_CTRL
            (0xA05F_6930, 1 << 3),      // the interrupt of the vertical blank
            (LOOP, 0xE710_440E),        // ldc r4,sr; mov #16,r7
            (LOOP + 4, 0x7001_4718),    // shll8 r7; add #1,r0
            (LOOP + 8, 0x332C_220A),    // xor r0,r2; add r2,r3
            (LOOP + 12, 0x4710_2132),   // mov.l r3,@r1; dt r7
            (LOOP + 16, 0x001B_8BF9),   // bf to the addition; sleep
            (LOOP + 20, 0x0009_AFF5),   // bra to the second instruction; nop
            (LOOP + 24, 0),
        ];
        const LOOP: u32 = 0xAC00_1000;
        const PICTURE: u32 = 0xA510_0000;
        const CONSTANTS: usize = 0x200;
        /// Where an interrupt goes: VBR is zero after a reset.
        const HANDLER: usize = 0x600;
        /// What the loop and the handler find in the registers.
        const REGISTERS: [(u16, u32); 5] = [
            (0, LOOP),
            (1, PICTURE),
            (4, 0x6000_0000), // SR: every interrupt, and the same registers
            (5, 0xA05F_6900), // the flags of the interrupts
            (6, 1 << 3),
        ];
        let mut code = Vec::new();
        let mut constants = Vec::new();
        // mov.l @(distance,PC),register
        let mut set = |code: &mut Vec<u16>, register: u16, value: u32| {
            let distance = (CONSTANTS + constants.len() - (((2 * code.len()) & !3) + 4)) / 4;
            constants.extend(value.to_le_bytes());
            code.push(0xD000 | register << 8 | u16::from(u8::try_from(distance).unwrap()));
        };
        for (address, value) in STORES {
            set(&mut code, 0, value);
            set(&mut code, 1, address);
            code.push(0x2102); // mov.l r0,@r1
        }
        for (register, value) in REGISTERS {
            set(&mut code, register, value);
        }
        code.extend([0x402B, 0x0009]); // jmp @r0; nop
        assert!(2 * code.len() <= CONSTANTS && CONSTANTS + constants.len() <= HANDLER);

        // mov.l r6,@r5 clears the flag; mov.l @r5,r8 waits for it; rte; nop
        let handler = [0x2562, 0x6852, 0x002B, 0x0009];
        let mut rom = vec![0; 0x20_0000];
        rom[CONSTANTS..][..constants.len()].copy_from_slice(&constants);
        for (at, words) in [(0, &code[..]), (HANDLER, &handler[..])] {
            for (bytes, word) in rom[at..].chunks_exact_mut(2).zip(words) {
                bytes.copy_from_slice(&word.to_le_bytes());
            }
        }
        rom
    }

    /// The first run ends where a field of the mode at power on would, and has
    /// eight short fields or so. From then on they come one by one.
    const EARLY: Window = Window {
        name: "early",
        disc: false,
        first: 12,
        last: 14,
        page: None,
    };
    const LATE: Window = Window {
        name: "late",
        first: 15,
        last: 15,
        ..EARLY
    };

    fn rig(engine: Engine, config: Sh4PlayConfig) -> Rig {
        let backend = (engine == Engine::Native).then(|| native_blocks().unwrap());
        Rig::new(engine, backend, config, &boot_rom(), DiscSet::default()).unwrap()
    }

    fn rows(engine: Engine, windows: &[Window], states: States<'_>, cut: bool) -> Vec<Row> {
        let rig = rig(engine, Sh4PlayConfig::new());
        measure(rig, engine, windows, states, cut).unwrap()
    }

    #[test]
    fn every_engine_gives_the_same_windows() {
        let folder = tempfile::tempdir().unwrap();
        let reference = rows(
            Engine::Accurate,
            &[EARLY, LATE],
            States::Save(folder.path(), &[]),
            false,
        );
        // The picture moves, so the digests can show a difference.
        assert_ne!(reference[0].digests[0], reference[1].digests[0]);
        for engine in [Engine::Blocks, Engine::Native] {
            // Every window from its state, with a restore and a rewind.
            let states = States::Load(folder.path());
            let found = rows(engine, &[LATE, EARLY], states, true);
            for (row, expected) in found.iter().zip([&reference[1], &reference[0]]) {
                assert_eq!(row.digests, expected.digests, "{engine:?}");
                assert_eq!(row.state, expected.state, "{engine:?}");
                assert!(row.guest.blocks > 0, "{engine:?}");
                // At least the sleep and the end of the interrupt.
                assert!(row.guest.exact > 0, "{engine:?}");
                assert_eq!(row.guest.native > 0, engine == Engine::Native);
                let active = (engine == Engine::Native).then_some(NativeStatus::Active);
                assert_eq!(row.native, active);
            }
            // The middle of three fields ran twice.
            assert_eq!([found[0].cost.fields, found[1].cost.fields], [1, 4]);
        }
    }

    #[test]
    fn the_size_of_the_block_cache_changes_only_the_cost() {
        let arguments = ["--cache-blocks", "1"].map(String::from);
        let config = Options::parse(arguments.into_iter()).unwrap().config();
        let engine = Engine::Blocks;
        let run = |config| {
            let mut rig = rig(engine, config);
            while rig.system.dc_fields_completed() + 1 < EARLY.first {
                rig.field(&mut Sink::default()).unwrap();
            }
            let row = rig.run(engine, &EARLY, false).unwrap();
            let evictions = rig.blocks.unwrap().engine().cache_stats().evictions;
            ((row.digests, row.state), evictions)
        };
        let (small, evictions) = run(config);
        assert!(evictions > 0);
        assert_eq!(run(Sh4PlayConfig::new()), (small, 0));
    }

    #[test]
    fn who_draws_changes_only_the_cost() {
        let run = |arguments: &[&str]| {
            let options = Options::parse(arguments.iter().copied().map(String::from)).unwrap();
            let mut rig = rig(Engine::Blocks, options.config());
            rig.shared = options.shared_drawing;
            let rows = measure(rig, Engine::Blocks, &[EARLY], States::None, true).unwrap();
            (
                options.shared_drawing,
                rows[0].digests.clone(),
                rows[0].state,
            )
        };
        let (shared, digests, state) = run(&[]);
        assert!(!shared);
        assert_eq!(run(&["--shared-drawing"]), (true, digests, state));
    }

    #[test]
    fn saving_states_goes_on_from_the_nearest_earlier_one() {
        let known = [EARLY, LATE];
        let save = |folder: &Path, window: Window| {
            let rig = rig(Engine::Accurate, Sh4PlayConfig::new());
            let states = States::Save(folder, &known);
            measure(rig, Engine::Accurate, &[window], states, false)
        };
        let whole = tempfile::tempdir().unwrap();
        let expected = save(whole.path(), LATE).unwrap();

        let split = tempfile::tempdir().unwrap();
        save(split.path(), EARLY).unwrap();
        let found = save(split.path(), LATE).unwrap();
        assert_eq!(found[0].digests, expected[0].digests);
        assert_eq!(found[0].state, expected[0].state);
        let late = |folder: &Path| sha1(&state_file(folder, &LATE)).unwrap();
        assert_eq!(late(split.path()), late(whole.path()));

        // It reads the file that it finds, and never that of a later window.
        let bad = tempfile::tempdir().unwrap();
        std::fs::write(state_file(bad.path(), &LATE), b"no state").unwrap();
        save(bad.path(), EARLY).unwrap();
        assert!(save(bad.path(), LATE).is_err());
    }

    /// Runs one instruction of a block and gives up.
    #[derive(Debug)]
    struct Lost;

    impl NativeBlocks for Lost {
        fn compile(&mut self, _: &CompiledBlock) -> Result<NativeCompile, NativeFailure> {
            Ok(NativeCompile::Ready(NativeHandle(0)))
        }

        fn run(
            &mut self,
            _: NativeHandle,
            context: &mut NativeContext<'_>,
        ) -> Result<(), NativeFailure> {
            context.step();
            Err(NativeFailure("the test took it"))
        }

        fn release(&mut self, _: NativeHandle) {}

        fn clear(&mut self) {}
    }

    #[test]
    fn a_backend_that_is_refused_or_lost_is_reported_with_the_reason() {
        let options = |engines: Vec<Engine>| Options {
            engines,
            ..Options::default()
        };
        let compare = |engines: Vec<Engine>, make: MakeNative| {
            let discs = DiscSet::default();
            compare(&options(engines), &boot_rom(), &discs, &[EARLY], make).unwrap()
        };
        assert_eq!(
            compare(vec![Engine::Native], || Err("no memory".into())),
            ["Native: the host refused host code: no memory"]
        );
        // The rest ran in the interpreter and is no other difference.
        assert_eq!(
            compare(vec![Engine::Blocks, Engine::Native], || Ok(Box::new(Lost))),
            ["early Native: lost its host code: the test took it"]
        );
    }

    #[test]
    fn a_difference_and_a_stale_page_are_reported() {
        let row = |engine, state| Row {
            engine,
            digests: ["a".into(), "b".into()],
            state,
            cost: Cost::default(),
            guest: Guest::default(),
            native: None,
            counters: Vec::new(),
            fields: Vec::new(),
        };
        let mut both = [row(Engine::Accurate, 1), row(Engine::Native, 1)];
        assert!(differences(&EARLY, &both).is_empty());
        both[1].state = 2;
        assert_eq!(
            differences(&EARLY, &both),
            ["early Native: differs from Accurate"]
        );
        let page = |video| Window {
            page: Some([video, "b"]),
            ..EARLY
        };
        assert!(differences(&page("a"), &both[..1]).is_empty());
        assert_eq!(
            differences(&page("c"), &both[..1]),
            ["early Accurate: not the digests of the page"]
        );
    }
}
