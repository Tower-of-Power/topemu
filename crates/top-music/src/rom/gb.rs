// SPDX-License-Identifier: MPL-2.0
//! Standalone Game Boy / Game Boy Color `.gb` cartridge exporter.
//!
//! # Cartridge layout
//!
//! | Range | Contents |
//! |---|---|
//! | `$0040` | VBlank ISR (`reti`) |
//! | `$0100..$0104` | Entry point (`nop; jp $0150`) |
//! | `$0104..$0134` | Zeroed 48-byte homebrew logo region (no vendor logo bytes) |
//! | `$0134..$0143` | 15-byte ASCII uppercase title (zero-padded) |
//! | `$0143` | CGB compatibility flag (`$80` for `gb-cgb-v1`, `$00` for `gb-dmg-v1`) |
//! | `$0147..$0149` | Cartridge type (`$00` ROM-only or `$01` MBC1), ROM size (`$00..$04`), RAM `$00` |
//! | `$014D` | Standard header complement checksum (`$0134..=$014C`) |
//! | `$014E..$0150` | Standard 16-bit big-endian global ROM checksum |
//! | `$0150..$019D` | 0BSD SM83 VBlank-paced player (`gb_player.rs`) |
//! | `$0200..` | Embedded 0BSD license notice |
//! | Bank `1..=31` (`$4000..$7FFF`) | Packed APU register stream |
//!
//! Stream records start at Bank 1, `$4000`. A single-bank stream fits in a
//! 32 KiB ROM-only cartridge (`$00`); larger streams automatically scale to
//! 64–512 KiB MBC1 (`$01`, up to 31 switchable banks, staying below MBC1's
//! bank `$20` remapping quirk).

use std::borrow::Cow;

use crate::{
    RenderProfile, Song,
    compiler::{
        self,
        gb::{CompiledGb, GbWrite, MAX_WRITES},
    },
};

use super::Error;

#[path = "gb_player.rs"]
mod player;

use player::{ENTRY_POINT, NOTICE, PLAYER, VBLANK_IRQ};

/// Size of one Game Boy ROM bank (16 KiB).
pub const BANK: usize = 0x4000;
/// Switchable ROMX base address (`$4000`).
pub const WINDOW: usize = 0x4000;
/// Maximum number of switchable stream banks (`1..=31`, total 32 banks = 512 KiB).
pub const MAX_DATA_BANKS: usize = 31;
/// Jump record opcode: `$FE`, target bank (`1..=31`), target address low, high.
pub const JUMP: u8 = 0xFE;
/// Stop record opcode: `$FF`.
pub const STOP: u8 = 0xFF;
/// Maximum idle VBlank fields in one byte (`0x80 | 0x7D = 0xFD`).
pub const IDLE_MAX: usize = 0x7D;
/// Bytes reserved at the end of every stream bank for a `JUMP` record.
const RESERVE: usize = 4;
const PLAYER_ORIGIN: usize = 0x0150;
const NOTICE_ORIGIN: usize = 0x0200;

const _: () = {
    assert!(PLAYER_ORIGIN + PLAYER.len() <= NOTICE_ORIGIN);
    assert!(NOTICE_ORIGIN + NOTICE.len() <= BANK);
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Place {
    /// Switchable ROMX bank number (`1..=31`).
    bank: u8,
    /// Offset within the bank (`0..BANK`).
    offset: usize,
}

/// Export a zero-based Game Boy subsong as a standalone `.gb` cartridge image.
///
/// # Errors
/// Returns a profile error, compiler diagnostics, or a capacity error if the
/// stream exceeds 31 switchable banks (512 KiB total ROM).
pub(super) fn export(
    song: &Song,
    subsong: usize,
    region: Option<RenderProfile>,
) -> Result<Vec<u8>, Error> {
    let mut song = Cow::Borrowed(song);
    if let Some(profile) = region {
        if !profile.is_gb() {
            return Err(Error::GbRegion);
        }
        if profile != song.render_profile {
            song.to_mut().render_profile = profile;
        }
    }
    let compiled = compiler::gb::compile(&song, subsong, compiler::Options::default())
        .map_err(Error::Compile)?;
    image(&song, &compiled)
}

/// Standard Game Boy header complement checksum over `$0134..=$014C`.
///
/// # Panics
/// Panics if `rom` is shorter than `0x014D` bytes.
#[must_use]
pub fn header_checksum(rom: &[u8]) -> u8 {
    rom[0x0134..=0x014C]
        .iter()
        .fold(0u8, |acc, &byte| acc.wrapping_sub(byte).wrapping_sub(1))
}

/// Standard Game Boy 16-bit big-endian global checksum over every byte except `$014E..$0150`.
///
/// # Panics
/// Panics if `rom` is shorter than `0x0150` bytes.
#[must_use]
pub fn global_checksum(rom: &[u8]) -> u16 {
    rom[..0x014E]
        .iter()
        .chain(&rom[0x0150..])
        .fold(0u16, |sum, &byte| sum.wrapping_add(u16::from(byte)))
}

/// Decode the writes of every VBlank field stored in a `.gb` cartridge image.
///
/// # Errors
/// Returns a message when the header, checksums, player or stream are malformed.
pub fn read_fields(rom: &[u8]) -> Result<Vec<Vec<GbWrite>>, &'static str> {
    read_stream(rom).map(|(fields, _)| fields)
}

/// Decode the writes and optional loop field stored in a `.gb` cartridge image.
///
/// # Errors
/// Returns a message when the header, checksums, player or stream are malformed.
///
/// # Panics
/// Panics if the bank or ROMX address counters exceed their integer ranges.
pub fn read_stream(rom: &[u8]) -> Result<(Vec<Vec<GbWrite>>, Option<usize>), &'static str> {
    validate_rom_shell(rom)?;
    let total_banks = rom.len() / BANK;
    let mut fields = Vec::new();
    let mut record_starts: Vec<((u8, u16), usize)> = Vec::new();
    let mut bank: usize = 1;
    let mut offset: usize = 0;

    loop {
        if bank == 0 || bank >= total_banks || offset >= BANK {
            return Err("Game Boy music stream pointer out of bounds");
        }
        let slice = &rom[bank * BANK..(bank + 1) * BANK];
        let op = slice[offset];
        let addr = u16::try_from(WINDOW + offset).expect("ROMX address");
        let bank_byte = u8::try_from(bank).expect("bank fits u8");
        offset += 1;

        if op == STOP {
            return Ok((fields, None));
        }
        if op == JUMP {
            if BANK - offset < 3 {
                return Err("truncated Game Boy jump record");
            }
            let target_bank = slice[offset];
            let target_addr = u16::from_le_bytes([slice[offset + 1], slice[offset + 2]]);
            if let Some(&(_, loop_field)) = record_starts
                .iter()
                .find(|&&(place, _)| place == (target_bank, target_addr))
            {
                return Ok((fields, Some(loop_field)));
            }
            if usize::from(target_bank) == bank + 1 && usize::from(target_addr) == WINDOW {
                bank = usize::from(target_bank);
                offset = 0;
                continue;
            }
            return Err("Game Boy jump target is not a valid bank switch or loop start");
        }
        record_starts.push(((bank_byte, addr), fields.len()));
        if op & 0x80 != 0 {
            let count = usize::from(op & 0x7F);
            if count == 0 || count > IDLE_MAX {
                return Err("Game Boy idle count out of range");
            }
            fields.extend((0..count).map(|_| Vec::new()));
            continue;
        }
        let count = usize::from(op);
        if count == 0 || count > MAX_WRITES {
            return Err("Game Boy write count out of range");
        }
        if BANK - offset < count * 2 {
            return Err("truncated Game Boy write record");
        }
        let mut writes = Vec::with_capacity(count);
        for _ in 0..count {
            let reg = slice[offset];
            let value = slice[offset + 1];
            offset += 2;
            if !(0x10..=0x3F).contains(&reg) {
                return Err("Game Boy write register outside $FF10..=$FF3F");
            }
            writes.push(GbWrite { reg, value });
        }
        fields.push(writes);
    }
}

fn validate_rom_shell(rom: &[u8]) -> Result<(), &'static str> {
    if rom.len() < 2 * BANK
        || rom.len() > (MAX_DATA_BANKS + 1) * BANK
        || rom.len() % BANK != 0
        || !(rom.len() / BANK).is_power_of_two()
    {
        return Err("invalid Game Boy cartridge size");
    }
    if rom[0x0040] != VBLANK_IRQ || rom[0x0100..0x0104] != ENTRY_POINT {
        return Err("missing Game Boy player vectors");
    }
    if rom[PLAYER_ORIGIN..PLAYER_ORIGIN + PLAYER.len()] != PLAYER {
        return Err("Game Boy player code does not match");
    }
    if rom[NOTICE_ORIGIN..NOTICE_ORIGIN + NOTICE.len()] != *NOTICE {
        return Err("Game Boy notice does not match");
    }
    if rom[0x014D] != header_checksum(rom) {
        return Err("Game Boy header checksum mismatch");
    }
    let stored_global = u16::from_be_bytes([rom[0x014E], rom[0x014F]]);
    if stored_global != global_checksum(rom) {
        return Err("Game Boy global checksum mismatch");
    }
    Ok(())
}

fn records(compiled: &CompiledGb) -> Vec<(usize, Vec<u8>)> {
    let fields = &compiled.fields;
    let mut out = Vec::new();
    let mut at = 0;
    while at < fields.len() {
        if fields[at].is_empty() {
            let mut end = at + 1;
            while end < fields.len()
                && end - at < IDLE_MAX
                && fields[end].is_empty()
                && compiled.loop_field != Some(end)
            {
                end += 1;
            }
            let count = u8::try_from(end - at).expect("idle count fits seven bits");
            out.push((at, vec![0x80 | count]));
            at = end;
        } else {
            let writes = &fields[at];
            let mut bytes = vec![u8::try_from(writes.len()).expect("writes fit count byte")];
            for write in writes {
                bytes.extend([write.reg, write.value]);
            }
            out.push((at, bytes));
            at += 1;
        }
    }
    out
}

fn pack_banks(compiled: &CompiledGb) -> Result<Vec<Vec<u8>>, Error> {
    let mut banks = vec![vec![0u8; BANK]];
    let mut bank_idx: usize = 0;
    let mut cursor: usize = 0;
    let mut places: Vec<(usize, Place)> = Vec::new();

    for (field, bytes) in records(compiled) {
        if cursor + bytes.len() + RESERVE > BANK {
            let next_idx = bank_idx + 1;
            if next_idx == MAX_DATA_BANKS {
                return Err(Error::GbCapacity { field });
            }
            let next_bank = u8::try_from(next_idx + 1).expect("bank number fits u8");
            let [lo, hi] = u16::try_from(WINDOW)
                .expect("window fits u16")
                .to_le_bytes();
            banks[bank_idx][cursor..cursor + RESERVE].copy_from_slice(&[JUMP, next_bank, lo, hi]);
            banks.push(vec![0u8; BANK]);
            bank_idx = next_idx;
            cursor = 0;
        }
        let bank_num = u8::try_from(bank_idx + 1).expect("bank number fits u8");
        banks[bank_idx][cursor..cursor + bytes.len()].copy_from_slice(&bytes);
        places.push((
            field,
            Place {
                bank: bank_num,
                offset: cursor,
            },
        ));
        cursor += bytes.len();
    }

    match compiled.loop_field {
        Some(field) => {
            let target = places
                .iter()
                .find(|(first, _)| *first == field)
                .map(|&(_, place)| place)
                .expect("a loop starts a record");
            let addr = u16::try_from(WINDOW + target.offset).expect("ROMX address");
            let [lo, hi] = addr.to_le_bytes();
            banks[bank_idx][cursor..cursor + RESERVE].copy_from_slice(&[JUMP, target.bank, lo, hi]);
        }
        None => {
            banks[bank_idx][cursor] = STOP;
        }
    }
    Ok(banks)
}

const fn rom_geometry(data_banks: usize) -> (usize, u8, u8) {
    match data_banks {
        0..=1 => (2, 0x00, 0x00),   // 32 KiB ROM-only
        2..=3 => (4, 0x01, 0x01),   // 64 KiB MBC1
        4..=7 => (8, 0x01, 0x02),   // 128 KiB MBC1
        8..=15 => (16, 0x01, 0x03), // 256 KiB MBC1
        _ => (32, 0x01, 0x04),      // 512 KiB MBC1
    }
}

fn image(song: &Song, compiled: &CompiledGb) -> Result<Vec<u8>, Error> {
    let data_banks = pack_banks(compiled)?;
    let (total_banks, cart_type, rom_size_code) = rom_geometry(data_banks.len());
    let mut rom = vec![0u8; total_banks * BANK];

    // Bank 0: VBlank vector, header, player, and 0BSD notice.
    rom[0x0040] = VBLANK_IRQ;
    rom[0x0100..0x0104].copy_from_slice(&ENTRY_POINT);
    let title = gb_title(song);
    rom[0x0134..0x0143].copy_from_slice(&title);
    rom[0x0143] = if compiled.profile == RenderProfile::GbCgb {
        0x80
    } else {
        0x00
    };
    rom[0x0144..0x0146].copy_from_slice(b"00");
    rom[0x0146] = 0x00;
    rom[0x0147] = cart_type;
    rom[0x0148] = rom_size_code;
    rom[0x0149] = 0x00;
    rom[0x014A] = 0x01;
    rom[0x014B] = 0x33;
    rom[0x014C] = 0x00;
    rom[PLAYER_ORIGIN..PLAYER_ORIGIN + PLAYER.len()].copy_from_slice(&PLAYER);
    rom[NOTICE_ORIGIN..NOTICE_ORIGIN + NOTICE.len()].copy_from_slice(NOTICE);

    // Banks 1..: packed stream.
    for (index, bank) in data_banks.into_iter().enumerate() {
        let start = (index + 1) * BANK;
        rom[start..start + BANK].copy_from_slice(&bank);
    }

    // Standard Game Boy header complement checksum ($014D) and global checksum ($014E..$0150).
    rom[0x014D] = header_checksum(&rom);
    let global = global_checksum(&rom);
    rom[0x014E..0x0150].copy_from_slice(&global.to_be_bytes());
    Ok(rom)
}

fn gb_title(song: &Song) -> [u8; 15] {
    let mut bytes = [0u8; 15];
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
