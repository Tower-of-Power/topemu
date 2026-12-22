// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 blank, wide character DMA and mid-line ANTIC workloads.

use std::{collections::BTreeMap, hint::black_box, num::NonZeroU64};

use sha1::{Digest, Sha1};
use top_core::a5200::{Config, FirmwareRole, TICKS_PER_SECOND};
use top_host_api::{CoreSession, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, VideoOut};
use top_runtime::{
    launch::a5200::boot_session,
    performance::{self, Stage},
};
use top_session::{A5200Seed, A5200Session};

use super::{Options, Report, Row, Sink, save_and_compare};

#[derive(Clone, Copy)]
pub(super) enum Workload {
    Blank,
    Wide,
    Midline,
}

impl Workload {
    pub(super) fn parse(name: &str) -> Option<Self> {
        match name {
            "a5200-blank" => Some(Self::Blank),
            "a5200-wide" => Some(Self::Wide),
            "a5200-midline" => Some(Self::Midline),
            _ => None,
        }
    }

    fn image(self) -> Vec<u8> {
        let mut code = vec![0x78, 0xd8]; // SEI, CLD
        for (address, value) in [
            (0xe80f, 3),    // POKEY SKCTL exits INIT
            (0xe808, 0x40), // Channel 1 at the 1.79 MHz input rate
            (0xe800, 127),
            (0xe801, 0xaf),
            (0xe809, 0),
            (0xc016, 0xca),
            (0xc017, 0x0e),
            (0xc01b, 0),
        ] {
            write(&mut code, address, value);
        }
        if !matches!(self, Self::Blank) {
            for (address, value) in [
                (0xd402, 0x00),
                (0xd403, 0xb4), // Display list
                (0xd409, 0xb8), // Character set
                (0xd407, 0x20),
                (0xc01d, 3), // PM DMA base and GTIA enable
                (0xc000, 88),
                (0xc012, 0x6a), // P0 position and colour
                (0xd400, 0x3f), // Display list, one-line PM, wide PF
            ] {
                write(&mut code, address, value);
            }
        }
        let entry = 0xb000 + u16::try_from(code.len()).expect("fixture program fits ROM");
        if matches!(self, Self::Midline) {
            // Align each iteration to a raster release, then change scroll
            // and DMACTL on the next line while the wide playfield is live.
            write(&mut code, 0xd40a, 0);
            code.extend_from_slice(&[0xa2, 5, 0xca, 0xd0, 0xfd]); // LDX #5; DEX; BNE DEX
            write(&mut code, 0xd404, 5);
            write(&mut code, 0xd400, 0x3e);
            write(&mut code, 0xd404, 1);
            write(&mut code, 0xd400, 0x3f);
        }
        let [lo, hi] = entry.to_le_bytes();
        code.extend_from_slice(&[0x4c, lo, hi]);
        code.resize(4096, 0);
        let mode = if matches!(self, Self::Midline) {
            0x52
        } else {
            0x42
        };
        for i in 0..30 {
            // Wide mode 2 with LMS on every character row. Makes every
            // first scanline fetch both character codes and glyphs with PM.
            code[0x400 + 3 * i..0x403 + 3 * i].copy_from_slice(&[mode, 0x00, 0xb5]);
        }
        code[0x45a..0x45d].copy_from_slice(&[0x41, 0x00, 0xb4]); // Jump and wait for VBI
        code[0x500..0x540].fill(1);
        code[0x808..0x810].copy_from_slice(&[0x55, 0xaa, 0x55, 0xaa, 0x0f, 0xf0, 0x0f, 0xf0]);
        code
    }
}

fn write(code: &mut Vec<u8>, address: u16, value: u8) {
    let [lo, hi] = address.to_le_bytes();
    code.extend_from_slice(&[0xa9, value, 0x8d, lo, hi]);
}

/// Synthetic BIOS with all vectors at the authored cartridge entry.
fn bios() -> [u8; 2048] {
    let mut bytes = [0; 2048];
    bytes[0x7fa..].copy_from_slice(&[0, 0xb0, 0, 0xb0, 0, 0xb0]);
    bytes
}

fn fields(session: &mut A5200Session, count: u32) -> Result<(), String> {
    let ctl = RunControl {
        video: false,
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
            return Err("Atari 5200 benchmark stopped early.".into());
        }
        black_box(
            session
                .digests()
                .ok_or("Atari 5200 benchmark did not capture canonical A/V")?,
        );
        black_box(session.observer_journal());
    }
    Ok(())
}

#[allow(clippy::cast_precision_loss)] // Host-only benchmark timing.
pub(super) fn run(workload: Workload, opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    let image = workload.image();
    let mut report = Report {
        version: 1,
        target: format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        cpu,
        sha1: format!("{:x}", Sha1::digest(&image)),
        firmware_sha1: Some(format!("{:x}", Sha1::digest(bios()))),
        warmup: opts.warmup,
        fields: opts.fields,
        ticks: 0,
        hz: TICKS_PER_SECOND,
        width: 456,
        vdp_columns: 0,
        state: 0,
        plain_instructions_per_second: None,
        plain_ms_per_field: 0.0,
        profiled_ms_per_field: None,
        stages: BTreeMap::new(),
    };
    let mut plain_digests = None;
    for (name, inspect) in [
        ("Play", None),
        ("Inspect", Some(false)),
        ("Inspect with bus collection", Some(true)),
    ] {
        let mut session = boot_session(
            &image,
            None,
            Config::default(),
            FirmwareRole::Testboot,
            Some(&bios()),
            A5200Seed::Default,
            NonZeroU64::MIN,
        )
        .map_err(|error| format!("{error:?}"))?;
        if let Some(collect) = inspect {
            session
                .inspect(collect, None)
                .map_err(|error| format!("{error:?}"))?;
        }
        fields(&mut session, opts.warmup)?;
        let start = session.cut().edge;
        let (result, meter) = performance::measure(!opts.wall_only, Stage::Scheduler, |_| {
            fields(&mut session, opts.fields)
        });
        result?;
        let ticks = session.cut().edge - start;
        let seconds = meter.wall[Stage::Scheduler as usize].as_secs_f64();
        let instructions = meter.instructions.map(|n| n[Stage::Scheduler as usize]);
        let simulated_seconds = ticks as f64 / TICKS_PER_SECOND as f64;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let ips = instructions.map(|n| (n as f64 / simulated_seconds).round() as u64);
        let per_field = 1000.0 * seconds / f64::from(opts.fields);
        let fields_per_second = f64::from(opts.fields) / seconds;
        let multiple = simulated_seconds / seconds;
        println!(
            "{} {name}: {fields_per_second:.2} fields/s vs 59.92 Hz, {multiple:.2}x (target 10x), host instructions {instructions:?}",
            opts.workload
        );
        let hash = session.state_hash().map_err(|error| format!("{error:?}"))?;
        if inspect.is_none() {
            plain_digests = session.digests();
            report.ticks = ticks;
            report.state = hash;
            report.plain_ms_per_field = per_field;
            report.plain_instructions_per_second = ips;
        } else if hash != report.state || session.digests() != plain_digests {
            return Err("Atari 5200 Inspect benchmark diverged from Play.".into());
        }
        report.stages.insert(
            name.into(),
            Row {
                instructions_per_second: ips,
                host_instructions: instructions,
                work: ticks,
                milliseconds_per_field: per_field,
                budget: None,
            },
        );
    }
    save_and_compare(&report, opts)
}
