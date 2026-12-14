// SPDX-License-Identifier: MPL-2.0
//! YM2612 FM patch import and export for the `.tfi`, `.vgi`, `.eif` and
//! `.y12` binary formats.
//!
//! # Operator order
//!
//! [`FmInstrument::operators`] is in musical order `[OP1, OP2, OP3, OP4]`.
//! All four binary formats store their four operators in YM2612 hardware
//! register slot order `S1, S3, S2, S4` (`$x0, $x4, $x8, $xC`), which maps
//! to musical indices [`SLOT_ORDER`] = `[0, 2, 1, 3]`. In particular the
//! second operator in a file is OP3 and the third is OP2; confusing the
//! two silently swaps modulator and carrier slots.
//!
//! # Layouts
//!
//! ## `.tfi` — TFM Music Maker (42 bytes)
//!
//! Byte 0 `algorithm`, byte 1 `feedback`, then four 10-byte operator
//! blocks in slot order:
//!
//! | offset | field |
//! |--------|-------|
//! | +0 | `multiplier` (0..=15) |
//! | +1 | linear `detune` (0..=6; see below) |
//! | +2 | `tl` (0..=127) |
//! | +3 | `rate_scale` (0..=3) |
//! | +4 | `attack` (0..=31) |
//! | +5 | `decay` (0..=31) |
//! | +6 | `sustain_rate` (0..=31) |
//! | +7 | `release` (0..=15) |
//! | +8 | `sustain_level` (0..=15) |
//! | +9 | `ssg_eg` (0..=15) |
//!
//! ## `.vgi` — VGM Music Maker (43 bytes)
//!
//! Byte 0 `algorithm`, byte 1 `feedback`, byte 2 `(ams << 4) | fms`
//! (unused bits `0xC8` must be zero), then four 10-byte operator blocks
//! in slot order identical to `.tfi` except `+5` is
//! `(am << 7) | decay` (unused bits `0x60` must be zero).
//!
//! ## `.eif` — Echo Instrument Format (29 bytes)
//!
//! Byte 0 is the `$B0` register value `(feedback << 3) | algorithm`
//! (unused bits `0xC0` must be zero), followed by seven parameter
//! groups of four bytes, one per register offset `$30`, `$40`, `$50`,
//! `$60`, `$70`, `$80`, `$90`, each group in slot order:
//!
//! | bytes | register | decoding |
//! |-------|----------|----------|
//! | 1..5 | `$30` | `(detune << 4) \| multiplier`, bit 7 zero |
//! | 5..9 | `$40` | `tl`, bit 7 zero |
//! | 9..13 | `$50` | `(rate_scale << 6) \| attack`, bit 5 zero |
//! | 13..17 | `$60` | `(am << 7) \| decay`, bits `0x60` zero |
//! | 17..21 | `$70` | `sustain_rate`, bits `0xE0` zero |
//! | 21..25 | `$80` | `(sustain_level << 4) \| release` |
//! | 25..29 | `$90` | `ssg_eg`, bits `0xF0` zero |
//!
//! ## `.y12` — Gens `KMod` YM2612 dump (128 bytes)
//!
//! Bytes 0..64: four 16-byte operator blocks in slot order. The first
//! seven bytes decode exactly like the corresponding `.eif` registers
//! (`$30`, `$40`, `$50`, `$60`, `$70`, `$80`, `$90`); bytes +7..+16 are
//! reserved padding (written as zero, ignored on import). Bytes 64 and
//! 65 are `algorithm` and `feedback`; bytes 66..80 are reserved
//! padding (written as zero, ignored on import). Bytes 80..128 hold
//! three 16-byte NUL-padded ASCII metadata slots: name (80..96),
//! dumper (96..112) and game (112..128).
//!
//! # Detune conversion
//!
//! `.tfi` and `.vgi` store a linear detune `0..=6` meaning `-3..=+3`
//! (`3` is no detune). `.eif` and `.y12` store the raw YM2612
//! sign-magnitude detune `0..=7` (`0=+0, 1=+1, 2=+2, 3=+3, 4=-0,
//! 5=-1, 6=-2, 7=-3`), which is also the representation in
//! [`Operator::detune`]. Conversions:
//!
//! - linear → YM2612: `0→7, 1→6, 2→5, 3→0, 4→1, 5→2, 6→3`.
//! - YM2612 → linear: `0→3, 1→4, 2→5, 3→6, 4→3, 5→2, 6→1, 7→0`.
//!
//! The YM2612 `-0` value (4) therefore normalizes to `+0` (0) on a
//! `.tfi`/`.vgi` round-trip.
//!
//! # Lossy round-trips
//!
//! No format here stores [`FmInstrument::macros`]; exported macros are
//! dropped and imported instruments have empty macros. `.tfi` stores
//! no AMS/FMS and no per-operator AM, so import sets `ams = fms = 0`
//! and `am = false`. `.eif` and `.y12` store no AMS/FMS, so import
//! sets `ams = fms = 0`. `.tfi`/`.vgi` round-trips additionally
//! normalize detune `-0` to `+0` as described above. `.y12` import
//! decodes each 16-byte metadata slot up to the first NUL with lossy
//! UTF-8 so historical dumps containing non-ASCII bytes still load,
//! whereas [`export_y12`] requires pure ASCII metadata (at most 16
//! bytes, no NUL).
//!
//! # References
//!
//! - Plutiedev, `format-tfi` / `format-eif` format notes (TFM/VGM
//!   Music Maker and Echo layouts, multi-tool consensus).
//! - Shiru, TFM Music Maker and VGM Music Maker documentation.
//! - Echo driver `doc/eif.txt` (`.eif` register layout; its `$B4`
//!   label for byte 0 is a typo for `$B0`).
//! - Kaneda, Gens `KMod` `.y12` dump specification (multi-tool
//!   consensus).
//! - YM2612 register map as implemented in `crates/top-music` and
//!   `crates/top-sound-rig`, and `format::validate_instrument` for
//!   the field ranges enforced here.

use crate::{FmInstrument, Operator};
use std::collections::BTreeMap;
use std::fmt;

/// Musical indices in file order: slot `S1, S3, S2, S4`.
const SLOT_ORDER: [usize; 4] = [0, 2, 1, 3];

/// A supported binary FM patch format.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PatchFormat {
    /// TFM Music Maker patch (42 bytes).
    Tfi,
    /// VGM Music Maker patch (43 bytes).
    Vgi,
    /// Echo Instrument Format patch (29 bytes).
    Eif,
    /// Gens `KMod` YM2612 dump (128 bytes).
    Y12,
}

impl PatchFormat {
    /// Lowercase file extension without a dot, e.g. `"tfi"`.
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Tfi => "tfi",
            Self::Vgi => "vgi",
            Self::Eif => "eif",
            Self::Y12 => "y12",
        }
    }

    /// Exact byte length of a patch in this format.
    #[must_use]
    pub const fn byte_len(self) -> usize {
        match self {
            Self::Tfi => 42,
            Self::Vgi => 43,
            Self::Eif => 29,
            Self::Y12 => 128,
        }
    }

    /// Format for a file extension, case-insensitively and with or
    /// without one leading dot.
    #[must_use]
    pub fn from_extension(ext: &str) -> Option<Self> {
        let ext = ext.strip_prefix('.').unwrap_or(ext);
        if ext.eq_ignore_ascii_case("tfi") {
            Some(Self::Tfi)
        } else if ext.eq_ignore_ascii_case("vgi") {
            Some(Self::Vgi)
        } else if ext.eq_ignore_ascii_case("eif") {
            Some(Self::Eif)
        } else if ext.eq_ignore_ascii_case("y12") {
            Some(Self::Y12)
        } else {
            None
        }
    }
}

/// ASCII metadata slots carried by `.y12` patches.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Y12Metadata {
    /// Patch name (bytes 80..96).
    pub name: String,
    /// Dumper name (bytes 96..112).
    pub dumper: String,
    /// Game name (bytes 112..128).
    pub game: String,
}

/// An imported patch. `metadata` is `Some` only for `.y12` imports.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportedPatch {
    /// Imported instrument; always satisfies `format::validate_instrument`.
    pub instrument: FmInstrument,
    /// `.y12` metadata, or `None` for the other formats.
    pub metadata: Option<Y12Metadata>,
}

/// Errors from patch import and export.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    /// Input length does not match the format's fixed length.
    InvalidLength {
        /// Format being imported.
        format: PatchFormat,
        /// Expected byte length.
        expected: usize,
        /// Actual byte length.
        actual: usize,
    },
    /// A field value exceeds its format/model maximum.
    FieldOutOfRange {
        /// Field name (e.g. `"algorithm"`, `"tl"`).
        field: &'static str,
        /// Offending value.
        value: u8,
        /// Maximum allowed value.
        max: u8,
    },
    /// Reserved (unused) bits are set in a packed byte.
    ReservedBitsSet {
        /// Byte offset within the patch.
        offset: usize,
        /// Offending byte value.
        byte: u8,
        /// Reserved bit mask that was found set.
        mask: u8,
    },
    /// `.y12` metadata is not clean ASCII for a 16-byte slot.
    InvalidMetadata {
        /// Metadata field name (`"name"`, `"dumper"` or `"game"`).
        field: &'static str,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLength {
                format,
                expected,
                actual,
            } => write!(
                f,
                "{} patch has {actual} bytes, expected {expected}",
                format.extension()
            ),
            Self::FieldOutOfRange { field, value, max } => {
                write!(f, "{field} value {value} exceeds maximum {max}")
            }
            Self::ReservedBitsSet { offset, byte, mask } => write!(
                f,
                "reserved bits set at offset {offset}: byte 0x{byte:02X} & mask 0x{mask:02X}"
            ),
            Self::InvalidMetadata { field } => {
                write!(f, "invalid .y12 metadata field {field}")
            }
        }
    }
}

impl std::error::Error for Error {}

fn check(field: &'static str, value: u8, max: u8) -> Result<(), Error> {
    if value > max {
        Err(Error::FieldOutOfRange { field, value, max })
    } else {
        Ok(())
    }
}

fn check_reserved(bytes: &[u8], offset: usize, mask: u8) -> Result<(), Error> {
    let byte = bytes[offset];
    if byte & mask != 0 {
        Err(Error::ReservedBitsSet { offset, byte, mask })
    } else {
        Ok(())
    }
}

fn validate_fm(fm: &FmInstrument) -> Result<(), Error> {
    check("algorithm", fm.algorithm, 7)?;
    check("feedback", fm.feedback, 7)?;
    check("ams", fm.ams, 3)?;
    check("fms", fm.fms, 7)?;
    for op in &fm.operators {
        check("detune", op.detune, 7)?;
        check("multiplier", op.multiplier, 15)?;
        check("tl", op.tl, 127)?;
        check("rate_scale", op.rate_scale, 3)?;
        check("attack", op.attack, 31)?;
        check("decay", op.decay, 31)?;
        check("sustain_rate", op.sustain_rate, 31)?;
        check("sustain_level", op.sustain_level, 15)?;
        check("release", op.release, 15)?;
        check("ssg_eg", op.ssg_eg, 15)?;
    }
    Ok(())
}

/// YM2612 sign-magnitude detune → linear detune (`-3..=+3` as `0..=6`).
/// Callers must have validated `ym <= 7`; `-0` (4) normalizes to `+0`.
const fn ym_to_linear(ym: u8) -> u8 {
    match ym {
        0 | 4 => 3,
        1 => 4,
        2 => 5,
        3 => 6,
        5 => 2,
        6 => 1,
        _ => 0,
    }
}

/// Linear detune (`0..=6`) → YM2612 sign-magnitude detune.
/// Callers must have validated `linear <= 6`.
const fn linear_to_ym(linear: u8) -> u8 {
    match linear {
        0 => 7,
        1 => 6,
        2 => 5,
        3 => 0,
        4 => 1,
        5 => 2,
        _ => 3,
    }
}

fn check_len(format: PatchFormat, bytes: &[u8]) -> Result<(), Error> {
    let expected = format.byte_len();
    if bytes.len() == expected {
        Ok(())
    } else {
        Err(Error::InvalidLength {
            format,
            expected,
            actual: bytes.len(),
        })
    }
}

fn blank_fm(algorithm: u8, feedback: u8, ams: u8, fms: u8) -> FmInstrument {
    FmInstrument {
        algorithm,
        feedback,
        ams,
        fms,
        operators: [Operator {
            detune: 0,
            multiplier: 0,
            tl: 0,
            rate_scale: 0,
            attack: 0,
            am: false,
            decay: 0,
            sustain_rate: 0,
            sustain_level: 0,
            release: 0,
            ssg_eg: 0,
        }; 4],
        macros: BTreeMap::new(),
    }
}

/// Import a patch in `format` from `bytes`.
///
/// # Errors
/// [`Error::InvalidLength`] if `bytes` has the wrong length,
/// [`Error::FieldOutOfRange`] for a field above its maximum, or
/// [`Error::ReservedBitsSet`] if a reserved bit is set.
pub fn import_patch(format: PatchFormat, bytes: &[u8]) -> Result<ImportedPatch, Error> {
    match format {
        PatchFormat::Tfi => import_tfi_vgi(bytes, false),
        PatchFormat::Vgi => import_tfi_vgi(bytes, true),
        PatchFormat::Eif => import_eif(bytes),
        PatchFormat::Y12 => import_y12(bytes),
    }
}

/// Export `fm` as a patch in `format`.
///
/// `.tfi`, `.eif` and `.y12` exports drop `ams`/`fms` (and `.tfi`
/// also drops per-operator AM) because those formats have nowhere to
/// store them; see the module documentation. Use
/// [`export_y12`] to attach `.y12` metadata.
///
/// # Errors
/// [`Error::FieldOutOfRange`] if any field of `fm` is out of range.
pub fn export_patch(format: PatchFormat, fm: &FmInstrument) -> Result<Vec<u8>, Error> {
    match format {
        PatchFormat::Tfi => export_tfi(fm),
        PatchFormat::Vgi => export_vgi(fm),
        PatchFormat::Eif => Ok(export_eif(fm)?.to_vec()),
        PatchFormat::Y12 => export_y12(fm, &Y12Metadata::default()),
    }
}

fn import_tfi_vgi(bytes: &[u8], vgi: bool) -> Result<ImportedPatch, Error> {
    let format = if vgi {
        PatchFormat::Vgi
    } else {
        PatchFormat::Tfi
    };
    check_len(format, bytes)?;
    let algorithm = bytes[0];
    check("algorithm", algorithm, 7)?;
    let feedback = bytes[1];
    check("feedback", feedback, 7)?;
    let (ams, fms, base) = if vgi {
        check_reserved(bytes, 2, 0xC8)?;
        ((bytes[2] >> 4) & 0x03, bytes[2] & 0x07, 3usize)
    } else {
        (0, 0, 2usize)
    };
    let mut fm = blank_fm(algorithm, feedback, ams, fms);
    for (slot, &musical) in SLOT_ORDER.iter().enumerate() {
        let off = base + slot * 10;
        let op = &mut fm.operators[musical];
        op.multiplier = bytes[off];
        check("multiplier", op.multiplier, 15)?;
        let linear = bytes[off + 1];
        check("detune", linear, 6)?;
        op.detune = linear_to_ym(linear);
        op.tl = bytes[off + 2];
        check("tl", op.tl, 127)?;
        op.rate_scale = bytes[off + 3];
        check("rate_scale", op.rate_scale, 3)?;
        op.attack = bytes[off + 4];
        check("attack", op.attack, 31)?;
        if vgi {
            check_reserved(bytes, off + 5, 0x60)?;
            op.am = bytes[off + 5] & 0x80 != 0;
            op.decay = bytes[off + 5] & 0x1F;
        } else {
            op.am = false;
            op.decay = bytes[off + 5];
        }
        check("decay", op.decay, 31)?;
        op.sustain_rate = bytes[off + 6];
        check("sustain_rate", op.sustain_rate, 31)?;
        op.release = bytes[off + 7];
        check("release", op.release, 15)?;
        op.sustain_level = bytes[off + 8];
        check("sustain_level", op.sustain_level, 15)?;
        op.ssg_eg = bytes[off + 9];
        check("ssg_eg", op.ssg_eg, 15)?;
    }
    Ok(ImportedPatch {
        instrument: fm,
        metadata: None,
    })
}

fn export_tfi(fm: &FmInstrument) -> Result<Vec<u8>, Error> {
    validate_fm(fm)?;
    let mut out = vec![fm.algorithm, fm.feedback];
    for &musical in &SLOT_ORDER {
        let op = &fm.operators[musical];
        out.extend_from_slice(&[
            op.multiplier,
            ym_to_linear(op.detune),
            op.tl,
            op.rate_scale,
            op.attack,
            op.decay,
            op.sustain_rate,
            op.release,
            op.sustain_level,
            op.ssg_eg,
        ]);
    }
    Ok(out)
}

fn export_vgi(fm: &FmInstrument) -> Result<Vec<u8>, Error> {
    validate_fm(fm)?;
    let mut out = vec![fm.algorithm, fm.feedback, (fm.ams << 4) | fm.fms];
    for &musical in &SLOT_ORDER {
        let op = &fm.operators[musical];
        out.extend_from_slice(&[
            op.multiplier,
            ym_to_linear(op.detune),
            op.tl,
            op.rate_scale,
            op.attack,
            (u8::from(op.am) << 7) | op.decay,
            op.sustain_rate,
            op.release,
            op.sustain_level,
            op.ssg_eg,
        ]);
    }
    Ok(out)
}

/// Decode one YM2612 register byte group shared by `.eif` and `.y12`.
/// `get(slot + group * 4)` returns the byte for a slot position
/// (0..4 in file order) within `group`, and `off(slot, group)` its
/// file offset, for reserved-bit errors.
fn decode_register_ops<F, G>(
    fm: &mut FmInstrument,
    mut get: F,
    mut off: G,
    bytes: &[u8],
) -> Result<(), Error>
where
    F: FnMut(usize) -> u8,
    G: FnMut(usize, usize) -> usize,
{
    // $30: detune/multiplier, bit 7 reserved.
    // $40: tl, bit 7 reserved.
    // $50: rate_scale/attack, bit 5 reserved.
    // $60: am/decay, bits 0x60 reserved.
    // $70: sustain_rate, bits 0xE0 reserved.
    // $80: sustain_level/release, all bits used.
    // $90: ssg_eg, bits 0xF0 reserved.
    const MASKS: [u8; 7] = [0x80, 0x80, 0x20, 0x60, 0xE0, 0x00, 0xF0];
    for (slot, &musical) in SLOT_ORDER.iter().enumerate() {
        let op = &mut fm.operators[musical];
        for (group, mask) in MASKS.iter().enumerate() {
            if *mask != 0 {
                check_reserved(bytes, off(slot, group), *mask)?;
            }
            let b = get(slot + group * 4);
            match group {
                0 => {
                    op.detune = (b >> 4) & 0x07;
                    op.multiplier = b & 0x0F;
                }
                1 => op.tl = b & 0x7F,
                2 => {
                    op.rate_scale = (b >> 6) & 0x03;
                    op.attack = b & 0x1F;
                }
                3 => {
                    op.am = b & 0x80 != 0;
                    op.decay = b & 0x1F;
                }
                4 => op.sustain_rate = b & 0x1F,
                5 => {
                    op.sustain_level = (b >> 4) & 0x0F;
                    op.release = b & 0x0F;
                }
                _ => op.ssg_eg = b & 0x0F,
            }
        }
    }
    Ok(())
}

fn import_eif(bytes: &[u8]) -> Result<ImportedPatch, Error> {
    check_len(PatchFormat::Eif, bytes)?;
    check_reserved(bytes, 0, 0xC0)?;
    let algorithm = bytes[0] & 0x07;
    let feedback = (bytes[0] >> 3) & 0x07;
    let mut fm = blank_fm(algorithm, feedback, 0, 0);
    decode_register_ops(
        &mut fm,
        |i| bytes[1 + i],
        |slot, group| 1 + group * 4 + slot,
        bytes,
    )?;
    Ok(ImportedPatch {
        instrument: fm,
        metadata: None,
    })
}

/// Export `fm` in Echo Instrument Format as a fixed-size array.
///
/// # Errors
/// [`Error::FieldOutOfRange`] if any field of `fm` is out of range.
pub fn export_eif(fm: &FmInstrument) -> Result<[u8; 29], Error> {
    validate_fm(fm)?;
    let mut out = [0u8; 29];
    out[0] = (fm.feedback << 3) | fm.algorithm;
    for (slot, &musical) in SLOT_ORDER.iter().enumerate() {
        let op = &fm.operators[musical];
        out[1 + slot] = (op.detune << 4) | op.multiplier;
        out[5 + slot] = op.tl;
        out[9 + slot] = (op.rate_scale << 6) | op.attack;
        out[13 + slot] = (u8::from(op.am) << 7) | op.decay;
        out[17 + slot] = op.sustain_rate;
        out[21 + slot] = (op.sustain_level << 4) | op.release;
        out[25 + slot] = op.ssg_eg;
    }
    Ok(out)
}

fn import_y12(bytes: &[u8]) -> Result<ImportedPatch, Error> {
    check_len(PatchFormat::Y12, bytes)?;
    let algorithm = bytes[64];
    check("algorithm", algorithm, 7)?;
    let feedback = bytes[65];
    check("feedback", feedback, 7)?;
    let mut fm = blank_fm(algorithm, feedback, 0, 0);
    // Each operator block is 16 bytes; the seven active bytes mirror
    // the .eif register groups in order.
    decode_register_ops(
        &mut fm,
        |i| {
            let slot = i % 4;
            let group = i / 4;
            bytes[slot * 16 + group]
        },
        |slot, group| slot * 16 + group,
        bytes,
    )?;
    let metadata = Y12Metadata {
        name: decode_slot(&bytes[80..96]),
        dumper: decode_slot(&bytes[96..112]),
        game: decode_slot(&bytes[112..128]),
    };
    Ok(ImportedPatch {
        instrument: fm,
        metadata: Some(metadata),
    })
}

// Historical .y12 dumps occasionally contain non-ASCII bytes; decode
// lossily up to the first NUL while keeping export strictly ASCII.
fn decode_slot(slot: &[u8]) -> String {
    let end = slot.iter().position(|&b| b == 0).unwrap_or(slot.len());
    String::from_utf8_lossy(&slot[..end]).into_owned()
}

fn check_metadata(field: &'static str, value: &str) -> Result<(), Error> {
    if value.len() > 16 || !value.is_ascii() || value.as_bytes().contains(&0) {
        Err(Error::InvalidMetadata { field })
    } else {
        Ok(())
    }
}

fn write_slot(out: &mut [u8], value: &str) {
    out[..value.len()].copy_from_slice(value.as_bytes());
}

/// Export `fm` as a `.y12` dump with the given metadata.
///
/// Each metadata field must be ASCII, contain no NUL byte and be at
/// most 16 bytes long; longer or non-ASCII values are rejected rather
/// than truncated, so a round-trip never loses metadata silently.
///
/// # Errors
/// [`Error::FieldOutOfRange`] if any field of `fm` is out of range,
/// or [`Error::InvalidMetadata`] for rejected metadata.
pub fn export_y12(fm: &FmInstrument, metadata: &Y12Metadata) -> Result<Vec<u8>, Error> {
    validate_fm(fm)?;
    check_metadata("name", &metadata.name)?;
    check_metadata("dumper", &metadata.dumper)?;
    check_metadata("game", &metadata.game)?;
    let mut out = vec![0u8; 128];
    for (slot, &musical) in SLOT_ORDER.iter().enumerate() {
        let op = &fm.operators[musical];
        let base = slot * 16;
        out[base] = (op.detune << 4) | op.multiplier;
        out[base + 1] = op.tl;
        out[base + 2] = (op.rate_scale << 6) | op.attack;
        out[base + 3] = (u8::from(op.am) << 7) | op.decay;
        out[base + 4] = op.sustain_rate;
        out[base + 5] = (op.sustain_level << 4) | op.release;
        out[base + 6] = op.ssg_eg;
    }
    out[64] = fm.algorithm;
    out[65] = fm.feedback;
    write_slot(&mut out[80..96], &metadata.name);
    write_slot(&mut out[96..112], &metadata.dumper);
    write_slot(&mut out[112..128], &metadata.game);
    Ok(out)
}
