// SPDX-License-Identifier: MPL-2.0
//! Authored Game Boy Advance workloads (#512).
//!
//! `gba-idle` is an endless branch in ROM under a blank picture. `gba-heavy`
//! is `testroms/gba/bench-heavy.s`: mode 2 with affine sprites, an `HBlank`
//! DMA, a Direct Sound FIFO and a CPU loop with prefetch. `gba-rom` runs the
//! file named by `TOP_GBA_BENCH_ROM`; its report holds only the hash.

use std::{collections::BTreeMap, hint::black_box, num::NonZeroU64};

use sha1::{Digest, Sha1};
use top_core::gba::{
    GbaConsole, GbaEntry, GbaFirmwareSource,
    cart::{Overrides, RtcSeed},
    resolve_gba_firmware,
};
use top_host_api::{CoreSession, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, VideoOut};
use top_runtime::performance::{self, Stage};
use top_session::gba::{GbaCartInputs, GbaFirmware, GbaGamePak, GbaSession};

use super::{Options, Report, Row, Sink, save_and_compare};

const HZ: u64 = 6_291_456_000;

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

pub(super) fn is_workload(name: &str) -> bool {
    matches!(name, "gba-idle" | "gba-heavy" | "gba-rom")
}

fn image(name: &str) -> Result<Vec<u8>, String> {
    Ok(match name {
        "gba-heavy" => HEAVY.iter().flat_map(|word| word.to_le_bytes()).collect(),
        "gba-rom" => {
            let path = std::env::var_os("TOP_GBA_BENCH_ROM")
                .ok_or("gba-rom needs a file in TOP_GBA_BENCH_ROM")?;
            std::fs::read(path).map_err(|error| error.to_string())?
        }
        _ => [0xeaff_fffe_u32.to_le_bytes(), [0; 4]].concat(),
    })
}

fn fields(session: &mut GbaSession, count: u32) -> Result<(), String> {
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
    let rom = image(&opts.workload)?;
    let sha1 = format!("{:x}", Sha1::digest(&rom));
    let (boot, bytes) = resolve_gba_firmware(GbaFirmwareSource::Open, GbaEntry::DirectCart, None)
        .map_err(|error| format!("{error:?}"))?;
    let pak = GbaGamePak::resolve(rom.into_boxed_slice(), Overrides::default(), None)
        .map_err(|error| format!("{error:?}"))?;
    let mut session = GbaSession::launch(
        GbaConsole::Agb001,
        NonZeroU64::MIN,
        GbaFirmware { boot, bytes },
        Some(pak),
        GbaCartInputs {
            save: None,
            rtc: RtcSeed::default(),
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    fields(&mut session, opts.warmup)?;
    let start = session.cut().edge();
    let root = Stage::Presentation;
    let (result, sample) =
        performance::measure(!opts.wall_only, root, |_| fields(&mut session, opts.fields));
    result?;
    let ticks = session.cut().edge() - start;
    let wall = sample.wall[root as usize].as_secs_f64();
    let host_instructions = sample.instructions.map(|counts| counts[root as usize]);
    let normalized = host_instructions.and_then(|count| {
        u64::try_from(u128::from(count) * u128::from(HZ) / u128::from(ticks)).ok()
    });
    let milliseconds_per_field = wall * 1000.0 / f64::from(opts.fields);
    println!(
        "{}: {} host instr/emu s, {milliseconds_per_field:.3} ms/field, {:.2}x real time",
        opts.workload,
        normalized.map_or_else(|| "unavailable".into(), |count| count.to_string()),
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
        state: session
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
