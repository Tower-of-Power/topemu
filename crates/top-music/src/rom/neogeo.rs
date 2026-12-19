// SPDX-License-Identifier: MPL-2.0
//! Neo Geo AES / MVS cartridge region builder and 0BSD homebrew package.
//!
//! Pairs the clean-room 68000 P program and Z80 M1 player
//! (`firmware/neogeo-sound/{cart,player}.s`, assembled with the pinned
//! ngdevkit toolchain) with the compiled YM2610 strobe stream, V-A (ADPCM-A)
//! and optional V-B (ADPCM-B) sample ROMs, and minimal S and C tile regions.
//!
//! M1 layout (NEO-ZMC 16 KiB banked window 3 at `$8000..$BFFF`, port `$0B`):
//! - Bank 0 (`$0000..$3FFF`): Z80 player (`$0000..$03FF`), 0BSD notice (`$0400..`),
//!   initial stream header at `$0100..$0103` (`u16 LE ptr`, `u8 bank`).
//! - Banks 1..=15 (`$4000..$3FFFF`): field records, each kept wholly inside one
//!   16 KiB bank so playback never crosses a bank boundary mid-field. Each field
//!   record is `u16 LE count`, `count` `(port, value)` pairs for ports `$04..$07`,
//!   `u16 LE next_ptr` (`$8000..$BFFF`), and `u8 next_bank` (`1..=15`). One-shot
//!   songs end in a 2-byte `$FFFF` stop record.
//!
//! P layout (128 KiB, big-endian 16-bit guest word order):
//! - `$0000..`: 68000 vectors, `NEO-GEO\0` header, patched 16-bit NGH at `$0108`,
//!   patched 16-byte ASCII title at `$0140`, `$0182` pointing to `$00010000`,
//!   and the VBlank-driven player shell.
//! - `$10000..$1007A`: 122-byte zero-filled hole for the BIOS-supplied block
//!   (U-2449; never stored in this repository, filled at run time by harnesses
//!   such as `tools/neogeo_oracle.py`).
//! - All unused P and M1 bytes are filled with `$FF`.
//!
//! Container encoding to `.neo` lives in `top-content::neogeo` so it reuses
//! `Exporter` and `NeoFile::encode` without duplicating `.neo` header logic.

use std::borrow::Cow;

use top_sound_rig::neogeo::{NeoGeoWrite, OpnbBank};

use crate::{RenderProfile, Song, System, compiler};

use super::{Error, package::Files};

#[path = "neogeo_runtime.rs"]
mod runtime;

use runtime::{CART_PROGRAM, Z80_PLAYER};

const CART_SOURCE: &[u8] = include_bytes!("../../../../firmware/neogeo-sound/cart.s");
const PLAYER_SOURCE: &[u8] = include_bytes!("../../../../firmware/neogeo-sound/player.s");
const NOTICE: &[u8] = include_bytes!("../../../../firmware/neogeo-sound/LICENSE");
const README: &str = include_str!("../../../../firmware/neogeo-sound/README.md");

/// Normalized P ROM length in bytes (128 KiB, multiple of 2).
pub const P_LEN: usize = 128 * 1024;
/// Offset of the 122-byte zero-filled hole referenced by P `$0182` (U-2449).
pub const SECBLOCK_OFFSET: usize = 0x1_0000;
/// Length of the zero-filled BIOS security block hole (61 words).
pub const SECBLOCK_LEN: usize = 122;
/// Normalized S (fix-layer) ROM length in bytes (32 KiB, 1024 tiles).
pub const S_LEN: usize = 32 * 1024;
/// Normalized C (sprite) ROM length in bytes (128 KiB, 1024 tiles).
pub const C_LEN: usize = 128 * 1024;
/// Default NGH number (`0x0966`, 16-bit valid BCD, unused by commercial sets).
pub const DEFAULT_NGH: u32 = 0x0966;
/// Default release year stored in `.neo` display metadata.
pub const DEFAULT_YEAR: u32 = 2026;
/// Default display name when `ext.metadata.title` is absent.
pub const DEFAULT_NAME: &str = "TOPSOUND NEOGEO";
/// Default display manufacturer when `ext.metadata.author` is absent.
pub const DEFAULT_MANUFACTURER: &str = "TOPSOUND";

const P_NGH_OFFSET: usize = 0x0108;
const P_TITLE_OFFSET: usize = 0x0140;
const P_TITLE_LEN: usize = 16;

const M1_HEADER_OFFSET: usize = 0x0100;
const M1_NOTICE_OFFSET: usize = 0x0400;
const M1_BANK_SIZE: usize = 0x4000;
const M1_WINDOW_BASE: u16 = 0x8000;
const M1_FIRST_BANK: usize = 1;
const M1_MAX_BANK: usize = 15;
const M1_MIN_LEN: usize = 64 * 1024;
const M1_MAX_LEN: usize = 256 * 1024;
const STOP_COUNT: u16 = u16::MAX;

const _: () = {
    assert!(CART_PROGRAM.len() <= SECBLOCK_OFFSET);
    assert!(Z80_PLAYER.len() <= M1_NOTICE_OFFSET);
    assert!(M1_NOTICE_OFFSET + NOTICE.len() <= M1_BANK_SIZE);
};

/// Normalized Neo Geo cartridge regions and `.neo` display metadata produced
/// by [`build`].
///
/// Pass this to `top-content::neogeo::export_music_cartridge` (which wraps it
/// in a checked `Cartridge` and calls `Exporter::export` / `NeoFile::encode`)
/// to obtain a `.neo` file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NeoGeoCartridge {
    /// 16-bit NGH id stored in both the 68000 P header and `.neo` metadata.
    pub ngh: u32,
    /// Release year display metadata.
    pub year: u32,
    /// Display name (ASCII).
    pub name: String,
    /// Display manufacturer (ASCII).
    pub manufacturer: String,
    /// 68000 P ROM in normalized big-endian 16-bit guest word order (128 KiB).
    pub p: Vec<u8>,
    /// Fix-layer S ROM (32 KiB).
    pub s: Vec<u8>,
    /// Z80 M1 ROM (64, 128 or 256 KiB).
    pub m1: Vec<u8>,
    /// ADPCM-A sample ROM V1 (non-empty multiple of 256 bytes).
    pub va: Vec<u8>,
    /// Optional separate ADPCM-B sample ROM V2 (`None` when no ADPCM-B samples
    /// are referenced, so `.neo` writes V2 size 0).
    pub vb: Option<Vec<u8>>,
    /// Sprite C ROM in cartridge tile order (128 KiB).
    pub c: Vec<u8>,
}

/// The assembled 68000 P ROM program embedded in this crate (for source
/// verification tests against `firmware/neogeo-sound/build-runtime.sh`).
#[must_use]
pub const fn cart_program() -> &'static [u8] {
    &CART_PROGRAM
}

/// The assembled Z80 M1 ROM player embedded in this crate (for source
/// verification tests against `firmware/neogeo-sound/build-runtime.sh`).
#[must_use]
pub const fn z80_player() -> &'static [u8] {
    &Z80_PLAYER
}

fn port(write: NeoGeoWrite) -> [u8; 2] {
    match write {
        NeoGeoWrite::OpnbAddress {
            bank: OpnbBank::A,
            reg,
        } => [0x04, reg],
        NeoGeoWrite::OpnbAddress {
            bank: OpnbBank::B,
            reg,
        } => [0x06, reg],
        NeoGeoWrite::OpnbData {
            bank: OpnbBank::A,
            value,
        } => [0x05, value],
        NeoGeoWrite::OpnbData {
            bank: OpnbBank::B,
            value,
        } => [0x07, value],
        NeoGeoWrite::SoundReset => unreachable!("compiler::neogeo never emits SoundReset"),
    }
}

fn ext_str<'a>(song: &'a Song, table: &str, key: &str) -> Option<&'a str> {
    song.ext
        .get(table)
        .and_then(|section| section.get(key))
        .and_then(toml::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn ext_u32(song: &Song, table: &str, key: &str) -> Option<u32> {
    song.ext
        .get(table)
        .and_then(|section| section.get(key))
        .and_then(toml::Value::as_integer)
        .and_then(|value| u32::try_from(value).ok())
}

fn header_title(name: &str) -> [u8; P_TITLE_LEN] {
    let mut bytes = [b' '; P_TITLE_LEN];
    for (slot, ch) in bytes.iter_mut().zip(name.chars()) {
        *slot = match ch.to_ascii_uppercase() {
            c @ ('A'..='Z' | '0'..='9' | ' ' | '-') => u8::try_from(c).expect("ASCII"),
            _ => b'?',
        };
    }
    bytes
}

fn build_p(ngh: u16, name: &str) -> Vec<u8> {
    let mut p = vec![0xffu8; P_LEN];
    p[..CART_PROGRAM.len()].copy_from_slice(&CART_PROGRAM);
    p[P_NGH_OFFSET..P_NGH_OFFSET + 2].copy_from_slice(&ngh.to_be_bytes());
    let title = header_title(name);
    p[P_TITLE_OFFSET..P_TITLE_OFFSET + P_TITLE_LEN].copy_from_slice(&title);
    p[SECBLOCK_OFFSET..SECBLOCK_OFFSET + SECBLOCK_LEN].fill(0);
    p
}

fn build_s() -> Vec<u8> {
    let mut s = vec![0u8; S_LEN];
    // Tile 0 blank, tile 1 solid colour 1 (every nibble 1).
    s[32..64].fill(0x11);
    s
}

fn build_m1(fields: &[Vec<NeoGeoWrite>], loop_field: Option<usize>) -> Result<Vec<u8>, Error> {
    let mut places: Vec<(usize, usize)> = Vec::with_capacity(fields.len());
    let mut bank = M1_FIRST_BANK;
    let mut offset = 0usize;
    let mut total_stream = 0usize;
    let available = (M1_MAX_BANK - M1_FIRST_BANK + 1) * M1_BANK_SIZE;

    for field in fields {
        let record_len = 5 + field.len() * 2;
        total_stream += record_len;
        if record_len > M1_BANK_SIZE {
            return Err(Error::NeoGeoM1Capacity {
                required: total_stream,
                available,
            });
        }
        if offset + record_len > M1_BANK_SIZE {
            bank += 1;
            offset = 0;
        }
        if bank > M1_MAX_BANK {
            return Err(Error::NeoGeoM1Capacity {
                required: total_stream,
                available,
            });
        }
        places.push((bank, offset));
        offset += record_len;
    }

    let stop_place = if loop_field.is_none() {
        total_stream += 2;
        if offset + 2 > M1_BANK_SIZE {
            bank += 1;
            offset = 0;
        }
        if bank > M1_MAX_BANK {
            return Err(Error::NeoGeoM1Capacity {
                required: total_stream,
                available,
            });
        }
        let at = (bank, offset);
        offset += 2;
        Some(at)
    } else {
        None
    };

    let used_bytes = bank * M1_BANK_SIZE + offset;
    let m1_len = used_bytes
        .max(M1_MIN_LEN)
        .next_power_of_two()
        .min(M1_MAX_LEN);
    let mut m1 = vec![0xffu8; m1_len];
    m1[..Z80_PLAYER.len()].copy_from_slice(&Z80_PLAYER);
    m1[M1_NOTICE_OFFSET..M1_NOTICE_OFFSET + NOTICE.len()].copy_from_slice(NOTICE);

    let (first_bank, first_offset) = places
        .first()
        .copied()
        .or(stop_place)
        .unwrap_or((M1_FIRST_BANK, 0));
    let first_ptr = M1_WINDOW_BASE + u16::try_from(first_offset).expect("bank offset");
    m1[M1_HEADER_OFFSET..M1_HEADER_OFFSET + 2].copy_from_slice(&first_ptr.to_le_bytes());
    m1[M1_HEADER_OFFSET + 2] = u8::try_from(first_bank).expect("M1 bank");

    debug_assert!(loop_field.is_none_or(|target| target < places.len()));
    for (index, field) in fields.iter().enumerate() {
        let (b, off) = places[index];
        let base = b * M1_BANK_SIZE + off;
        let count = u16::try_from(field.len()).map_err(|_| Error::NeoGeoM1Capacity {
            required: total_stream,
            available,
        })?;
        m1[base..base + 2].copy_from_slice(&count.to_le_bytes());
        for (slot, &write) in field.iter().enumerate() {
            let pair = port(write);
            let at = base + 2 + slot * 2;
            m1[at..at + 2].copy_from_slice(&pair);
        }
        let (next_bank, next_off) = places
            .get(index + 1)
            .copied()
            .or_else(|| loop_field.map(|target| places[target]))
            .or(stop_place)
            .expect("next record or stop");
        let next_ptr = M1_WINDOW_BASE + u16::try_from(next_off).expect("bank offset");
        let trailer = base + 2 + field.len() * 2;
        m1[trailer..trailer + 2].copy_from_slice(&next_ptr.to_le_bytes());
        m1[trailer + 2] = u8::try_from(next_bank).expect("M1 bank");
    }

    if let Some((stop_bank, stop_off)) = stop_place {
        let base = stop_bank * M1_BANK_SIZE + stop_off;
        m1[base..base + 2].copy_from_slice(&STOP_COUNT.to_le_bytes());
    }

    Ok(m1)
}

/// Compile one Neo Geo cartridge subsong and build its six normalized regions.
///
/// Pass `region` as `None` to keep the song's `RenderProfile`, or as
/// `Some(RenderProfile::NeoGeoMvs | RenderProfile::NeoGeoAes)` to recompile
/// for that cartridge board profile. Any other explicit region returns
/// [`Error::NeoGeoProfile`].
///
/// # Errors
/// Returns compiler diagnostics, profile mismatch, or M1 capacity errors.
pub fn build(
    song: &Song,
    subsong: usize,
    region: Option<RenderProfile>,
    options: compiler::Options,
) -> Result<NeoGeoCartridge, Error> {
    if song.target != System::NeoGeo {
        return Err(Error::Compile(compiler::Error::Target));
    }
    let mut song = Cow::Borrowed(song);
    if let Some(profile) = region {
        if !profile.is_neogeo() {
            return Err(Error::NeoGeoProfile);
        }
        if profile != song.render_profile {
            song.to_mut().render_profile = profile;
        }
    }
    let compiled = compiler::neogeo::compile(&song, subsong, options).map_err(Error::Compile)?;

    let name = ext_str(&song, "metadata", "title")
        .unwrap_or(DEFAULT_NAME)
        .to_owned();
    let manufacturer = ext_str(&song, "metadata", "author")
        .unwrap_or(DEFAULT_MANUFACTURER)
        .to_owned();
    let ngh = ext_u32(&song, "neogeo", "ngh")
        .filter(|&id| (1..=0xffff).contains(&id))
        .unwrap_or(DEFAULT_NGH);
    let year = ext_u32(&song, "neogeo", "year")
        .filter(|&y| y <= 9999)
        .unwrap_or(DEFAULT_YEAR);

    let p = build_p(u16::try_from(ngh).unwrap_or(0x0966), &name);
    let s = build_s();
    let m1 = build_m1(&compiled.fields, compiled.loop_field)?;
    let va = if compiled.va.is_empty() {
        vec![0u8; crate::adpcm_a::PAGE_SIZE]
    } else {
        compiled.va
    };
    let vb = (!compiled.vb.is_empty()).then_some(compiled.vb);
    let c = vec![0u8; C_LEN];

    Ok(NeoGeoCartridge {
        ngh,
        year,
        name,
        manufacturer,
        p,
        s,
        m1,
        va,
        vb,
        c,
    })
}

/// Build the Neo Geo cartridge homebrew region package for one subsong
/// (`P.bin`, `S.bin`, `M1.bin`, `VA.bin`, optional `VB.bin`, `C.bin`, plus
/// the 0BSD assembly sources and license).
///
/// # Errors
/// Propagates [`build`] errors.
pub(super) fn files(
    song: &Song,
    subsong: usize,
    region: Option<RenderProfile>,
    options: compiler::Options,
) -> Result<Files, Error> {
    let cart = build(song, subsong, region, options)?;
    let profile = region.unwrap_or(song.render_profile);
    let readme = format!(
        "{README}\nThis song was compiled for {} with a host reserve of {} strobes per field.\n",
        profile.as_str(),
        options.host_reserve
    );
    let mut out: Files = vec![
        ("P.bin", cart.p.into()),
        ("S.bin", cart.s.into()),
        ("M1.bin", cart.m1.into()),
        ("VA.bin", cart.va.into()),
    ];
    if let Some(vb) = cart.vb {
        out.push(("VB.bin", vb.into()));
    }
    out.extend([
        ("C.bin", cart.c.into()),
        ("cart.s", CART_SOURCE.into()),
        ("player.s", PLAYER_SOURCE.into()),
        ("README.md", readme.into_bytes().into()),
        ("LICENSE", NOTICE.into()),
    ]);
    Ok(out)
}

/// Decode the first `count` fields from a built M1 ROM image: the reference
/// stream reader matching `firmware/neogeo-sound/player.s`.
///
/// # Panics
/// Panics if `m1` has a malformed header, out-of-range bank/pointer, or
/// unknown port byte.
#[must_use]
pub fn read_fields(m1: &[u8], count: usize) -> Vec<Vec<NeoGeoWrite>> {
    let mut ptr = u16::from_le_bytes([m1[M1_HEADER_OFFSET], m1[M1_HEADER_OFFSET + 1]]);
    let mut bank = usize::from(m1[M1_HEADER_OFFSET + 2]);
    let mut fields = Vec::with_capacity(count);
    let mut stopped = false;
    while fields.len() < count {
        if stopped {
            fields.push(Vec::new());
            continue;
        }
        let off = usize::from(ptr.checked_sub(M1_WINDOW_BASE).expect("window address"));
        let base = bank * M1_BANK_SIZE + off;
        let strobes = u16::from_le_bytes([m1[base], m1[base + 1]]);
        if strobes == STOP_COUNT {
            stopped = true;
            fields.push(Vec::new());
            continue;
        }
        let n = usize::from(strobes);
        let mut writes = Vec::with_capacity(n);
        for slot in 0..n {
            let at = base + 2 + slot * 2;
            let write = match m1[at] {
                0x04 => NeoGeoWrite::OpnbAddress {
                    bank: OpnbBank::A,
                    reg: m1[at + 1],
                },
                0x05 => NeoGeoWrite::OpnbData {
                    bank: OpnbBank::A,
                    value: m1[at + 1],
                },
                0x06 => NeoGeoWrite::OpnbAddress {
                    bank: OpnbBank::B,
                    reg: m1[at + 1],
                },
                0x07 => NeoGeoWrite::OpnbData {
                    bank: OpnbBank::B,
                    value: m1[at + 1],
                },
                port => panic!("unexpected YM2610 port {port:#04x}"),
            };
            writes.push(write);
        }
        let trailer = base + 2 + n * 2;
        ptr = u16::from_le_bytes([m1[trailer], m1[trailer + 1]]);
        bank = usize::from(m1[trailer + 2]);
        fields.push(writes);
    }
    fields
}
