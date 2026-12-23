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
        Board, BootError, BootMode, DebugRequest, IplRequest, NecBoardSpec, NecBusMap, NecChip,
        NecDataEncoding, NecFirmwareInput, NecProgramEncoding, Snes, SnesAvStage, SnesDebugExt,
        SnesExt, SnesInputExt, StopOutcome,
        board::PowerOnPolicy,
        cart::{GsuRevision, Mapper},
        nec_pack_program_word, snes_nec_digest_firmware_pair,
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
    Dsp1,
}

impl Scenario {
    #[must_use]
    pub(super) fn parse(name: &str) -> Option<Self> {
        match name {
            "snes-light-lorom" => Some(Self::LightLoRom),
            "snes-hdma-heavy" => Some(Self::HdmaHeavy),
            "snes-sa1" => Some(Self::Sa1),
            "snes-superfx" => Some(Self::SuperFx),
            "snes-dsp1" => Some(Self::Dsp1),
            _ => None,
        }
    }

    const fn heavy(self) -> bool {
        matches!(self, Self::HdmaHeavy)
    }
}

pub(super) enum Error {
    Replay(String),
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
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

fn sa1_workload(rom: &mut [u8]) {
    // Program CRV = $D100, release SA-1, and enter the ordinary field fixture.
    let boot = [
        0x78, 0xa9, 0x00, 0x8d, 0x03, 0x22, 0xa9, 0xd1, 0x8d, 0x04, 0x22, 0xa9, 0x00, 0x8d, 0x00,
        0x22, 0x4c, 0x00, 0x80,
    ];
    rom[0x5000..0x5000 + boot.len()].copy_from_slice(&boot);
    // Enable I-RAM and BW-RAM, then run a ROM loop updating both shared memories.
    let worker = [
        0xa9, 1, 0x8d, 0x2a, 0x22, 0xa9, 0x80, 0x8d, 0x27, 0x22, 0xe6, 0, 0xa5, 0, 0x8f, 0x00,
        0x00, 0x40, 0x80, 0xf6,
    ];
    rom[0x5100..0x5100 + worker.len()].copy_from_slice(&worker);
    rom[0x7fc0..0x7fd5].copy_from_slice(b"TOP BENCH SA-1       ");
    rom[0x7fd5..0x7fda].copy_from_slice(&[0x23, 0x34, 5, 3, 1]);
    rom[0x7ffc..0x7ffe].copy_from_slice(&0xd000u16.to_le_bytes());
    rom[0x7fdc..0x7fe0].fill(0);
    let sum = rom
        .iter()
        .copied()
        .map(u16::from)
        .fold(510, u16::wrapping_add);
    rom[0x7fdc..0x7fde].copy_from_slice(&(!sum).to_le_bytes());
    rom[0x7fde..0x7fe0].copy_from_slice(&sum.to_le_bytes());
}

/// Word that the DSP-1 microprogram keeps publishing.
const DSP1_WORD: u16 = 0x1234;

/// The light cartridge with a DSP-1 beside it. The Play fast path refuses this
/// board, so the workload measures the reference loop. The authored microprogram
/// never settles into the self-poll that the board skips.
fn boot_dsp1(
    board: Board,
    rom: Box<[u8]>,
    ipl: IplRequest<'_>,
) -> Result<System<Snes>, Box<BootError>> {
    let chip = NecChip::Dsp1;
    let mut program = vec![0; chip.prog_bytes()];
    // LD DR,#word / NOP x 6 / JMP 0
    let mut words = [0; 8];
    words[0] = (3 << 22) | (u32::from(DSP1_WORD) << 6) | 6;
    words[7] = (2 << 22) | (0x100 << 13);
    for (slot, word) in program.chunks_exact_mut(3).zip(words) {
        slot.copy_from_slice(&nec_pack_program_word(word));
    }
    let data = vec![0; chip.data_bytes()];
    let pair = snes_nec_digest_firmware_pair(
        "bench-dsp1",
        "bench-dsp1-program",
        "bench-dsp1-data",
        &program,
        &data,
    );
    System::snes_boot_with_nec_pair(
        board,
        NecBoardSpec {
            chip,
            bus_map: NecBusMap::LoRomUpper,
            mapper: Mapper::LoRom {
                lower_rom: false,
                full_sram: false,
            },
            sram_bytes: 0,
            pcb: None,
        },
        rom,
        &pair,
        NecFirmwareInput::Split {
            program: Some(&program),
            program_encoding: NecProgramEncoding::PackedLe,
            data: Some(&data),
            data_encoding: NecDataEncoding::PackedLe,
        },
        PowerOnPolicy::Zeroed,
        NonZeroU64::MIN,
        ipl,
        BootMode::Play,
    )
    .map_err(Box::new)
}

#[allow(clippy::too_many_lines)]
pub(super) fn run(scenario: Scenario, opts: &Options) -> Result<(), Error> {
    let heavy = scenario.heavy();
    if opts.wall_only || opts.exhaustive || opts.baseline.is_some() {
        return Err(Error::Replay(
            "SNES instruction counts and comparisons use tools/snes-bench-gate.py and docs/tools/SNES-PERF.md".into(),
        ));
    }
    let (rom, mapper, sram_len) = match scenario {
        Scenario::SuperFx => (
            fixture::super_fx_cartridge(),
            Mapper::SuperFx {
                revision: GsuRevision::Gsu2,
                battery: false,
            },
            0x8000,
        ),
        Scenario::Sa1 => {
            let mut rom = fixture::cartridge(heavy);
            sa1_workload(&mut rom);
            (rom, Mapper::Sa1 { battery: false }, 0x2000)
        }
        Scenario::LightLoRom | Scenario::HdmaHeavy | Scenario::Dsp1 => (
            fixture::cartridge(heavy),
            Mapper::LoRom {
                lower_rom: true,
                full_sram: false,
            },
            0,
        ),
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
    let rom = rom.into_boxed_slice();
    let mut system = if matches!(scenario, Scenario::Dsp1) {
        boot_dsp1(board, rom, request)
    } else {
        System::snes_boot_with_ipl(
            board,
            mapper,
            rom,
            sram_len,
            PowerOnPolicy::Zeroed,
            NonZeroU64::MIN,
            request,
            BootMode::Play,
        )
        .map_err(Box::new)
    }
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

    if matches!(scenario, Scenario::Dsp1)
        && system.snes_nec_registers().map(|regs| regs.dr) != Some(DSP1_WORD)
    {
        return Err(Error::Replay(
            "DSP-1 fixture did not run its program during warmup".into(),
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
