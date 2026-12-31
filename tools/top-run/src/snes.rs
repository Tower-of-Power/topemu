// SPDX-License-Identifier: MPL-2.0
//! Super Nintendo cartridges, through the resolver and the builder of the
//! desktop. The console starts with the built-in open IPL and no saved RAM.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use top_content::{
    Family, FamilyChoice, Source,
    firmware::snes::chips::{ChipRom, resolve_chip},
    snes::{SnesLoadOptions, SnesLoaderKind},
};
use top_runtime::{
    snes::{SnesLaunch, build_snes_session, resolve_snes_for_loader},
    tool::{self, Frame, short},
};
use top_session::SnesSession;

pub(super) const USAGE: &str = "top-run --snes ROM FRAMES [--bios-dir DIR]";

pub(super) fn dispatch(mut args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let path = PathBuf::from(args.next().ok_or(USAGE)?);
    let frames: u64 = args
        .next()
        .and_then(|count| count.to_str()?.parse().ok())
        .ok_or(USAGE)?;
    let mut bios = None;
    while let Some(flag) = args.next() {
        if flag != "--bios-dir" {
            return Err(USAGE.into());
        }
        bios = Some(PathBuf::from(args.next().ok_or(USAGE)?));
    }
    let mut session = start(&path, bios.as_deref())?;
    let mut last = Frame::default();
    for index in 0..frames {
        last = tool::run_frame(&mut session, &last)?;
        let picture = last.picture.as_ref().map_or(0, short);
        println!(
            "snes frame={index} size={}x{} picture={picture:016x} sound={:016x}",
            last.width,
            last.height,
            short(&last.sound),
        );
    }
    Ok(())
}

fn start(path: &Path, bios: Option<&Path>) -> Result<SnesSession, String> {
    let (image, source, _) = Source::file(path)
        .read_family(FamilyChoice::Explicit(Family::Snes), None)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let options = SnesLoadOptions {
        file_name: source
            .game_path()
            .file_name()
            .and_then(|name| name.to_str())
            .map(ToOwned::to_owned),
        ..SnesLoadOptions::default()
    };
    let resolved = resolve_snes_for_loader(&image, &options, SnesLoaderKind::Headless)
        .map_err(|error| error.to_string())?;
    let chip = ChipRom::of(&resolved.board)
        .map(|chip| resolve_chip(chip, None, bios))
        .transpose()
        .map_err(|error| match bios {
            Some(_) => error.to_string(),
            None => format!("{error} Name that folder with --bios-dir."),
        })?;
    let launch = SnesLaunch {
        chip: chip.as_ref().map(|found| &found.firmware),
        ..SnesLaunch::default()
    };
    build_snes_session(&resolved, &launch)
        .map_err(|error| format!("Could not start this Super Nintendo cartridge: {error:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `LoROM` image of the project with an endless loop: board type `kind`,
    /// and `subtype` in the extended header.
    fn cartridge(len: usize, kind: u8, subtype: u8) -> Vec<u8> {
        let mut rom = vec![0; len];
        // Zeros after the loop would look like the header of a copier.
        rom[..0x200].fill(0xea);
        rom[..3].copy_from_slice(&[0x78, 0x80, 0xfe]);
        rom[0x7fbf] = subtype;
        rom[0x7fc0..0x7fd5].copy_from_slice(b"TOPEMU RUN TEST      ");
        rom[0x7fd5..0x7fd9].copy_from_slice(&[0x20, kind, 10, 0]);
        rom[0x7fdc..0x7fe0].copy_from_slice(&[0x55, 0xaa, 0xaa, 0x55]);
        rom[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
        rom
    }

    #[test]
    fn a_super_fx_cartridge_runs_and_the_other_chips_ask_for_their_files() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("game.sfc");
        std::fs::write(&path, cartridge(0x10_0000, 0x15, 0)).unwrap();
        let mut session = start(&path, None).unwrap();
        let frame = tool::run_frame(&mut session, &Frame::default()).unwrap();
        assert!(frame.picture.is_some());

        for (len, kind, subtype, file) in [
            (0x20_0000, 0xf3, 0x10, "cx4.data.rom"),
            (0x08_0000, 0x03, 0, "dsp1b.program.rom"),
            (0x10_0000, 0xf6, 0x01, "st010.program.rom"),
        ] {
            std::fs::write(&path, cartridge(len, kind, subtype)).unwrap();
            for bios in [None, Some(folder.path())] {
                let error = start(&path, bios).err().unwrap();
                assert!(error.contains(file), "{error}");
            }
        }
    }
}
