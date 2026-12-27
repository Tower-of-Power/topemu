// SPDX-License-Identifier: MPL-2.0
//! `WonderSwan` and `WonderSwan` Color Exact session census (PERF1).
//!
//! # Cartridge and ports
//!
//! 1. The firmware-free start leaves a cleared screen map in RAM. The last
//!    bank holds the V30MZ program and reset jump. Port 60h selects packed
//!    four-bit tiles on Color. ASWAN uses two planes and shade ports 1Ch–1Dh.
//! 2. The CPU polls the line at 02h and advances scroll 10h once per blank.
//!    Screen 1 and sprites (00h) use separate palettes. The table at 1000h
//!    (04h, 06h) is copied during line 144 for the following scan.
//! 3. Channel 1 reads a 32-step wave (8Fh). Ports 80h–81h set the period,
//!    88h sets the stereo levels and 90h–91h enable playback on headphones.
//!
//! Register formats and rates are `single-source (WSdev)`. The first cut
//! at line 145 and mode latch at line 0 follow the model (U-4363). Warm-up
//! absorbs the initial partial field and startup state (U-4383).
//!
//! # References
//!
//! - `crates/top-machine-wswan/src/boot.rs:10-33`, `crates/top-cart/src/wswan.rs:146-255`.
//! - `crates/top-wswan/src/lib.rs:18-48,72-85`, `crates/top-wswan/src/video/beam.rs:5-21`.
//! - `crates/top-wswan/src/sound.rs:31-80,131-155`, `crates/top-machine-wswan/src/output.rs:20-29`.

use std::{collections::BTreeMap, hint::black_box, num::NonZeroU64};

use sha1::{Digest, Sha1};
use top_core::{
    cartridge::wswan::checksum,
    wswan::{FIELD_TICKS, MASTER_HZ},
};
use top_host_api::{
    AudioSink, CoreSession, ExecutionReport, PcmBatch,
    clock::{CivilTime, ClockChoice},
};
use top_runtime::performance::{self, Stage};
use top_session::wswan::{Cartridge, Images, Model, WswanSession};

use super::{Options, Report, Row, frame_with_audio, save_and_compare};

pub(super) fn model(name: &str) -> Option<Model> {
    match name {
        "wswan" => Some(Model::Aswan),
        "wswan-color" => Some(Model::Sphinx),
        _ => None,
    }
}

fn out(code: &mut Vec<u8>, port: u8, value: u8) {
    code.extend([0xb0, value, 0xe6, port]); // MOV AL,value / OUT port,AL
}

fn store(code: &mut Vec<u8>, address: u16, word: u16) {
    code.extend([0xc7, 0x06]); // MOV word [address],word
    code.extend(address.to_le_bytes());
    code.extend(word.to_le_bytes());
}

fn cartridge(model: Model) -> Vec<u8> {
    let mut code = vec![0xfa, 0x31, 0xc0, 0x8e, 0xd8]; // CLI / XOR AX,AX / MOV DS,AX
    // Tile 0 alternates two colours. Tile 1 fills a sprite in palette 8.
    if model.is_colour() {
        out(&mut code, 0x60, 0xe0);
        store(&mut code, 0xfe12, 0x026d);
        store(&mut code, 0xfe1c, 0x05de);
        store(&mut code, 0xff1e, 0x0f93);
        for offset in (0..32).step_by(2) {
            store(&mut code, 0x4000 + offset, 0x9e9e);
            store(&mut code, 0x4020 + offset, 0xffff);
        }
    } else {
        out(&mut code, 0x1c, 0x40);
        out(&mut code, 0x1d, 0xfc);
        out(&mut code, 0x20, 0x10);
        out(&mut code, 0x21, 0x32);
        out(&mut code, 0x31, 0x30);
        for offset in (0..16).step_by(2) {
            store(&mut code, 0x2000 + offset, 0x55aa);
            store(&mut code, 0x2010 + offset, 0xffff);
        }
    }
    let mut entry = 0x1000;
    for y in (8..136).step_by(16) {
        for x in (16..208).step_by(24) {
            store(&mut code, entry, 1);
            store(&mut code, entry + 2, u16::from_le_bytes([y, x]));
            entry += 4;
        }
    }
    out(&mut code, 0x04, 8);
    out(&mut code, 0x06, 64);
    out(&mut code, 0x07, 1); // Screen 1 map at 0800h, all tile 0.
    out(&mut code, 0x00, 5);

    let wave = [
        0x3210, 0x7654, 0xba98, 0xfedc, 0xcdef, 0x89ab, 0x4567, 0x0123,
    ];
    for (address, word) in (0x1800..).step_by(2).zip(wave) {
        store(&mut code, address, word);
    }
    out(&mut code, 0x8f, 0x60);
    out(&mut code, 0x80, 0x40); // 0740h gives 192 clocks per step, 500 Hz.
    out(&mut code, 0x81, 7);
    out(&mut code, 0x88, 0xc6);
    out(&mut code, 0x90, 1);
    out(&mut code, 0x91, 8);

    code.extend([
        0xb3, 0, // MOV BL,0
        0xe4, 2, 0x3c, 144, 0x75, 0xfa, // Wait for line 144.
        0xfe, 0xc3, 0x88, 0xd8, 0xe6, 0x10, // INC BL / MOV AL,BL / OUT 10h,AL
        0xe4, 2, 0x3c, 144, 0x74, 0xfa, // Wait for the line to end.
        0xeb, 0xec, // JMP back to the first poll.
    ]);

    let mut rom = vec![0; 0x2_0000];
    rom[0x1_0000..][..code.len()].copy_from_slice(&code);
    let footer = &mut rom[0x1_fff0..];
    footer[..5].copy_from_slice(&[0xea, 0, 0, 0, 0xf0]); // JMP F000:0000
    footer[7] = u8::from(model.is_colour());
    footer[12] = 4; // 16-bit bus, no wait, no save or clock.
    let sum = checksum(&rom);
    rom[0x1_fffe..].copy_from_slice(&sum.to_le_bytes());
    rom
}

fn boot(model: Model, rom: Vec<u8>) -> Result<WswanSession, String> {
    let cart = Cartridge::from_rom(rom.into())
        .map_err(|error| format!("WonderSwan benchmark cartridge: {error:?}"))?;
    WswanSession::boot(
        model,
        cart,
        None,
        Images::default(),
        ClockChoice::Fixed(CivilTime::MIN),
        NonZeroU64::MIN,
    )
    .map_err(|error| format!("WonderSwan benchmark launch: {error}"))
}

#[derive(Default)]
struct Audio {
    next: u64,
    invalid: bool,
}

impl AudioSink for Audio {
    fn push(&mut self, pcm: PcmBatch<'_>) {
        self.invalid |= pcm.first != self.next
            || pcm.rate.numerator != 48_000
            || pcm.rate.denominator != NonZeroU64::MIN;
        self.next += black_box(pcm.frames).len() as u64;
    }
}

fn fields(session: &mut WswanSession, audio: &mut Audio, count: u32) -> Result<u32, String> {
    let mut width = 0;
    for _ in 0..count {
        let picture = frame_with_audio(session, audio)?;
        if (picture.width, picture.height) != (224, 144) || picture.pixels.len() != 224 * 144 * 4 {
            return Err("incomplete WonderSwan picture".into());
        }
        width = picture.width;
        // The last 24 kHz window can still be open. Check the cumulative
        // count so a missing pair cannot slip through on every field.
        let due = session.cut().edge / u64::from(MASTER_HZ / 48_000);
        if audio.invalid || !(due.saturating_sub(2)..=due).contains(&audio.next) {
            return Err("incomplete WonderSwan audio".into());
        }
    }
    Ok(width)
}

pub(super) fn run(model: Model, opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    let rom = cartridge(model);
    let sha1 = format!("{:x}", Sha1::digest(&rom));
    let mut session = boot(model, rom)?;
    if session.execution() != Some(ExecutionReport::EXACT) {
        return Err("WonderSwan benchmark requires Exact".into());
    }
    let mut audio = Audio::default();
    fields(&mut session, &mut audio, opts.warmup)?;
    let start = session.cut().edge;
    let root = Stage::Presentation;
    let (width, sample) = performance::measure(!opts.wall_only, root, |_| {
        fields(&mut session, &mut audio, opts.fields)
    });
    let width = width?;
    let ticks = session.cut().edge - start;
    if ticks != u64::from(opts.fields) * FIELD_TICKS {
        return Err("unexpected WonderSwan field duration".into());
    }
    let hz = WswanSession::ticks_per_second().get();
    let host_instructions = sample.instructions.map(|counts| counts[root as usize]);
    let instructions_per_second = host_instructions.and_then(|count| {
        u64::try_from(u128::from(count) * u128::from(hz) / u128::from(ticks)).ok()
    });
    let milliseconds_per_field =
        sample.wall[root as usize].as_secs_f64() * 1000.0 / f64::from(opts.fields);
    let name = format!("Exact ({})", opts.workload);
    println!(
        "{name}  {} host instr/emu s · {milliseconds_per_field:.3} ms/field · {:.2}x real time",
        instructions_per_second.map_or_else(|| "unavailable".into(), |n| n.to_string()),
        13.25 / milliseconds_per_field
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
        firmware_sha1: None,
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
    use top_core::wswan::Footer;
    use top_host_api::PixelFormat;

    #[derive(Default)]
    struct Samples(Vec<[i16; 2]>);

    impl AudioSink for Samples {
        fn push(&mut self, pcm: PcmBatch<'_>) {
            self.0.extend_from_slice(pcm.frames);
        }
    }

    #[test]
    fn wswan_scrolls_behind_sprites_and_delivers_stereo() {
        for (model, stripes, sprite) in [
            (Model::Aswan, [0x33_3333, 0xbb_bbbb], 0_u32),
            (Model::Sphinx, [0x55_ddee, 0x22_66dd], 0xff_9933),
        ] {
            let rom = cartridge(model);
            let footer = Footer::from_rom(&rom).unwrap();
            assert_eq!(footer.checksum(), checksum(&rom));
            assert_eq!(footer.colour(), model.is_colour());
            let mut session = boot(model, rom).unwrap();
            assert_eq!(session.execution(), Some(ExecutionReport::EXACT));
            fields(&mut session, &mut Audio::default(), 1).unwrap();
            assert_eq!(session.cut().edge, 145 * 1024);

            for background in stripes {
                let mut sound = Samples::default();
                let frame = frame_with_audio(&mut session, &mut sound).unwrap();
                assert_eq!(frame.format, PixelFormat::Xrgb8888);
                assert_eq!((frame.width, frame.height, frame.pitch), (224, 144, 896));
                let mut pixels = frame
                    .pixels
                    .chunks_exact(4)
                    .map(|p| u32::from_ne_bytes(p.try_into().unwrap()));
                assert_eq!(pixels.next(), Some(background));
                assert_eq!(pixels.filter(|&p| p == sprite).count(), 64 * 8 * 8);

                // A sound window can remain open at either cut. Each native
                // sample is delivered twice, with a 2:1 headphone balance.
                assert!((634..=638).contains(&sound.0.len()));
                assert!(sound.0.contains(&[5760, 2880]));
                assert!(sound.0.contains(&[0, 0]));
                assert!(sound.0.chunks_exact(2).all(|pair| pair[0] == pair[1]));
            }
        }
    }

    #[test]
    fn wswan_census_repeats_the_measured_cut_and_separates_baselines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.json");
        let mut previous = None;
        for name in ["wswan", "wswan-color"] {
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
            let model = model(name).unwrap();
            let measure = || -> Report {
                run(model, &opts, None).unwrap();
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap()
            };
            let mut first = measure();
            let mut repeat = measure();
            let rom = cartridge(model);
            assert_eq!(first.sha1, format!("{:x}", Sha1::digest(&rom)));
            assert_eq!(first.firmware_sha1, None);
            assert_eq!((first.warmup, first.fields, first.width), (1, 2, 224));
            assert_eq!((first.hz, first.ticks), (12_288_000, 2 * 162_816));
            let mut reference = boot(model, rom).unwrap();
            for _ in 0..3 {
                crate::frame(&mut reference).unwrap();
            }
            assert_eq!(first.state, reference.state_hash().unwrap());
            assert!(
                crate::compare(&first, &repeat, 0.0)
                    .unwrap_err()
                    .contains("lacks retired instructions")
            );

            // Exercise the counted comparison on hosts without a PMU.
            for report in [&mut first, &mut repeat] {
                assert_eq!(report.stages.len(), 1);
                let row = report.stages.get_mut(&format!("Exact ({name})")).unwrap();
                assert_eq!(row.work, report.ticks);
                assert_eq!(row.host_instructions, None);
                assert_eq!(row.instructions_per_second, None);
                assert_eq!(report.plain_instructions_per_second, None);
                row.instructions_per_second = Some(1000);
                report.plain_instructions_per_second = Some(1000);
            }
            crate::compare(&first, &repeat, 0.0).unwrap();
            repeat.state ^= 1;
            assert!(crate::compare(&first, &repeat, 0.0).is_err());
            if let Some(other) = &previous {
                assert!(crate::compare(other, &first, 0.0).is_err());
            }
            previous = Some(first);
        }
    }
}
