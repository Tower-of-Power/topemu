// SPDX-License-Identifier: MPL-2.0
//! Authored Game Boy Advance workloads (#512).
//!
//! - `gba-idle`: an endless branch in ROM under a blank picture.
//! - `gba-light`: `testroms/gba/bench-light.s`, a static mode 0 text screen
//!   under an endless branch.
//! - `gba-heavy`: `testroms/gba/bench-heavy.s`, mode 2 with affine sprites, an
//!   `HBlank` DMA, a Direct Sound FIFO and a CPU loop with prefetch.
//! - `gba-literal`: the heavy program with a literal load and a ROM table read
//!   in each iteration, and a `VBlank` handler entered through the BIOS.
//! - `gba-dma`: two 512-word DMA3 copies without a pause, ROM to EWRAM and
//!   EWRAM to IWRAM.
//! - `gba-bios`: the open BIOS in its wait loop, with an empty slot.
//! - `gba-rom`: the file named by `TOP_GBA_BENCH_ROM`. The report holds only
//!   the hash.
//!
//! A cartridge row with the suffix `-desktop` opens the same program through
//! [`GbaDesktop::open`], so it measures what the application runs.

use std::{collections::BTreeMap, hint::black_box, num::NonZeroU64, path::Path};

use sha1::{Digest, Sha1};
use top_core::gba::{
    GbaConsole, GbaEntry, GbaFirmwareSource,
    cart::{Overrides, RtcSeed},
    resolve_gba_firmware,
};
use top_host_api::{CoreSession, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, VideoOut};
use top_runtime::{
    launch::gba::{GbaClockStart, GbaDesktop, GbaLaunchParams, resolve_firmware},
    performance::{self, Stage},
};
use top_session::gba::{GbaCartInputs, GbaFirmware, GbaGamePak, GbaPresentation, GbaSession};

use super::{Options, Report, Row, Sink, save_and_compare};

const HZ: u64 = 6_291_456_000;
const CLOCK: u64 = 16_777_216;
const DESKTOP: &str = "-desktop";

/// `testroms/gba/bench-heavy.s`, assembled with GNU Binutils 2.44.
#[rustfmt::skip]
const HEAVY: [u32; 174] = [
    0xea00_002e, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0xe3a0_c301, 0xe59f_01b4, 0xe28c_1c02, 0xe1c1_00b4, 0xe3a0_0406, 0xe59f_11a8,
    0xe59f_31a8, 0xe3a0_2906, 0xe480_1004, 0xe081_1003, 0xe252_2004, 0x1aff_fffb,
    0xe3a0_0405, 0xe3a0_2b01, 0xe480_1004, 0xe081_1003, 0xe252_2004, 0x1aff_fffb,
    0xe3a0_0407, 0xe3a0_2000, 0xe202_407f, 0xe384_4c21, 0xe0c0_40b2, 0xe1a0_5082,
    0xe205_50ff, 0xe385_5903, 0xe0c0_50b2, 0xe3a0_6000, 0xe0c0_60b2, 0xe212_7003,
    0x03a0_60f0, 0xe357_0001, 0x03a0_6020, 0xe357_0002, 0x03e0_601f, 0xe357_0003,
    0x03a0_60f0, 0xe0c0_60b2, 0xe282_2001, 0xe352_0080, 0x1aff_ffea, 0xe3a0_0402,
    0xe3a0_2000, 0xe282_40c0, 0xe0c0_40b2, 0xe0c0_20b2, 0xe262_5000, 0xe0c0_50b2,
    0xe0c0_40b2, 0xe1a0_5402, 0xe480_5004, 0xe480_5004, 0xe282_2001, 0xe352_00e4,
    0x1aff_fff3, 0xe59f_00e8, 0xe1cc_00bc, 0xe59f_00e4, 0xe1cc_00be, 0xe3a0_0e12,
    0xe1cc_03b0, 0xe1cc_03b6, 0xe59f_00d4, 0xe1cc_05b0, 0xe59f_00d0, 0xe1cc_05b2,
    0xe59f_00cc, 0xe1cc_00b0, 0xe3a0_0080, 0xe1cc_08b4, 0xe59f_00c0, 0xe1cc_08b2,
    0xe3a0_0403, 0xe58c_00bc, 0xe28c_10a0, 0xe58c_10c0, 0xe59f_00ac, 0xe58c_00c4,
    0xe59f_00a8, 0xe28c_1c01, 0xe581_0000, 0xe3a0_0402, 0xe58c_00b0, 0xe28c_1020,
    0xe58c_10b4, 0xe59f_0090, 0xe58c_00b8, 0xe59f_808c, 0xe59f_908c, 0xe3a0_aa01,
    0xe1d8_40b0, 0xe005_0a99, 0xe026_9495, 0xe026_93e9, 0xe0c8_90b2, 0xe598_7040,
    0xe099_9007, 0xeb00_000a, 0xe25a_a001, 0x1aff_fff5, 0xe3a0_0000, 0xe58c_00b8,
    0xe3a0_0403, 0xe3a0_1000, 0xe58c_10c4, 0xe58c_00bc, 0xe59f_0034, 0xe58c_00c4,
    0xeaff_ffe3, 0xe319_0001, 0x1089_900a, 0xe12f_ff1e, 0x0000_4317, 0x0102_0304,
    0x0404_0404, 0x0000_4880, 0x0000_6a80, 0x0000_2c44, 0x0000_0808, 0x0000_1c42,
    0x0000_0b04, 0xb640_0000, 0x0080_fe00, 0xa660_0004, 0x0201_0000, 0x0001_0003,
];

/// `testroms/gba/bench-light.s`, assembled with LLVM 23.
#[rustfmt::skip]
const LIGHT: [u32; 89] = [
    0xea00_002e, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0xe3a0_c301, 0xe3a0_0406, 0xe59f_1064, 0xe59f_3064, 0xe3a0_2b02, 0xe480_1004,
    0xe081_1003, 0xe252_2004, 0x1aff_fffb, 0xe59f_0050, 0xe3a0_2000, 0xe202_103f,
    0xe0c0_10b2, 0xe282_2001, 0xe352_0b01, 0x1aff_fffa, 0xe3a0_0405, 0xe59f_1034,
    0xe3a0_2008, 0xe480_1004, 0xe241_1721, 0xe281_101f, 0xe252_2001, 0x1aff_fffa,
    0xe3a0_0b02, 0xe1cc_00b8, 0xe3a0_0c01, 0xe1cc_00b0, 0xeaff_fffe, 0x0123_4567,
    0x1111_1111, 0x0600_4000, 0x7fff_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
];

/// `testroms/gba/bench-heavy.s` with `LITERAL` defined, assembled with LLVM 23.
#[rustfmt::skip]
const LITERAL: [u32; 203] = [
    0xea00_002e, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    0xe3a0_c301, 0xe59f_0220, 0xe28c_1c02, 0xe1c1_00b4, 0xe3a0_0406, 0xe59f_1214,
    0xe59f_3214, 0xe3a0_2906, 0xe480_1004, 0xe081_1003, 0xe252_2004, 0x1aff_fffb,
    0xe3a0_0405, 0xe3a0_2b01, 0xe480_1004, 0xe081_1003, 0xe252_2004, 0x1aff_fffb,
    0xe3a0_0407, 0xe3a0_2000, 0xe202_407f, 0xe384_4c21, 0xe0c0_40b2, 0xe1a0_5082,
    0xe205_50ff, 0xe385_5903, 0xe0c0_50b2, 0xe3a0_6000, 0xe0c0_60b2, 0xe212_7003,
    0x03a0_60f0, 0xe357_0001, 0x03a0_6020, 0xe357_0002, 0x03e0_601f, 0xe357_0003,
    0x03a0_60f0, 0xe0c0_60b2, 0xe282_2001, 0xe352_0080, 0x1aff_ffea, 0xe3a0_0402,
    0xe3a0_2000, 0xe282_40c0, 0xe0c0_40b2, 0xe0c0_20b2, 0xe262_5000, 0xe0c0_50b2,
    0xe0c0_40b2, 0xe1a0_5402, 0xe480_5004, 0xe480_5004, 0xe282_2001, 0xe352_00e4,
    0x1aff_fff3, 0xe59f_0154, 0xe1cc_00bc, 0xe59f_0150, 0xe1cc_00be, 0xe3a0_0e12,
    0xe1cc_03b0, 0xe1cc_03b6, 0xe59f_0140, 0xe1cc_05b0, 0xe59f_013c, 0xe1cc_05b2,
    0xe59f_0138, 0xe1cc_00b0, 0xe3a0_0080, 0xe1cc_08b4, 0xe59f_012c, 0xe1cc_08b2,
    0xe3a0_0403, 0xe58c_00bc, 0xe28c_10a0, 0xe58c_10c0, 0xe59f_0118, 0xe58c_00c4,
    0xe59f_0114, 0xe28c_1c01, 0xe581_0000, 0xe28f_00b0, 0xe59f_1108, 0xe581_0000,
    0xe3a0_0008, 0xe1cc_00b4, 0xe28c_1c02, 0xe3a0_0001, 0xe1c1_00b0, 0xe581_0008,
    0xe3a0_0402, 0xe58c_00b0, 0xe28c_1020, 0xe58c_10b4, 0xe59f_00dc, 0xe58c_00b8,
    0xe59f_80d8, 0xe59f_90d8, 0xe3a0_aa01, 0xe1d8_40b0, 0xe005_0a99, 0xe026_9495,
    0xe026_93e9, 0xe0c8_90b2, 0xe598_7040, 0xe099_9007, 0xe59f_00b8, 0xe28f_1058,
    0xe20a_201e, 0xe191_10b2, 0xe089_9001, 0xe029_9000, 0xeb00_000a, 0xe25a_a001,
    0x1aff_ffef, 0xe3a0_0000, 0xe58c_00b8, 0xe3a0_0403, 0xe3a0_1000, 0xe58c_10c4,
    0xe58c_00bc, 0xe59f_0064, 0xe58c_00c4, 0xeaff_ffdd, 0xe319_0001, 0x1089_900a,
    0xe12f_ff1e, 0xe280_2c02, 0xe3a0_1001, 0xe1c2_10b2, 0xe12f_ff1e, 0x0203_0101,
    0x0407_0305, 0x060b_0509, 0x080f_070d, 0x0a13_0911, 0x0c17_0b15, 0x0e1b_0d19,
    0x101f_0f1d, 0x0000_4317, 0x0102_0304, 0x0404_0404, 0x0000_4880, 0x0000_6a80,
    0x0000_2c44, 0x0000_0808, 0x0000_1c42, 0x0000_0b04, 0xb640_0000, 0x0080_fe00,
    0x0300_7ffc, 0xa660_0004, 0x0201_0000, 0x0001_0003, 0x0003_0001,
];

/// Two endless 512-word DMA3 copies, ROM to EWRAM and EWRAM to IWRAM.
const DMA: [u32; 13] = [
    0xe3a0_0301, // MOV r0, #0x04000000
    0xe280_00d4, // ADD r0, r0, #0xd4
    0xe3a0_1302, // MOV r1, #0x08000000
    0xe3a0_2402, // MOV r2, #0x02000000
    0xe3a0_3484, // MOV r3, #0x84000000
    0xe383_3c02, // ORR r3, r3, #0x200
    0xe3a0_5402, // MOV r5, #0x02000000
    0xe3a0_6403, // MOV r6, #0x03000000
    0xe1a0_7003, // MOV r7, r3
    0xe880_000e, // STMIA r0, {r1-r3}
    0xe880_00e0, // STMIA r0, {r5-r7}
    0xeaff_fffc, // B back two instructions
    0x0000_0000,
];

pub(super) fn is_workload(name: &str) -> bool {
    name == "gba-bios"
        || matches!(
            name.strip_suffix(DESKTOP).unwrap_or(name),
            "gba-idle" | "gba-light" | "gba-heavy" | "gba-literal" | "gba-dma" | "gba-rom"
        )
}

fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

fn image(name: &str) -> Result<Vec<u8>, String> {
    Ok(match name {
        "gba-light" => bytes(&LIGHT),
        "gba-heavy" => bytes(&HEAVY),
        "gba-literal" => bytes(&LITERAL),
        "gba-dma" => {
            let mut rom = bytes(&DMA);
            rom.resize(0x800, 0x5a);
            rom
        }
        "gba-rom" => {
            let path = std::env::var_os("TOP_GBA_BENCH_ROM")
                .ok_or("gba-rom needs a file in TOP_GBA_BENCH_ROM")?;
            std::fs::read(path).map_err(|error| error.to_string())?
        }
        // Padded so that prefetch stays inside the image.
        _ => bytes(&[0xeaff_fffe, 0, 0, 0, 0, 0, 0, 0]),
    })
}

enum Console {
    Session(Box<GbaSession>),
    Desktop(Box<GbaDesktop>),
}

impl Console {
    fn launch(name: &str) -> Result<(Self, String), String> {
        if name == "gba-bios" {
            return Ok((Self::session(GbaEntry::Intro, None)?, sha1(&[])));
        }
        let program = name.strip_suffix(DESKTOP);
        let rom = image(program.unwrap_or(name))?;
        let sha1 = sha1(&rom);
        let console = if program.is_some() {
            Self::desktop(rom)?
        } else {
            let pak = GbaGamePak::resolve(rom.into_boxed_slice(), Overrides::default(), None)
                .map_err(|error| format!("{error:?}"))?;
            Self::session(GbaEntry::DirectCart, Some(pak))?
        };
        Ok((console, sha1))
    }

    fn session(entry: GbaEntry, pak: Option<GbaGamePak>) -> Result<Self, String> {
        let (boot, bytes) = resolve_gba_firmware(GbaFirmwareSource::Open, entry, None)
            .map_err(|error| format!("{error:?}"))?;
        GbaSession::launch(
            GbaConsole::Agb001,
            NonZeroU64::MIN,
            GbaFirmware { boot, bytes },
            pak,
            GbaCartInputs {
                save: None,
                rtc: RtcSeed::default(),
            },
        )
        .map(|session| Self::Session(Box::new(session)))
        .map_err(|error| format!("{error:?}"))
    }

    fn desktop(rom: Vec<u8>) -> Result<Self, String> {
        // The open BIOS reads no file, so the folder is never visited.
        let bios = resolve_firmware(
            GbaFirmwareSource::Open,
            GbaEntry::DirectCart,
            None,
            Path::new(""),
        )
        .map_err(|error| format!("{error:?}"))?;
        let params = GbaLaunchParams {
            bios,
            overrides: Overrides::default(),
            clock: GbaClockStart::Fixed,
            presentation: GbaPresentation::default(),
            log_ports: false,
        };
        GbaDesktop::open(params, rom, None, None)
            .map(|desktop| Self::Desktop(Box::new(desktop)))
            .map_err(|error| error.to_string())
    }

    fn inner(&self) -> &GbaSession {
        match self {
            Self::Session(session) => session,
            Self::Desktop(desktop) => desktop.session(),
        }
    }

    fn inner_mut(&mut self) -> &mut GbaSession {
        match self {
            Self::Session(session) => session,
            Self::Desktop(desktop) => desktop.session_mut(),
        }
    }

    fn core(&mut self) -> &mut dyn CoreSession {
        match self {
            Self::Session(session) => &mut **session,
            Self::Desktop(desktop) => &mut **desktop,
        }
    }
}

fn sha1(rom: &[u8]) -> String {
    format!("{:x}", Sha1::digest(rom))
}

fn fields(session: &mut dyn CoreSession, count: u32) -> Result<(), String> {
    let ctl = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    for _ in 0..count {
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Sink,
            effects: &mut Sink,
        };
        if session.run_frame(ctl, &mut out) != RunOutcome::FrameDone {
            return Err("Game Boy Advance benchmark stopped early".into());
        }
        let VideoOut::Software(frame) = out.video else {
            return Err("Game Boy Advance benchmark produced no picture".into());
        };
        black_box(frame.pixels);
    }
    Ok(())
}

#[allow(clippy::cast_precision_loss)] // Host-only benchmark arithmetic.
pub(super) fn run(opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    let (mut console, sha1) = Console::launch(&opts.workload)?;
    fields(console.core(), opts.warmup)?;
    let start = console.inner().cut().edge();
    let root = Stage::Presentation;
    let (result, sample) = performance::measure(!opts.wall_only, root, |_| {
        fields(console.core(), opts.fields)
    });
    result?;
    let ticks = console.inner().cut().edge() - start;
    let wall = sample.wall[root as usize].as_secs_f64();
    let host_instructions = sample.instructions.map(|counts| counts[root as usize]);
    let normalized = host_instructions.and_then(|count| {
        u64::try_from(u128::from(count) * u128::from(HZ) / u128::from(ticks)).ok()
    });
    let milliseconds_per_field = wall * 1000.0 / f64::from(opts.fields);
    println!(
        "{}: {} host instr/emu s, {} per clock, {milliseconds_per_field:.3} ms/field, {:.2}x real time",
        opts.workload,
        normalized.map_or_else(|| "unavailable".into(), |count| count.to_string()),
        normalized.map_or(0, |count| count / CLOCK),
        ticks as f64 / HZ as f64 / wall
    );
    let report = Report {
        version: 1,
        target: format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        cpu,
        sha1,
        firmware_sha1: None,
        warmup: opts.warmup,
        fields: opts.fields,
        ticks,
        hz: HZ,
        width: 240,
        vdp_columns: 0,
        state: console
            .inner_mut()
            .state_hash()
            .map_err(|error| format!("Game Boy Advance state: {error:?}"))?,
        plain_instructions_per_second: normalized,
        plain_ms_per_field: milliseconds_per_field,
        profiled_ms_per_field: None,
        stages: BTreeMap::from([(
            "gba-session".into(),
            Row {
                instructions_per_second: normalized,
                host_instructions,
                work: ticks,
                milliseconds_per_field,
                budget: None,
            },
        )]),
    };
    save_and_compare(&report, opts)
}
