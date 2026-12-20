// SPDX-License-Identifier: MPL-2.0
//! SNES field-aligned replay and the external instruction-counter handshake.

mod fixture;

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    env, fmt, fs,
    io::{self, Write},
    num::NonZeroU64,
};
use top_core::{
    System,
    snes::{
        Board, BootMode, DebugRequest, IplRequest, Snes, SnesAvStage, StopOutcome,
        board::PowerOnPolicy,
        cart::{GsuRevision, Mapper},
    },
};

use super::Options;

// ADR-0028 §3 gives the exact NTSC master rate.
const MASTER_HZ_NUM: u64 = 236_250_000;
const MASTER_HZ_DEN: u64 = 11;

#[derive(Clone, Copy)]
pub(super) enum Scenario {
    LightLoRom,
    HdmaHeavy,
    Sa1,
    SuperFx,
}

impl Scenario {
    #[must_use]
    pub(super) fn parse(name: &str) -> Option<Self> {
        match name {
            "snes-light-lorom" => Some(Self::LightLoRom),
            "snes-hdma-heavy" => Some(Self::HdmaHeavy),
            "snes-sa1" => Some(Self::Sa1),
            "snes-superfx" => Some(Self::SuperFx),
            _ => None,
        }
    }

    fn heavy(self) -> Result<bool, Error> {
        match self {
            Self::LightLoRom => Ok(false),
            Self::HdmaHeavy => Ok(true),
            Self::Sa1 => Err(Error::NotImplemented { issue: 922 }),
            Self::SuperFx => Ok(false),
        }
    }
}

pub(super) enum Error {
    NotImplemented { issue: u16 },
    Replay(String),
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotImplemented { issue } => write!(
                out,
                "SNES workload not implemented until GitHub issue #{issue} lands"
            ),
            Self::Replay(message) => out.write_str(message),
            Self::Io(error) => write!(out, "{error}"),
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

#[derive(Serialize)]
struct Field {
    video_digest: u64,
    audio_digest: u64,
    pcm_frames: usize,
}

#[derive(Serialize)]
struct Report<'a> {
    scenario: &'a str,
    board: &'static str,
    cartridge_sha256: String,
    ipl: &'static str,
    stock_ipl_sha256: Option<String>,
    warmup_fields: u32,
    fields: u32,
    start_tick: u64,
    end_tick: u64,
    master_hz_num: u64,
    master_hz_den: u64,
    output: Vec<Field>,
}

fn field(stage: &mut SnesAvStage, system: &mut System<Snes>) -> Result<Field, Error> {
    if !matches!(
        stage.run_field(system, DebugRequest::default(), &mut ()),
        StopOutcome::Reached(_)
    ) {
        return Err(Error::Replay(
            "SNES replay stopped before a field wrap".into(),
        ));
    }
    let published = stage
        .finish(system)
        .ok_or_else(|| Error::Replay("SNES field publication is missing".into()))?;
    match (published.video_digest, published.audio_digest) {
        (Some(video_digest), Some(audio_digest)) if !published.audio.is_empty() => Ok(Field {
            video_digest,
            audio_digest,
            pcm_frames: published.audio.len(),
        }),
        _ => Err(Error::Replay(
            "SNES field or PCM output is incomplete".into(),
        )),
    }
}

// Matches the project benchmark boundary convention. The controller enables
// its event before releasing READY and disables it before releasing DONE.
fn hold(signal: &str) -> Result<(), Error> {
    println!("{signal}");
    io::stdout().flush()?;
    if io::stdin().read_line(&mut String::new())? == 0 {
        return Err(Error::Replay(format!(
            "counter controller disconnected at {signal}"
        )));
    }
    Ok(())
}

fn board() -> Result<Board, Error> {
    let Some(value) = env::var_os("TOP_SNES_BOARD") else {
        return Ok(Board::Ntsc3Chip213);
    };
    match value.to_str() {
        Some("ntsc-3chip-213") => Ok(Board::Ntsc3Chip213),
        Some("ntsc-3chip-213-32040") => Ok(Board::Ntsc3Chip21332040),
        _ => Err(Error::Replay(
            "TOP_SNES_BOARD must be ntsc-3chip-213 or ntsc-3chip-213-32040".into(),
        )),
    }
}

pub(super) fn run(scenario: Scenario, opts: &Options) -> Result<(), Error> {
    let heavy = scenario.heavy()?;
    if opts.wall_only || opts.exhaustive || opts.baseline.is_some() {
        return Err(Error::Replay(
            "SNES instruction counts and comparisons use tools/snes-bench-gate.py and docs/tools/SNES-PERF.md".into(),
        ));
    }
    let (rom, mapper, ram) = if matches!(scenario, Scenario::SuperFx) {
        (
            fixture::super_fx_cartridge(),
            Mapper::SuperFx {
                revision: GsuRevision::Gsu2,
                battery: false,
            },
            0x8000,
        )
    } else {
        (
            fixture::cartridge(heavy),
            Mapper::LoRom {
                lower_rom: true,
                full_sram: false,
            },
            0,
        )
    };
    let cartridge_sha256 = format!("{:x}", Sha256::digest(&rom));
    if let Some(path) = &opts.snes_export {
        fs::write(path, &rom)?;
        println!("{}  {}", cartridge_sha256, path.display());
        return Ok(());
    }

    let stock = env::var_os("TOP_SNES_STOCK_IPL")
        .map(fs::read)
        .transpose()?;
    let request = stock.as_deref().map_or(IplRequest::OpenIpl, |bytes| {
        IplRequest::StockIpl(Some(bytes))
    });
    let board = board()?;
    let mut system = System::snes_boot_with_ipl(
        board,
        mapper,
        rom.into_boxed_slice(),
        ram,
        PowerOnPolicy::Zeroed,
        NonZeroU64::MIN,
        request,
        BootMode::Play,
    )
    .map_err(|error| Error::Replay(format!("SNES benchmark boot: {error:?}")))?;
    let _ = system.snes_pad(0, Some(0));
    let _ = system.snes_pad(1, None);
    let mut stage = SnesAvStage::new();
    for _ in 0..opts.warmup {
        let _ = field(&mut stage, &mut system)?;
    }
    if system.snes_peek(0x0100) != Some(0xa5) {
        return Err(Error::Replay(
            "SNES fixture setup did not finish during warmup".into(),
        ));
    }

    if matches!(scenario, Scenario::SuperFx) && system.snes_sram().first() != Some(&0xff) {
        return Err(Error::Replay(
            "Super FX fixture did not flush its first sliver during warmup".into(),
        ));
    }

    let start_tick = system.cut().edge;
    let mut output = Vec::with_capacity(usize::try_from(opts.fields).unwrap());
    if opts.snes_hold {
        hold(&format!("READY {}", std::process::id()))?;
    }
    for _ in 0..opts.fields {
        output.push(field(&mut stage, &mut system)?);
    }
    if opts.snes_hold {
        hold("DONE")?;
    }

    let report = Report {
        scenario: &opts.workload,
        board: board.name(),
        cartridge_sha256,
        ipl: if stock.is_some() { "stock" } else { "open" },
        stock_ipl_sha256: stock
            .as_ref()
            .map(|bytes| format!("{:x}", Sha256::digest(bytes))),
        warmup_fields: opts.warmup,
        fields: opts.fields,
        start_tick,
        end_tick: system.cut().edge,
        master_hz_num: MASTER_HZ_NUM,
        master_hz_den: MASTER_HZ_DEN,
        output,
    };
    let json = serde_json::to_string_pretty(&report).map_err(io::Error::other)?;
    if let Some(path) = &opts.json {
        fs::write(path, json)?;
    } else {
        println!("{json}");
    }
    Ok(())
}
