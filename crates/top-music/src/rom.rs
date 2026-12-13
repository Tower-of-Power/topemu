// SPDX-License-Identifier: MPL-2.0
//! Build a linear MD cartridge with the pinned 0BSD runtime.
//! See docs/specs/music/topsound-driver.md for the cartridge and bank layout.

use std::{borrow::Cow, fmt};

use crate::{
    RenderProfile, Song, compiler,
    driver::{DriverStream, STOP},
};

const SHELL: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/shell.bin"));
const PLAIN: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/player-plain.bin"));
const DAC: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/player-dac.bin"));
const NOTICE: &[u8] = include_bytes!("../../../firmware/md-sound/LICENSE");
const PLAYER_SIZE: usize = 0x1ffe;
const PLAYER: usize = 0x2000;
const LICENCE: usize = 0x4000;
const BANK: usize = 0x8000;
const ROM_LIMIT: usize = 0x40_0000;

const _: () = {
    assert!(SHELL.len() <= PLAYER_SIZE);
    assert!(PLAIN.len() <= 0x1ff0 && DAC.len() <= 0x1ff0);
    assert!(LICENCE + NOTICE.len() < BANK);
};

#[derive(Debug)]
pub enum Error {
    Compile(compiler::Error),
    PlainWindow { tick: usize },
    CartridgeCapacity { tick: usize },
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Compile(error) => error.fmt(out),
            Self::PlainWindow { tick } => {
                write!(
                    out,
                    "tick {tick} exceeds the 32 KiB plain player stream window"
                )
            }
            Self::CartridgeCapacity { tick } => {
                write!(
                    out,
                    "tick {tick} exceeds the 4 MiB linear cartridge capacity"
                )
            }
        }
    }
}

impl std::error::Error for Error {}

/// Export one pass of a zero-based subsong. An explicit region recompiles the
/// schedule and resamples DAC slots using that region's song clock.
///
/// # Errors
///
/// Returns compiler diagnostics or a cartridge capacity error.
pub fn export(
    song: &Song,
    subsong: usize,
    region: Option<RenderProfile>,
) -> Result<Vec<u8>, Error> {
    let profile = region.unwrap_or(song.render_profile);
    let mut song = Cow::Borrowed(song);
    if profile != song.render_profile {
        song.to_mut().render_profile = profile;
    }
    let compiled =
        compiler::compile(&song, subsong, compiler::Options::default()).map_err(Error::Compile)?;
    let mut rom = shell(&song, compiled.driver.uses_dac());
    pack(&compiled.driver, &mut rom)?;
    finish(&mut rom);
    Ok(rom)
}

fn shell(song: &Song, dac: bool) -> Vec<u8> {
    let player = if dac { DAC } else { PLAIN };
    let mut rom = vec![0; BANK];
    rom[..SHELL.len()].copy_from_slice(SHELL);
    rom[PLAYER_SIZE..PLAYER].copy_from_slice(
        &u16::try_from(player.len())
            .expect("player fits Z80 RAM")
            .to_be_bytes(),
    );
    rom[PLAYER..PLAYER + player.len()].copy_from_slice(player);
    rom[LICENCE..LICENCE + NOTICE.len()].copy_from_slice(NOTICE);
    let title = title(song);
    rom[0x120..0x150].copy_from_slice(&title);
    rom[0x150..0x180].copy_from_slice(&title);
    rom[0x1f0..0x1f2].copy_from_slice(match song.render_profile {
        RenderProfile::Ntsc => b"JU",
        RenderProfile::Pal => b"E ",
    });

    rom
}

fn finish(rom: &mut Vec<u8>) {
    rom.resize(rom.len().next_multiple_of(2), 0);
    let end = u32::try_from(rom.len() - 1).expect("linear cartridge end address");
    rom[0x1a4..0x1a8].copy_from_slice(&end.to_be_bytes());
    let checksum = rom[0x200..].chunks_exact(2).fold(0_u16, |sum, word| {
        sum.wrapping_add(u16::from_be_bytes([word[0], word[1]]))
    });
    rom[0x18e..0x190].copy_from_slice(&checksum.to_be_bytes());
}

fn title(song: &Song) -> [u8; 48] {
    let mut bytes = [b' '; 48];
    let value = song
        .ext
        .get("metadata")
        .and_then(|meta| meta.get("title"))
        .and_then(toml::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("TOPSOUND");
    for (byte, ch) in bytes.iter_mut().zip(value.chars()) {
        *byte = match ch.to_ascii_uppercase() {
            ch @ ('A'..='Z' | '0'..='9' | ' ' | '-') => u8::try_from(ch).expect("ASCII"),
            _ => b'?',
        };
    }
    bytes
}

fn pack(stream: &DriverStream, rom: &mut Vec<u8>) -> Result<(), Error> {
    let mut bank_end = 2 * BANK;
    let mut record = Vec::new();
    for (index, tick) in stream.ticks().iter().enumerate() {
        record.clear();
        tick.encode(&mut record);
        // Keep room for either a stop count or an extra byte on the
        // previous tick's final DAC-only slot (sample, tag 5, bank).
        if rom.len() + record.len() + STOP.len() > bank_end {
            if !stream.uses_dac() {
                return Err(Error::PlainWindow { tick: index });
            }
            if bank_end == ROM_LIMIT {
                return Err(Error::CartridgeCapacity { tick: index });
            }
            let last = rom.last_mut().expect("bank contains a DAC record");
            debug_assert_eq!(*last, 6);
            *last = 5;
            rom.push(u8::try_from(bank_end / BANK).expect("linear cartridge bank"));
            rom.resize(bank_end, 0);
            bank_end += BANK;
        }
        rom.extend(&record);
    }
    rom.extend(STOP);
    Ok(())
}
