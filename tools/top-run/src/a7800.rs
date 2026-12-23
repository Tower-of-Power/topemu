// SPDX-License-Identifier: MPL-2.0
//! Stock Atari 7800 launch, canonical field receipts and confirmed saves.

use std::{ffi::OsString, num::NonZeroU64, path::PathBuf};
use top_content::{Family, FamilyChoice, Source};
use top_core::{
    a7800::{HscMedia, SaveMedia, cartridge_battery_key},
    cartridge::a7800::{BoardChoice, Expansion, resolve_with_music},
};
use top_host_api::{CoreSession, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, VideoOut};
use top_session::{
    A7800Session, WriteAck,
    a7800::{PowerOn, battery_filename, hsc_filename},
};

use top_runtime::{A7800BatteryFile, launch::a7800::HscChoice};

pub(super) const USAGE: &str = "top-run --a7800 ROM [--bios FILE | --bios-dir DIR] [--board header|catalogue] [--hsc auto|on|off|xm] [--hsc-rom FILE] [--frames N] [--saves DIR] [--ram ADDR:BYTE] [--rom BANK:OFFSET:BYTE]";

#[derive(Default)]
struct Options {
    bios: Option<PathBuf>,
    hsc: HscChoice,
    hsc_rom: Option<PathBuf>,
    firmware: Option<PathBuf>,
    saves: Option<PathBuf>,
    board: BoardChoice,
    frames: u32,
    patches: Vec<top_cheats::Patch>,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<(PathBuf, Self), String> {
        let path = PathBuf::from(args.next().ok_or(USAGE)?);
        let mut options = Self {
            frames: 1,
            ..Self::default()
        };
        while let Some(flag) = args.next() {
            let value = args.next().ok_or(USAGE)?;
            match flag.to_str() {
                Some("--bios") => options.bios = Some(value.into()),
                Some("--hsc-rom") => options.hsc_rom = Some(value.into()),
                Some("--hsc") => {
                    options.hsc = match value.to_str() {
                        Some("auto") => HscChoice::Auto,
                        Some("on") => HscChoice::On,
                        Some("off") => HscChoice::Off,
                        Some("xm") => HscChoice::Xm,
                        _ => return Err(USAGE.into()),
                    };
                }
                Some("--bios-dir") => options.firmware = Some(value.into()),
                Some("--saves") => options.saves = Some(value.into()),
                Some("--frames") => {
                    options.frames = value.to_str().ok_or(USAGE)?.parse().map_err(|_| USAGE)?;
                }
                Some("--board") => {
                    options.board = match value.to_str() {
                        Some("header") => BoardChoice::Header,
                        Some("catalogue") => BoardChoice::Catalogue,
                        _ => return Err(USAGE.into()),
                    }
                }
                Some("--ram" | "--rom") => {
                    let kind = if flag == "--ram" {
                        top_cheats::Kind::Ram
                    } else {
                        top_cheats::Kind::Rom
                    };
                    options.patches.push(
                        top_cheats::decode(
                            top_cheats::System::Atari7800,
                            kind,
                            value.to_str().ok_or(USAGE)?,
                        )
                        .map_err(|error| error.to_string())?,
                    );
                }
                _ => return Err(USAGE.into()),
            }
        }
        Ok((path, options))
    }
}

#[allow(clippy::too_many_lines)]
pub(super) fn dispatch(args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let (path, opts) = Options::parse(args)?;
    let source = Source::file(path);
    let (image, _, _) = source
        .read_family(FamilyChoice::Explicit(Family::Atari7800), None)
        .map_err(|error| error.to_string())?;
    let expansion = opts.hsc.expansion();
    let loose = source.member.is_none().then_some(source.path.as_path());
    let music = top_runtime::launch::a7800::cartridge_music(&image, opts.board, expansion, loose)
        .unwrap_or_else(|error| {
            eprintln!("BupChip music: {error}");
            None
        });
    let cart = resolve_with_music(&image, opts.board, expansion, music.is_some())
        .map_err(|error| format!("Atari 7800 content: {error:?}"))?;
    let bios = top_runtime::launch::a7800::resolve_bios(
        cart.board().region,
        opts.bios.as_deref(),
        opts.firmware.as_deref(),
    )
    .map_err(|error| error.to_string())?;
    let mut store = opts
        .saves
        .as_ref()
        .zip(cartridge_battery_key(*cart.board(), cart.image.payload))
        .map(|(folder, key)| A7800BatteryFile::open(folder.join(battery_filename(key))))
        .transpose()
        .map_err(|error| error.to_string())?;
    let expansion = cart.board().expansion;
    let hsc_rom = top_runtime::launch::a7800::resolve_expansion_hsc_rom(
        expansion,
        opts.hsc_rom.as_deref(),
        opts.firmware.as_deref(),
    )
    .map_err(|error| error.to_string())?;
    let mut hsc_store = opts
        .saves
        .as_ref()
        .filter(|_| expansion != Expansion::None)
        .map(|folder| A7800BatteryFile::open(folder.join(hsc_filename(cart.board().region))))
        .transpose()
        .map_err(|error| error.to_string())?;
    let mut session = A7800Session::boot_with_saves(
        &cart,
        PowerOn::default(),
        Some(&bios),
        store.as_ref().and_then(A7800BatteryFile::initial),
        SaveMedia {
            hsc: HscMedia {
                rom: hsc_rom.as_deref(),
                sram: hsc_store.as_ref().and_then(A7800BatteryFile::initial),
            },
            eeprom: None,
            bupchip: music.as_ref(),
        },
        top_cheats::Patches::from_patches(opts.patches),
        NonZeroU64::MIN,
    )
    .map_err(|error| error.to_string())?;
    let ctl = RunControl {
        video: false,
        audio: false,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    for _ in 0..opts.frames {
        let outcome = session.run_frame(
            ctl,
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut Sink,
                effects: &mut Sink,
            },
        );
        if let Some(store) = &mut store
            && let Some((batch, base)) = session.battery_write()
        {
            let id = commit(store, batch, base)?;
            session.acknowledge_battery(id, WriteAck::Complete);
        }
        if let Some(store) = &mut hsc_store
            && let Some((batch, base)) = session.hsc_write()
        {
            let id = commit(store, batch, base)?;
            session.acknowledge_hsc(id, WriteAck::Complete);
        }
        if let Some(field) = session.take_last_field() {
            let state = session.state_hash().map_err(|error| format!("{error:?}"))?;
            println!(
                "frame={} cut={} digest={:?} state={state:016x}",
                field.index,
                field.end.edge,
                session.digests()
            );
        }
        if let RunOutcome::Stopped(stop) = outcome {
            return Err(format!(
                "Atari 7800 stopped at {}: {:?}",
                stop.cut.edge,
                session.last_board_stop()
            ));
        }
    }
    Ok(())
}

fn commit(
    store: &mut A7800BatteryFile,
    batch: &top_session::SaveWrite,
    base: &[u8],
) -> Result<u64, String> {
    let mut image = base.to_vec();
    for page in batch.pages() {
        image[page.offset..page.offset + page.bytes.len()].copy_from_slice(&page.bytes);
    }
    store.commit(&image).map_err(|error| error.to_string())?;
    Ok(batch.id())
}

struct Sink;
impl top_host_api::AudioSink for Sink {
    fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
}
impl top_host_api::EffectSink for Sink {
    fn stage(&mut self, _: top_host_api::Effect) {}
}
