// SPDX-License-Identifier: MPL-2.0
//! Headless Game Boy Advance ROM runner for the public test ROMs.
//!
//! `gba-rom-runner ROM [CLOCKS] [--bios FILE] [--boot] [--keys FIELD:MASK,...]
//! [--shot FILE.ppm] [--sram FILE] [--expect SHA256,...]`
//!
//! Runs whole fields until `CLOCKS` GBA clocks have passed and hashes the last
//! picture. With `--expect` it stops at the first picture with one of those
//! hashes and prints `PASS`; without it, it prints the hash of the last
//! picture. `--boot` starts at the BIOS entry instead of the cartridge.
//! `--sram` writes the backup memory after the run.

use std::{io::Write, num::NonZeroU64, process::ExitCode};

use sha2::{Digest, Sha256};
use top_core::gba::{
    GbaConsole, GbaEntry, GbaFirmwareSource, GbaInput, KeyMask,
    cart::{Overrides, RtcSeed},
    resolve_gba_firmware,
};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, PcmBatch,
    PixelFormat, RunControl, RunOutcome, VideoOut,
};
use top_session::gba::{GbaCartInputs, GbaFirmware, GbaGamePak, GbaSession};

const EDGES_PER_CLOCK: u64 = 375;

struct Sink;

impl AudioSink for Sink {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

impl EffectSink for Sink {
    fn stage(&mut self, _: Effect) {}
}

struct Args {
    rom: String,
    clocks: u64,
    bios: Option<String>,
    boot: bool,
    keys: Vec<(u64, u16)>,
    shot: Option<String>,
    sram: Option<String>,
    expect: Vec<String>,
}

fn parse() -> Option<Args> {
    let mut words = std::env::args().skip(1);
    let mut args = Args {
        rom: words.next()?,
        clocks: 10 * 16_777_216,
        bios: None,
        boot: false,
        keys: Vec::new(),
        shot: None,
        sram: None,
        expect: Vec::new(),
    };
    while let Some(word) = words.next() {
        match word.as_str() {
            "--bios" => args.bios = Some(words.next()?),
            "--boot" => args.boot = true,
            "--shot" => args.shot = Some(words.next()?),
            "--sram" => args.sram = Some(words.next()?),
            "--expect" => args.expect = words.next()?.split(',').map(str::to_owned).collect(),
            "--keys" => {
                for event in words.next()?.split(',') {
                    let (field, mask) = event.split_once(':')?;
                    args.keys
                        .push((field.parse().ok()?, u16::from_str_radix(mask, 16).ok()?));
                }
            }
            clocks => args.clocks = clocks.parse().ok()?,
        }
    }
    Some(args)
}

fn run(args: &Args) -> Result<bool, String> {
    let rom = std::fs::read(&args.rom).map_err(|e| format!("{}: {e}", args.rom))?;
    let stock = args
        .bios
        .as_ref()
        .map(|path| std::fs::read(path).map_err(|e| format!("{path}: {e}")))
        .transpose()?;
    let source = if stock.is_some() {
        GbaFirmwareSource::Stock
    } else {
        GbaFirmwareSource::Open
    };
    let entry = if args.boot {
        GbaEntry::Intro
    } else {
        GbaEntry::DirectCart
    };
    let (boot, bytes) = resolve_gba_firmware(source, entry, stock.as_deref())
        .map_err(|e| format!("firmware: {e:?}"))?;
    let pak = GbaGamePak::resolve(rom.into_boxed_slice(), Overrides::default(), None)
        .map_err(|e| format!("cartridge: {e:?}"))?;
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
    .map_err(|e| format!("launch: {e:?}"))?;
    let mut hash = String::new();
    let mut picture = Vec::new();
    let mut field = 0;
    let mut passed = false;
    while session.cut().edge() / EDGES_PER_CLOCK < args.clocks && !passed {
        for &(_, mask) in args.keys.iter().filter(|event| event.0 == field) {
            let mask = KeyMask::new(mask).ok_or("a key mask has ten bits")?;
            session
                .push_input(session.cut(), GbaInput::Keys(mask))
                .map_err(|e| format!("input: {e:?}"))?;
        }
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Sink,
            effects: &mut Sink,
        };
        let outcome = session.run_frame(
            RunControl {
                video: true,
                audio: true,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            },
            &mut out,
        );
        if outcome != RunOutcome::FrameDone {
            return Err(format!("field {field}: {outcome:?}"));
        }
        field += 1;
        if let VideoOut::Software(frame) = out.video {
            assert_eq!(frame.format, PixelFormat::Rgb1555);
            picture.clear();
            for row in frame.pixels.chunks(frame.pitch as usize) {
                for pixel in row[..frame.width as usize * 2].chunks_exact(2) {
                    let pixel = u16::from_le_bytes([pixel[0], pixel[1]]);
                    picture.extend([10, 5, 0].map(|shift| {
                        let level = (pixel >> shift & 31) as u8;
                        level << 3 | level >> 2
                    }));
                }
            }
            hash = format!("{:x}", Sha256::digest(&picture));
            passed = args.expect.contains(&hash);
        }
    }
    if let Some(path) = &args.shot {
        let mut file = std::fs::File::create(path).map_err(|e| format!("{path}: {e}"))?;
        write!(file, "P6\n240 160\n255\n")
            .and_then(|()| file.write_all(&picture))
            .map_err(|e| format!("{path}: {e}"))?;
    }
    if let Some(path) = &args.sram {
        let save = session.confirmed_save().map_or(&[][..], |save| save.0);
        std::fs::write(path, save).map_err(|e| format!("{path}: {e}"))?;
    }
    if passed {
        println!("PASS");
    } else {
        println!("{hash}");
    }
    Ok(passed || args.expect.is_empty())
}

fn main() -> ExitCode {
    let Some(args) = parse() else {
        eprintln!("see the header of gba-rom-runner.rs for the arguments");
        return ExitCode::FAILURE;
    };
    match run(&args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
