// SPDX-License-Identifier: MPL-2.0
//! Build standalone cartridges with the pinned 0BSD runtimes.
//! See docs/specs/music/topsound-driver.md for the cartridge and bank layout.

use std::{borrow::Cow, fmt};

pub mod a2600;
pub mod a7800;
pub mod gb;
pub mod lynx;
mod mode1;
pub mod neogeo;
mod ngcd;
pub mod ngp;
pub mod package;
mod sms;
mod x32;

use crate::{
    Expansion, RenderProfile, Song, compiler,
    driver::{DriverStream, STOP, Tick},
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
    Region,
    Expansion,
    X32Boot,
    X32Capacity { required: usize, available: usize },
    Mode1Capacity { required: usize, available: usize },
    SmsCapacity { tick: usize, limit: usize },
    BankControl { tick: usize },
    CartridgeCapacity { tick: usize },
    NgcdDisc,
    NgcdRegion,
    NeoGeoContainer,
    NeoGeoProfile,
    NeoGeoM1Capacity { required: usize, available: usize },
    Capacity { required: usize, available: usize },
    A2600Capacity { field: usize },
    A7800PackageRequired,
    A7800Stream(a7800::Error),
    NgpRegion,
    NgpCapacity { bytes: usize },
    NgpPackage,
    LynxRegion,
    LynxCapacity { bytes: usize },
    LynxPackage,
    GbRegion,
    GbCapacity { field: usize },
    GbPackage,
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Compile(error) => error.fmt(out),
            Self::Expansion => out.write_str("use Mode 1 cartridge export for a Mega CD project"),
            Self::X32Boot => out.write_str("standalone 32X cartridges are blocked by U-0052. Export a 32X homebrew package instead"),
            Self::X32Capacity { required, available } => write!(
                out, "32X PWM player and data require {required} bytes of SDRAM. The adapter has {available} bytes"
            ),
            Self::Mode1Capacity { required, available } => write!(
                out, "Mega CD program and sample data require {required} bytes of PRG-RAM. The Mode 1 player can upload {available} bytes"
            ),
            Self::Region => out.write_str("PAL export is unavailable for this 8-bit board"),
            Self::SmsCapacity { tick, limit } => {
                write!(
                    out,
                    "tick {tick} exceeds the cartridge's {} KiB capacity",
                    limit / 1024
                )
            }
            Self::BankControl { tick } => {
                write!(
                    out,
                    "tick {tick} cannot accommodate a cartridge bank control record"
                )
            }
            Self::CartridgeCapacity { tick } => {
                write!(
                    out,
                    "tick {tick} exceeds the 4 MiB linear cartridge capacity"
                )
            }
            Self::NgcdDisc => out.write_str(
                "standalone Neo Geo CD disc export is blocked by U-0922. \
                 Export a Neo Geo CD homebrew package instead",
            ),
            Self::NgcdRegion => out.write_str(
                "Neo Geo CD has only the ngcd-v1 profile; --region is unsupported",
            ),
            Self::NeoGeoContainer => out.write_str(
                "Neo Geo cartridge .neo export uses top_content::neogeo::export_music_neo \
                 or `neogeo_pack music-neo` to encode the .neo container from rom::neogeo::build",
            ),
            Self::NeoGeoProfile => out.write_str(
                "Neo Geo cartridge export requires the neogeo-mvs-v1 or neogeo-aes-v1 profile",
            ),
            Self::NeoGeoM1Capacity {
                required,
                available,
            } => write!(
                out,
                "Neo Geo cartridge M1 stream requires {required} bytes. The 16 KiB banked space holds {available} bytes"
            ),
            Self::Capacity { required, available } => write!(
                out,
                "Neo Geo CD Z80 stream requires {required} bytes. The player has {available} bytes"
            ),
            Self::A2600Capacity { field } => write!(
                out,
                "field {field} exceeds the 32 KiB capacity of an Atari 2600 cartridge"
            ),
            Self::A7800PackageRequired => out.write_str(
                "Atari 7800 music links into a host program. Export with --package",
            ),
            Self::A7800Stream(error) => error.fmt(out),
            Self::NgpRegion => out.write_str(
                "Neo Geo Pocket has only the ngp-v1 profile; --region is unsupported",
            ),
            Self::NgpCapacity { bytes } => write!(
                out,
                "Neo Geo Pocket player and stream need {bytes} bytes of shared RAM. The image can use {} bytes",
                top_ngp::sound::EXPORT_RAM
            ),
            Self::NgpPackage => out.write_str(
                "Neo Geo Pocket export is a shared-RAM image, so there is no separate package",
            ),
            Self::LynxRegion => out.write_str(
                "Atari Lynx selects Lynx I / Lynx II via its render profile; --region is unsupported",
            ),
            Self::LynxCapacity { bytes } => write!(
                out,
                "Atari Lynx stream needs {bytes} bytes of DRAM. The player holds {} bytes",
                lynx::MAX_PAYLOAD
            ),
            Self::LynxPackage => out.write_str(
                "Atari Lynx export is a standalone .lnx cartridge, so there is no separate package",
            ),
            Self::GbRegion => out.write_str(
                "Game Boy export accepts only gb-dmg-v1 or gb-cgb-v1 profiles; --region ntsc|pal is unsupported",
            ),
            Self::GbCapacity { field } => write!(
                out,
                "field {field} exceeds the 512 KiB capacity of a Game Boy MBC1 cartridge"
            ),
            Self::GbPackage => out.write_str(
                "Game Boy export is a standalone cartridge, so there is no separate package",
            ),
        }
    }
}

impl std::error::Error for Error {}

/// Export a zero-based subsong with its original loop point. An explicit region recompiles the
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
    if song.target == crate::System::Ngcd {
        // Standalone disc boot remains gated on U-0922; only the
        // host-loaded package export is available.
        return Err(Error::NgcdDisc);
    }
    if song.target == crate::System::NeoGeo {
        return Err(Error::NeoGeoContainer);
    }
    if song.target == crate::System::A2600 {
        return a2600::export(song, subsong, region);
    }
    if song.target == crate::System::A7800 {
        return Err(Error::A7800PackageRequired);
    }
    if song.target == crate::System::Ngp {
        return ngp::export(song, subsong, region);
    }
    if song.target == crate::System::Lynx {
        return lynx::export(song, subsong, region);
    }
    if song.target == crate::System::Gb {
        return gb::export(song, subsong, region);
    }
    if song.target != crate::System::Md {
        return sms::export(song, subsong, region);
    }
    if song.expansion == Expansion::X32 {
        return Err(Error::X32Boot);
    }
    let song = song_in_region(song, region);
    let compiled =
        compiler::compile(&song, subsong, compiler::Options::default()).map_err(Error::Compile)?;
    let mut rom = shell(&song, compiled.driver.uses_dac());
    pack(&compiled.driver, &mut rom, 0)?;
    if song.expansion == Expansion::MegaCd {
        mode1::append(&mut rom, &compiled)?;
    }
    finish(&mut rom);
    Ok(rom)
}

fn song_in_region(song: &Song, region: Option<RenderProfile>) -> Cow<'_, Song> {
    let mut song = Cow::Borrowed(song);
    if let Some(profile) = region.filter(|&profile| profile != song.render_profile) {
        song.to_mut().render_profile = profile;
    }
    song
}

fn player(dac: bool) -> &'static [u8] {
    if dac { DAC } else { PLAIN }
}

fn shell(song: &Song, dac: bool) -> Vec<u8> {
    let player = player(dac);
    let mut rom = vec![0; BANK];
    let startup = if song.expansion == Expansion::MegaCd {
        mode1::SHELL
    } else {
        SHELL
    };
    rom[..startup.len()].copy_from_slice(startup);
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
    rom[0x1f0..0x1f2].copy_from_slice(if song.render_profile.is_pal() {
        b"E "
    } else {
        b"JU"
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

fn pack(stream: &DriverStream, rom: &mut Vec<u8>, host_reserve: usize) -> Result<(), Error> {
    let available = stream.slot_capacity().saturating_sub(host_reserve);
    let mut bank_end = 2 * BANK;
    let mut previous = None;
    let mut loop_offset = None;
    let mut record = Vec::new();
    for (index, tick) in stream.ticks().iter().enumerate() {
        let looping = index + 1 == stream.ticks().len() && stream.loop_tick().is_some();
        record.clear();
        tick.encode(&mut record);
        // Keep room for a stop count or an appended bank switch. The loop
        // control itself occupies up to four additional bytes on the last tick.
        let tail = if looping { 4 } else { STOP.len() };
        if rom.len() + record.len() + tail > bank_end {
            let Some(start) = previous else {
                return Err(Error::CartridgeCapacity { tick: index });
            };
            let next_bank = bank_end / BANK;
            if bank_end == ROM_LIMIT {
                return Err(Error::CartridgeCapacity { tick: index });
            }
            let bank = u8::try_from(next_bank).expect("linear cartridge bank");
            append_control(rom, stream, start, index - 1, &[5, bank], available)?;
            rom.resize(bank_end, 0);
            bank_end += BANK;
            if rom.len() + record.len() + tail > bank_end {
                return Err(Error::CartridgeCapacity { tick: index });
            }
        }
        let start = rom.len();
        if stream.loop_tick() == Some(index) {
            loop_offset = Some(start);
        }
        rom.extend(&record);
        if looping {
            let offset = loop_offset.ok_or(Error::BankControl { tick: index })?;
            let bank = u8::try_from(offset / BANK).expect("linear cartridge bank");
            let window = u16::try_from(offset % BANK).expect("bank offset") | 0x8000;
            let [lo, hi] = window.to_le_bytes();
            append_control(rom, stream, start, index, &[7, bank, lo, hi], available)?;
        }
        previous = Some(start);
    }
    if stream.loop_tick().is_none() {
        rom.extend(STOP);
    }
    Ok(())
}

fn append_control(
    data: &mut Vec<u8>,
    stream: &DriverStream,
    start: usize,
    index: usize,
    control: &[u8],
    available: usize,
) -> Result<(), Error> {
    match &stream.ticks()[index] {
        // Allow three ordinary slots for the plain control and the
        // additional bank-latch work before the next field.
        Tick::Plain(writes) if writes.len() + 3 > available => {
            return Err(Error::BankControl { tick: index });
        }
        Tick::Plain(writes) if !writes.is_empty() => {
            let count = u16::try_from(writes.len() + 1).expect("plain slot capacity");
            data[start..start + 2].copy_from_slice(&count.to_le_bytes());
        }
        Tick::Dac(_) | Tick::Plain(_) => {
            // The final DAC companion is reserved. Silent plain ticks already
            // have an idle slot with the same timing and no chip writes.
            if data.pop() != Some(6) {
                return Err(Error::BankControl { tick: index });
            }
        }
    }
    data.extend(control);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_32x_cartridge_export_is_blocked_by_u0052() {
        let mut song =
            crate::format::read_song(include_str!("../tests/fixtures/groove.topsong")).unwrap();
        song.expansion = Expansion::X32;
        let error = export(&song, 0, None).unwrap_err();
        assert!(
            matches!(error, Error::X32Boot),
            "expected the U-0052 standalone-boot block, got {error}"
        );
        assert!(
            error.to_string().contains("U-0052"),
            "diagnostic must name the unknown: {error}"
        );
    }
}
