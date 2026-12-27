// SPDX-License-Identifier: MPL-2.0
//! `ColecoVision` Exact session census (PERF1).
//!
//! The same program runs on both field rates with or without the Super Game
//! Module. Two jumps in the firmware socket route reset and NMI straight to
//! the cartridge. These are private entry points of the fixture.
//!
//! # Port map and behaviour
//!
//! 1. The Z80A strobes joystick mode at `$C0` and polls `$FC` into RAM.
//!    Writing 1 to `$53` moves the stack and field counter into module RAM
//!    when fitted. On the stock console the expansion writes have no
//!    effect (port decode `consensus`, RAM switch `single-source`, U-4005).
//! 2. In Graphics I the frame interrupt drives NMI. Its handler reads
//!    status at `$BF` to release the line, then uses `$BF` (address) and
//!    `$BE` (data) to redraw the repeated tile in blanking (`official`).
//! 3. Writes to the console PSG at `$FF` incur the board's READY wait
//!    (`official` wiring, duration U-4001). Writes to `$50/$51` select and
//!    program AY registers (`consensus`). The mix uses the model's clock
//!    and gain for the module (U-4002).
//! 4. Both profiles count ticks at 161,079,525 Hz. Fields span 262 or
//!    313 lines (`official` line counts, `single-source` PAL clock, U-4000).
//!
//! # References
//!
//! - `crates/top-coleco/src/lib.rs:25-69`, `crates/top-coleco/src/sgm.rs:17-48`.
//! - `crates/top-vdp/src/ti.rs:12-49`, `crates/top-coleco/src/timing.rs:22-53`.
//! - `crates/top-machine-coleco/src/lib.rs:36-60`, `crates/top-ay/src/lib.rs:19-35`,
//!   `crates/top-psg/src/lib.rs:49-74`.

use std::{collections::BTreeMap, num::NonZeroU64};

use sha1::{Digest, Sha1};
use top_core::coleco::{BoardProfile, Cartridge, Config, Expansion, Model, VideoStandard};
use top_runtime::performance::{self, Stage};
use top_session::coleco::{ColecoBoot, ColecoSession};

use super::{Options, Report, Row, frame, save_and_compare};

pub(super) fn config(name: &str) -> Option<Config> {
    let (video, expansion) = match name {
        "coleco-ntsc" => (VideoStandard::Ntsc, Expansion::None),
        "coleco-pal" => (VideoStandard::Pal, Expansion::None),
        "coleco-sgm-ntsc" => (VideoStandard::Ntsc, Expansion::SuperGameModule),
        "coleco-sgm-pal" => (VideoStandard::Pal, Expansion::SuperGameModule),
        _ => return None,
    };
    Some(Config {
        profile: BoardProfile::new(Model::ColecoVision, video),
        expansion,
        ..Config::default()
    })
}

fn vectors() -> Vec<u8> {
    let mut rom = vec![0; 0x2000];
    rom[..3].copy_from_slice(&[0xc3, 0x40, 0x80]); // JP $8040
    rom[0x66..0x69].copy_from_slice(&[0xc3, 0x00, 0x81]); // JP $8100
    rom
}

/// Emit LD A,n and OUT (port),A for each byte.
fn write(code: &mut Vec<u8>, port: u8, bytes: &[u8]) {
    for &byte in bytes {
        code.extend([0x3e, byte, 0xd3, port]);
    }
}

fn cartridge() -> Vec<u8> {
    let mut code = vec![0x55, 0xaa];
    code.resize(0x40, 0);
    write(&mut code, 0x53, &[1]);
    code.extend([
        0x31, 0x00, 0x74, // LD SP,$7400
        0x21, 0x00, 0x70, // LD HL,$7000
        0x36, 0x00, // LD (HL),0
    ]);

    // Graphics I, display off. Names at $1800, colours at $2000, patterns
    // at zero, sprite list at $1B00. Fill all 32 x 24 cells with tile zero.
    for (reg, value) in (0x80..).zip([0, 0x80, 6, 0x80, 0, 0x36, 0, 4]) {
        write(&mut code, 0xbf, &[value, reg]);
    }
    write(&mut code, 0xbf, &[0, 0x58]);
    code.push(0xaf); // XOR A
    for _ in 0..3 {
        code.extend([0x06, 0, 0xd3, 0xbe, 0x10, 0xfc]); // B=0, OUT, DJNZ -4
    }
    write(&mut code, 0xbe, &[0xd0]); // End of sprite list at $1B00.
    write(&mut code, 0xbf, &[0, 0x60]);
    write(&mut code, 0xbe, &[0xf4]); // White on blue.

    write(&mut code, 0xff, &[0x80, 0x10, 0x90]); // PSG period 256, full volume.
    for (reg, value) in [(0, 128), (1, 0), (7, 0x3e), (8, 15)] {
        write(&mut code, 0x50, &[reg]);
        write(&mut code, 0x51, &[value]);
    }
    write(&mut code, 0xbf, &[0xe0, 0x81]); // Display and NMI on.
    code.extend([
        0xd3, 0xc0, // Select joystick mode.
        0xdb, 0xfc, // IN A,($FC)
        0x32, 0x01, 0x70, // LD ($7001),A
        0x18, 0xf9, // JR back to IN
    ]);

    // NMI at $8100. Rotate the field number across the eight tile rows.
    assert!(code.len() <= 0x100, "setup overlaps the NMI handler");
    code.resize(0x100, 0);
    code.extend([0xf5, 0xdb, 0xbf, 0x34]); // PUSH AF, IN A,($BF), INC (HL)
    write(&mut code, 0xbf, &[0, 0x40]);
    code.push(0x7e); // LD A,(HL)
    for _ in 0..8 {
        code.extend([0xd3, 0xbe, 0x07]); // OUT ($BE),A then RLCA
    }
    code.extend([
        0xe6, 0x0f, 0xf6, 0x80, // Replace the low four PSG period bits.
        0xd3, 0xff, 0xf1, 0xed, 0x45, // OUT ($FF),A, POP AF, RETN
    ]);
    code.resize(0x2000, 0);
    code
}

fn boot(config: Config, rom: Vec<u8>, firmware: Vec<u8>) -> Result<ColecoSession, String> {
    let boot = ColecoBoot {
        config,
        firmware: Some(firmware.into()),
        cartridge: Cartridge::from_image(rom.into(), None)
            .map_err(|error| format!("ColecoVision benchmark cartridge: {error:?}"))?,
    };
    ColecoSession::boot(boot, NonZeroU64::MIN)
        .map_err(|error| format!("ColecoVision benchmark launch: {error:?}"))
}

fn fields(session: &mut ColecoSession, count: u32) -> Result<u32, String> {
    let mut width = 0;
    for _ in 0..count {
        width = frame(session)?.width;
        if session.digests().is_none() {
            return Err("incomplete ColecoVision picture or audio".into());
        }
    }
    Ok(width)
}

pub(super) fn run(config: Config, opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    let rom = cartridge();
    let firmware = vectors();
    let sha1 = format!("{:x}", Sha1::digest(&rom));
    let firmware_sha1 = Some(format!("{:x}", Sha1::digest(&firmware)));
    let mut session = boot(config, rom, firmware)?;
    fields(&mut session, opts.warmup)?;
    let start = session.cut().edge;
    let root = Stage::Presentation;
    let (width, sample) =
        performance::measure(!opts.wall_only, root, |_| fields(&mut session, opts.fields));
    let width = width?;
    let ticks = session.cut().edge - start;
    if ticks != u64::from(opts.fields) * config.profile.video().field_ticks() {
        return Err("unexpected ColecoVision field duration".into());
    }
    let hz = ColecoSession::ticks_per_second().get();
    let host_instructions = sample.instructions.map(|counts| counts[root as usize]);
    let instructions_per_second = host_instructions.and_then(|count| {
        u64::try_from(u128::from(count) * u128::from(hz) / u128::from(ticks)).ok()
    });
    let milliseconds_per_field =
        sample.wall[root as usize].as_secs_f64() * 1000.0 / f64::from(opts.fields);
    let name = format!("Exact ({})", opts.workload);
    println!(
        "{name}  {} host instr/emu s · {milliseconds_per_field:.3} ms/field",
        instructions_per_second.map_or_else(|| "unavailable".into(), |n| n.to_string())
    );
    let row = Row {
        instructions_per_second,
        host_instructions,
        work: ticks,
        milliseconds_per_field,
        budget: None,
    };
    let report = Report {
        version: 1,
        target: format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        cpu,
        sha1,
        firmware_sha1,
        warmup: opts.warmup,
        fields: opts.fields,
        ticks,
        hz,
        width,
        vdp_columns: 0,
        state: session.state_hash().map_err(|error| format!("{error:?}"))?,
        plain_instructions_per_second: instructions_per_second,
        plain_ms_per_field: milliseconds_per_field,
        profiled_ms_per_field: None,
        stages: BTreeMap::from([(name, row)]),
    };
    save_and_compare(&report, opts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::coleco::debug::Storage;
    use top_runtime::tool::{self, Frame};

    #[test]
    fn nmi_redraws_the_tile_and_the_module_adds_a_second_tone() {
        let capture = |name, storage| {
            let mut session = boot(config(name).unwrap(), cartridge(), vectors()).unwrap();
            fields(&mut session, 1).unwrap();
            let mut last = Frame::default();
            let frames = [2_u8, 3].map(|field| {
                last = tool::run_frame(&mut session, &last).unwrap();
                assert!(last.visible && last.peak > 0, "{name} field {field}");
                assert_eq!((last.width, last.height), (284, 192));
                let board = session.system().machine().board();
                assert_eq!(board.ram_at(0x7000), Some(storage));
                assert_eq!(board.peek_memory(0x7000), Some(field));
                assert_eq!(board.peek_memory(0x7001), Some(0x7f));
                assert_eq!(board.video().vram()[0], field);
                last
            });
            assert_ne!(frames[0].picture, frames[1].picture);
            frames
        };
        for (stock, module) in [
            ("coleco-ntsc", "coleco-sgm-ntsc"),
            ("coleco-pal", "coleco-sgm-pal"),
        ] {
            let base = capture(stock, (Storage::Ram, 0));
            let expanded = capture(module, (Storage::ModuleRam, 0x7000));
            for (plain, mixed) in base.into_iter().zip(expanded) {
                assert_eq!(plain.picture, mixed.picture);
                assert_ne!(plain.sound, mixed.sound);
                assert!(mixed.peak > plain.peak);
            }
        }
    }

    #[test]
    fn census_excludes_warmup_and_hashes_the_last_measured_cut() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.json");
        let mut reports = Vec::new();
        for (name, ticks) in [
            ("coleco-ntsc", 2_688_120),
            ("coleco-pal", 3_211_380),
            ("coleco-sgm-ntsc", 2_688_120),
            ("coleco-sgm-pal", 3_211_380),
        ] {
            let opts = Options {
                workload: name.into(),
                warmup: 1,
                fields: 2,
                json: Some(path.clone()),
                baseline: None,
                threshold: 0.0,
                wall_only: true,
                exhaustive: false,
                snes_export: None,
                snes_hold: false,
                early_starts: false,
                family: None,
                firmware: None,
            };
            let config = config(name).unwrap();
            run(config, &opts, None).unwrap();
            let report: Report = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!(report.sha1, format!("{:x}", Sha1::digest(cartridge())));
            assert_eq!(
                report.firmware_sha1,
                Some(format!("{:x}", Sha1::digest(vectors())))
            );
            assert_eq!((report.warmup, report.fields, report.width), (1, 2, 284));
            assert_eq!((report.hz, report.ticks), (161_079_525, 2 * ticks));
            let row = &report.stages[&format!("Exact ({name})")];
            assert_eq!(row.work, report.ticks);
            assert_eq!(row.host_instructions, None);
            assert_eq!(row.instructions_per_second, None);
            assert_eq!(report.plain_instructions_per_second, None);

            let mut reference = boot(config, cartridge(), vectors()).unwrap();
            fields(&mut reference, 3).unwrap();
            assert_eq!(report.state, reference.state_hash().unwrap(), "{name}");
            for previous in &reports {
                let error = crate::compare(previous, &report, 0.0).unwrap_err();
                assert!(error.contains("incompatible baseline"));
            }
            reports.push(report);
        }
    }
}
