// SPDX-License-Identifier: MPL-2.0
//! Export a Game Boy / Game Boy Color cartridge image as RGBDS assembly source,
//! guided by the code/data logger (`#844`).
//!
//! The exporter reads the cartridge ROM image, one coverage flag byte per ROM
//! byte (`CDL_CODE`, `CDL_OPERAND`, `CDL_DATA_READ`, and `CDL_DATA_WRITE`), and
//! the cartridge's imported [`GbSymbols`]. It emits RGBDS 1.0 assembly source
//! that assembles and links back into the same ROM image byte for byte. Nothing
//! here touches an emulated bus.
//!
//! The instruction decoder is [`crate::gb`], which follows the clean-room SM83
//! instruction table in `crates/top-sm83/src/lib.rs`. The output dialect is
//! RGBDS 1.0 (`rgbasm` / `rgblink`), from its public documentation \[1].
//!
//! Layout
//!
//! 1. The image is split into 16 KiB (`$4000`) banks. Bank 0 is placed in
//!    `SECTION "ROM0", ROM0[$0000]` (bus addresses `$0000..=$3FFF`). Each
//!    subsequent bank `b >= 1` is placed in
//!    `SECTION "ROMX_<b>", ROMX[$4000], BANK[<b>]` (bus addresses
//!    `$4000..=$7FFF`).
//! 2. A byte with `CDL_CODE` starts an instruction only if its length (1..=3
//!    from [`crate::gb::instruction_len`]) fits within its bank and every
//!    operand byte carries `CDL_OPERAND` without `CDL_CODE`. Anything else is
//!    emitted as data.
//! 3. All 245 documented base SM83 opcodes and all 256 `$CB`-prefixed opcodes
//!    are written as RGBDS mnemonics using square-bracket memory operands
//!    (`[hl]`, `[bc]`, `[de]`, `[hl+]`, `[hl-]`, `[$XXXX]`, `ldh [$FFXX], a`,
//!    `ldh [c], a`). The 11 undocumented lock-up opcodes (`$D3`, `$DB`, `$DD`,
//!    `$E3`, `$E4`, `$EB`, `$EC`, `$ED`, `$F4`, `$FC`, `$FD`) and `STOP` with a
//!    non-zero padding byte (`$10 $XX`, `$XX != $00`) are emitted as `db` rows
//!    with the decoded text in a comment so exact bytes survive reassembly.
//! 4. Every other byte is data: `db` rows of up to eight bytes, and
//!    `ds count, $XX` for runs of sixteen or more equal bytes. A run whose
//!    coverage flags are all zero is annotated with `; unexplored`.
//!
//! Names and operands
//!
//! 5. A symbol from [`GbSymbols`] labels its ROM image offset if it is a valid
//!    ASCII identifier (`[A-Za-z_][A-Za-z0-9_]*`, at most 48 bytes) that is not
//!    an RGBDS keyword, mnemonic, register, or directive, and the offset starts
//!    a row. Bank 0 symbols in `$0000..=$3FFF` map to `ROM0`; bank `b >= 1`
//!    symbols in `$4000..=$7FFF` map to `ROMX_<b>` (and for 32 KiB images, bank
//!    0 symbols in `$4000..=$7FFF` also map to bank 1). Because RGBDS global
//!    labels share one file-wide namespace, duplicate names across banks keep
//!    only the first binding.
//! 6. An unambiguous ROM target of `jr`, `jp`, `call`, or `ld a, [$XXXX]` gets
//!    a synthesized label (`Code<bank>_<addr>` when `CDL_CODE` is set, else
//!    `Data<bank>_<addr>`) if it does not already have one: any `ROM0` target
//!    (`$0000..=$3FFF`), any intra-bank `ROMX` target (`$4000..=$7FFF`), and
//!    any `ROMX` bank 1 target in a two-bank (32 KiB) image. Cross-bank
//!    `$4000..=$7FFF` targets from `ROM0` in images larger than 32 KiB, writes
//!    to `$0000..=$7FFF` (MBC registers), 16-bit immediates (`ld rr, $XXXX`),
//!    and targets in the middle of an instruction stay numeric.
//! 7. Memory operands at `$8000..=$FFFF` (`ld [$XXXX], a`, `ld a, [$XXXX]`,
//!    `ld [$XXXX], sp`, `ldh [$FFXX], a`, `ldh a, [$FFXX]`, `jp $XXXX`,
//!    `call $XXXX`) take an unambiguous imported symbol name as a top-level
//!    `DEF Name EQU $XXXX` constant when only one name is bound at that address
//!    across banks and it does not collide with any ROM label.
//!
//! Known unknowns
//!
//! - None recorded. The `M-GB` unknown block (`U-2000..U-2079`) is untouched.
//!
//! References
//!
//! - \[1] RGBDS 1.0 documentation (`rgbasm(5)`, `gbz80(7)`, `rgblink(1)`),
//!   <https://rgbds.gbdev.io/docs/v1.0.4/>. Confirmed on RGBDS 1.0.4.
//! - \[2] `crates/top-probe/src/gb.rs:88-330` (SM83 instruction lengths and
//!   clean-room decoder).
//! - \[3] `crates/top-probe/src/gb_symbols/mod.rs:50-240` (`GbSymbols` and
//!   `GbSymbolAddress`).

use crate::gb;
use crate::gb_symbols::GbSymbols;
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use core::fmt::Write as _;

/// Append formatted text to a string, which cannot fail.
macro_rules! put {
    ($out:expr, $($arg:tt)*) => {
        $out.write_fmt(format_args!($($arg)*))
            .expect("a string takes any text")
    };
}

/// First byte of an executed instruction: the logger's `CODE` bit.
pub const CDL_CODE: u8 = 1 << 0;
/// Subsequent byte of an executed instruction: the logger's `OPERAND` bit.
pub const CDL_OPERAND: u8 = 1 << 1;
/// Data read: the logger's `DATA_READ` bit.
pub const CDL_DATA_READ: u8 = 1 << 2;
/// Data write: the logger's `DATA_WRITE` bit.
pub const CDL_DATA_WRITE: u8 = 1 << 3;

/// Size of one Game Boy cartridge ROM bank (`16 KiB`).
pub const BANK_LEN: usize = 0x4000;
/// Largest Game Boy cartridge ROM accepted for export (`8 MiB`, 512 banks).
pub const MAX_BYTES: usize = 8 * 1024 * 1024;

/// Equal bytes in a row emitted as `ds` instead of `db` rows.
const MIN_RUN: usize = 16;
/// Maximum bytes on one `db` row.
const ROW: usize = 8;
/// Longest label or constant identifier written by the exporter.
const MAX_NAME: usize = 48;

const R8: [&str; 8] = ["b", "c", "d", "e", "h", "l", "[hl]", "a"];
const RP: [&str; 4] = ["bc", "de", "hl", "sp"];
const RP_STK: [&str; 4] = ["bc", "de", "hl", "af"];
const CC: [&str; 4] = ["nz", "z", "nc", "c"];
const ALU_NAMES: [&str; 8] = ["add", "adc", "sub", "sbc", "and", "xor", "or", "cp"];
const CB_ROT: [&str; 8] = ["rlc", "rrc", "rl", "rr", "sla", "sra", "swap", "srl"];

/// Result of exporting a Game Boy ROM image to RGBDS source.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Export {
    /// Re-assemblable RGBDS 1.0 assembly source.
    pub source: String,
    /// Bytes emitted as executed instructions (including opaque encodings).
    pub code_bytes: usize,
    /// Bytes emitted as observed data.
    pub data_bytes: usize,
    /// Bytes with no recorded CDL coverage.
    pub unseen_bytes: usize,
    /// ROM labels emitted.
    pub labels: usize,
    /// Number of 16 KiB ROM banks emitted.
    pub banks: usize,
}

/// Row classification at the image offset of its first byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Item {
    /// Documented SM83 instruction emitted as an RGBDS mnemonic.
    Instruction(u8),
    /// Executed instruction emitted as raw `db` bytes with a disassembly comment.
    Opaque(u8),
    /// Data byte (observed or unexplored).
    Data,
}

/// How an instruction operand refers to its target.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Reference {
    /// A ROM image offset that starts a row.
    Target(usize),
    /// A non-ROM address (`$8000..=$FFFF`) eligible for a `DEF ... EQU` constant.
    Address(u16),
    /// A raw numeric literal.
    Number,
}

struct Layout<'a> {
    image: &'a [u8],
    flags: &'a [u8],
    banks: usize,
    items: Vec<Option<Item>>,
}

impl<'a> Layout<'a> {
    fn new(image: &'a [u8], flags: &'a [u8]) -> Self {
        let banks = image.len().div_ceil(BANK_LEN);
        let mut layout = Self {
            image,
            flags,
            banks,
            items: vec![None; image.len()],
        };
        let mut start = 0;
        while start < image.len() {
            let end = (start + BANK_LEN).min(image.len());
            layout.itemize(start, end);
            start = end;
        }
        layout
    }

    fn itemize(&mut self, start: usize, end: usize) {
        let mut at = start;
        while at < end {
            if self.flags[at] & CDL_CODE != 0
                && let Some(len) = self.instruction_at(at, end)
            {
                let pc = pc_of(at);
                let bytes = &self.image[at..at + len];
                let documented =
                    gb::decode_bytes(pc, bytes).is_some_and(|decoded| decoded.documented);
                let plain = documented && !(bytes[0] == 0x10 && bytes.get(1) != Some(&0x00));
                let size = u8::try_from(len).unwrap_or(1);
                self.items[at] = Some(if plain {
                    Item::Instruction(size)
                } else {
                    Item::Opaque(size)
                });
                at += len;
            } else {
                self.items[at] = Some(Item::Data);
                at += 1;
            }
        }
    }

    fn instruction_at(&self, at: usize, end: usize) -> Option<usize> {
        let len = usize::from(gb::instruction_len(self.image[at]));
        let marked = at + len <= end
            && self.flags[at + 1..at + len]
                .iter()
                .all(|&flag| flag & CDL_OPERAND != 0 && flag & CDL_CODE == 0);
        marked.then_some(len)
    }

    /// Resolve a ROM target referenced from an instruction at image offset `at`.
    fn rom_target(&self, at: usize, raw: u16, same_bank_only: bool) -> Option<usize> {
        let bank = bank_of(at);
        let reached = if raw < 0x4000 {
            if same_bank_only && bank != 0 {
                return None;
            }
            usize::from(raw)
        } else if raw < 0x8000 {
            let target_bank = if bank >= 1 {
                bank
            } else if !same_bank_only && self.banks == 2 {
                1
            } else {
                return None;
            };
            target_bank * BANK_LEN + usize::from(raw - 0x4000)
        } else {
            return None;
        };
        (reached < self.image.len() && self.items[reached].is_some()).then_some(reached)
    }

    fn reference(&self, at: usize, bytes: &[u8]) -> Reference {
        let op = bytes[0];
        let pc = pc_of(at);
        match op {
            0x18 | 0x20 | 0x28 | 0x30 | 0x38 => {
                let target = rel_target(pc, bytes[1]);
                self.rom_target(at, target, true)
                    .map_or(Reference::Number, Reference::Target)
            }
            0xc2 | 0xc3 | 0xca | 0xd2 | 0xda | 0xc4 | 0xcc | 0xcd | 0xd4 | 0xdc | 0xfa => {
                let raw = u16::from_le_bytes([bytes[1], bytes[2]]);
                if raw >= 0x8000 {
                    Reference::Address(raw)
                } else {
                    self.rom_target(at, raw, false)
                        .map_or(Reference::Number, Reference::Target)
                }
            }
            0x08 | 0xea => {
                // Writes below `$8000` target MBC registers, not ROM bytes.
                let raw = u16::from_le_bytes([bytes[1], bytes[2]]);
                if raw >= 0x8000 {
                    Reference::Address(raw)
                } else {
                    Reference::Number
                }
            }
            0xe0 | 0xf0 => Reference::Address(0xff00 | u16::from(bytes[1])),
            _ => Reference::Number,
        }
    }

    fn targets(&self) -> BTreeSet<usize> {
        let mut found = BTreeSet::new();
        for (at, item) in self.items.iter().enumerate() {
            if let Some(Item::Instruction(len)) = *item {
                let bytes = &self.image[at..at + usize::from(len)];
                if let Reference::Target(target) = self.reference(at, bytes) {
                    found.insert(target);
                }
            }
        }
        found
    }
}

const fn bank_of(at: usize) -> usize {
    at / BANK_LEN
}

fn pc_of(at: usize) -> u16 {
    let offset = u16::try_from(at % BANK_LEN).unwrap_or(0);
    if at < BANK_LEN {
        offset
    } else {
        0x4000 + offset
    }
}

const fn rel_target(pc: u16, raw: u8) -> u16 {
    let disp = i8::from_ne_bytes([raw]);
    #[allow(clippy::cast_lossless)]
    let offset = disp as i16;
    pc.wrapping_add(2).wrapping_add_signed(offset)
}

/// RGBDS 1.0 keywords, directives, built-in functions, registers, conditions,
/// and SM83 mnemonics that cannot be used as label or constant names.
const RESERVED: &[&str] = &[
    // Registers and condition codes
    "a",
    "b",
    "c",
    "d",
    "e",
    "h",
    "l",
    "af",
    "bc",
    "de",
    "hl",
    "sp",
    "hli",
    "hld",
    "nz",
    "z",
    "nc",
    // SM83 mnemonics
    "adc",
    "add",
    "and",
    "bit",
    "call",
    "ccf",
    "cp",
    "cpl",
    "daa",
    "dec",
    "di",
    "ei",
    "halt",
    "inc",
    "jp",
    "jr",
    "ld",
    "ldh",
    "ldio",
    "nop",
    "or",
    "pop",
    "push",
    "res",
    "ret",
    "reti",
    "rl",
    "rla",
    "rlc",
    "rlca",
    "rr",
    "rra",
    "rrc",
    "rrca",
    "rst",
    "sbc",
    "scf",
    "set",
    "sla",
    "sra",
    "srl",
    "stop",
    "sub",
    "swap",
    "xor",
    // RGBDS sections, data directives, and control flow
    "align",
    "assert",
    "bank",
    "break",
    "charmap",
    "db",
    "def",
    "dl",
    "ds",
    "dw",
    "elif",
    "else",
    "endc",
    "endl",
    "endm",
    "endr",
    "endu",
    "equ",
    "equs",
    "export",
    "fail",
    "false",
    "fixed",
    "for",
    "fragment",
    "global",
    "hram",
    "if",
    "incbin",
    "include",
    "load",
    "macro",
    "newcharmap",
    "nextu",
    "oam",
    "opt",
    "popc",
    "popo",
    "pops",
    "print",
    "println",
    "purge",
    "pushc",
    "pusho",
    "pushs",
    "rb",
    "redef",
    "rept",
    "rom0",
    "romx",
    "rsreset",
    "rsset",
    "rw",
    "section",
    "setcharmap",
    "shift",
    "sram",
    "static_assert",
    "true",
    "union",
    "vram",
    "warn",
    "wram0",
    "wramx",
    // RGBDS built-in functions
    "acos",
    "asin",
    "atan",
    "atan2",
    "bitwidth",
    "ceil",
    "charcmp",
    "charlen",
    "charsize",
    "charsub",
    "cos",
    "div",
    "floor",
    "fmod",
    "high",
    "incharmap",
    "isconst",
    "log",
    "low",
    "mul",
    "pow",
    "round",
    "sin",
    "sizeof",
    "startof",
    "strcat",
    "strchar",
    "strcmp",
    "strfmt",
    "strin",
    "strlen",
    "strlwr",
    "strrin",
    "strrpl",
    "strsub",
    "strupr",
    "tan",
    "tzcount",
];

fn is_label(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && name.len() <= MAX_NAME
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !RESERVED.contains(&name.to_ascii_lowercase().as_str())
}

/// Map a ROM symbol's `(bank, addr)` to an image offset when it sits in ROM.
fn rom_symbol_offset(bank: u16, addr: u16, image_len: usize) -> Option<usize> {
    let offset = if addr < 0x4000 {
        (bank == 0).then_some(usize::from(addr))?
    } else if addr < 0x8000 {
        if bank >= 1 {
            usize::from(bank) * BANK_LEN + usize::from(addr - 0x4000)
        } else if image_len <= 2 * BANK_LEN {
            // Tiny 32 KiB RGBDS images may place `$4000..=$7FFF` in `ROM0` (bank 0).
            usize::from(addr)
        } else {
            return None;
        }
    } else {
        return None;
    };
    (offset < image_len).then_some(offset)
}

/// Emitted ROM labels keyed by image offset, plus all claimed global names.
struct Names {
    labels: BTreeMap<usize, Vec<String>>,
    claimed: BTreeSet<String>,
}

impl Names {
    fn new(layout: &Layout<'_>, symbols: &GbSymbols) -> Self {
        let mut names = Self {
            labels: BTreeMap::new(),
            claimed: BTreeSet::new(),
        };
        for symbol in symbols.entries() {
            let Some(at) =
                rom_symbol_offset(symbol.address.bank, symbol.address.addr, layout.image.len())
            else {
                continue;
            };
            if layout.items[at].is_some() && is_label(symbol.name) {
                names.add(at, symbol.name);
            }
        }
        for target in layout.targets() {
            if names.labels.contains_key(&target) {
                continue;
            }
            let kind = if layout.flags[target] & CDL_CODE != 0 {
                "Code"
            } else {
                "Data"
            };
            let bank = bank_of(target);
            let pc = pc_of(target);
            let mut name = format!("{kind}{bank}_{pc:04X}");
            while names.claimed.contains(&name) {
                name.push('_');
            }
            names.add(target, &name);
        }
        names
    }

    fn add(&mut self, at: usize, name: &str) {
        if self.claimed.insert(name.to_string()) {
            self.labels.entry(at).or_default().push(name.to_string());
        }
    }

    fn first(&self, at: usize) -> Option<&str> {
        self.labels
            .get(&at)
            .and_then(|names| names.first())
            .map(String::as_str)
    }
}

/// Top-level `DEF Name EQU $XXXX` assignments for non-ROM addresses (`$8000..=$FFFF`).
struct Equates {
    /// Candidate unique name per non-ROM address; `None` if multiple distinct
    /// names exist across banks at that address.
    candidates: BTreeMap<u16, Option<String>>,
    used: BTreeMap<String, u16>,
}

impl Equates {
    fn new(symbols: &GbSymbols, claimed: &BTreeSet<String>) -> Self {
        // First imported valid name per `(bank, addr)` for addresses >= `$8000`.
        let mut by_bank: BTreeMap<(u16, u16), &str> = BTreeMap::new();
        for entry in symbols.entries() {
            if entry.address.addr < 0x8000 || !is_label(entry.name) || claimed.contains(entry.name)
            {
                continue;
            }
            by_bank
                .entry((entry.address.bank, entry.address.addr))
                .or_insert(entry.name);
        }
        let mut candidates: BTreeMap<u16, Option<String>> = BTreeMap::new();
        for ((_, addr), name) in by_bank {
            candidates
                .entry(addr)
                .and_modify(|slot| {
                    if slot.as_deref().is_some_and(|existing| existing != name) {
                        *slot = None;
                    }
                })
                .or_insert_with(|| Some(name.to_string()));
        }
        Self {
            candidates,
            used: BTreeMap::new(),
        }
    }

    fn name(&mut self, address: u16) -> Option<String> {
        let candidate = self.candidates.get(&address)?.as_deref()?;
        if self.used.get(candidate).is_some_and(|&at| at != address) {
            return None;
        }
        let owned = candidate.to_string();
        self.used.insert(owned.clone(), address);
        Some(owned)
    }

    fn write(&self, out: &mut String) {
        let mut rows: Vec<_> = self.used.iter().collect();
        rows.sort_unstable_by(|(name_a, addr_a), (name_b, addr_b)| {
            addr_a.cmp(addr_b).then_with(|| name_a.cmp(name_b))
        });
        for (name, &address) in rows {
            put!(out, "DEF {name:<16} EQU ${address:04X}\n");
        }
    }
}

/// Write `bytes` as `db` rows of up to 8 bytes and `ds` runs of 16+ equal bytes.
fn write_bytes(out: &mut String, bytes: &[u8]) {
    let run = |from: usize| {
        bytes[from..]
            .iter()
            .take_while(|&&b| b == bytes[from])
            .count()
    };
    let mut at = 0;
    while at < bytes.len() {
        let repeat = run(at);
        if repeat >= MIN_RUN {
            let value = bytes[at];
            put!(out, "    ds {repeat}, ${value:02X}\n");
            at += repeat;
            continue;
        }
        let mut end = at;
        while end < bytes.len() && end - at < ROW && run(end) < MIN_RUN {
            end += 1;
        }
        let row: Vec<_> = bytes[at..end].iter().map(|b| format!("${b:02X}")).collect();
        put!(out, "    db {}\n", row.join(", "));
        at = end;
    }
}

fn format_signed_sp_add(raw: u8) -> String {
    let disp = i8::from_ne_bytes([raw]);
    if disp < 0 {
        let mag = disp.unsigned_abs();
        format!("-${mag:02X}")
    } else {
        format!("${raw:02X}")
    }
}

fn format_signed_sp_hl(raw: u8) -> String {
    let disp = i8::from_ne_bytes([raw]);
    if disp < 0 {
        let mag = disp.unsigned_abs();
        format!("-${mag:02X}")
    } else {
        format!("+${raw:02X}")
    }
}

fn resolve_operand(
    reference: Reference,
    fallback: u16,
    names: &Names,
    equates: &mut Equates,
) -> String {
    match reference {
        Reference::Target(target) => names
            .first(target)
            .map_or_else(|| format!("${fallback:04X}"), str::to_string),
        Reference::Address(address) => equates
            .name(address)
            .unwrap_or_else(|| format!("${fallback:04X}")),
        Reference::Number => format!("${fallback:04X}"),
    }
}

fn format_low(
    op: u8,
    pc: u16,
    bytes: &[u8],
    reference: Reference,
    names: &Names,
    equates: &mut Equates,
) -> String {
    let pair = usize::from((op >> 4) & 3);
    let reg = R8[usize::from((op >> 3) & 7)];
    match op {
        0x00 => String::from("nop"),
        0x08 => {
            let nn = u16::from_le_bytes([bytes[1], bytes[2]]);
            let dst = resolve_operand(reference, nn, names, equates);
            format!("ld [{dst}], sp")
        }
        0x10 => String::from("stop"),
        0x18 => {
            let target = rel_target(pc, bytes[1]);
            let dst = resolve_operand(reference, target, names, equates);
            format!("jr {dst}")
        }
        0x20 | 0x28 | 0x30 | 0x38 => {
            let cond = CC[usize::from((op >> 3) & 3)];
            let target = rel_target(pc, bytes[1]);
            let dst = resolve_operand(reference, target, names, equates);
            format!("jr {cond}, {dst}")
        }
        0x07 => String::from("rlca"),
        0x0f => String::from("rrca"),
        0x17 => String::from("rla"),
        0x1f => String::from("rra"),
        0x27 => String::from("daa"),
        0x2f => String::from("cpl"),
        0x37 => String::from("scf"),
        0x3f => String::from("ccf"),
        _ => format_low_pattern(op, pair, reg, bytes),
    }
}

fn format_low_pattern(op: u8, pair: usize, reg: &str, bytes: &[u8]) -> String {
    let rp = RP[pair];
    match op & 0x0f {
        0x01 => {
            let nn = u16::from_le_bytes([bytes[1], bytes[2]]);
            format!("ld {rp}, ${nn:04X}")
        }
        0x02 => {
            let dst = match pair {
                0 => "[bc]",
                1 => "[de]",
                2 => "[hl+]",
                _ => "[hl-]",
            };
            format!("ld {dst}, a")
        }
        0x03 => format!("inc {rp}"),
        0x04 | 0x0c => format!("inc {reg}"),
        0x05 | 0x0d => format!("dec {reg}"),
        0x06 | 0x0e => {
            let imm = bytes[1];
            format!("ld {reg}, ${imm:02X}")
        }
        0x09 => format!("add hl, {rp}"),
        0x0a => {
            let src = match pair {
                0 => "[bc]",
                1 => "[de]",
                2 => "[hl+]",
                _ => "[hl-]",
            };
            format!("ld a, {src}")
        }
        0x0b => format!("dec {rp}"),
        _ => unreachable!("all 0x00..=0x3F opcodes are handled"),
    }
}

fn format_alu_reg(op: u8) -> String {
    let idx = usize::from((op >> 3) & 7);
    let mnemonic = ALU_NAMES[idx];
    let src = R8[usize::from(op & 7)];
    match idx {
        0 | 1 | 3 => format!("{mnemonic} a, {src}"),
        _ => format!("{mnemonic} {src}"),
    }
}

fn format_cb(cb: u8) -> String {
    let reg = R8[usize::from(cb & 7)];
    let bit = (cb >> 3) & 7;
    match cb >> 6 {
        0 => format!("{} {reg}", CB_ROT[usize::from(bit)]),
        1 => format!("bit {bit}, {reg}"),
        2 => format!("res {bit}, {reg}"),
        _ => format!("set {bit}, {reg}"),
    }
}

fn format_high(
    op: u8,
    bytes: &[u8],
    reference: Reference,
    names: &Names,
    equates: &mut Equates,
) -> String {
    let pair = usize::from((op >> 4) & 3);
    let cond = CC[usize::from((op >> 3) & 3)];
    match op {
        0xc0 | 0xc8 | 0xd0 | 0xd8 => format!("ret {cond}"),
        0xc9 => String::from("ret"),
        0xd9 => String::from("reti"),
        0xc1 | 0xd1 | 0xe1 | 0xf1 => format!("pop {}", RP_STK[pair]),
        0xc5 | 0xd5 | 0xe5 | 0xf5 => format!("push {}", RP_STK[pair]),
        0xc2 | 0xca | 0xd2 | 0xda => {
            let nn = u16::from_le_bytes([bytes[1], bytes[2]]);
            let dst = resolve_operand(reference, nn, names, equates);
            format!("jp {cond}, {dst}")
        }
        0xc3 => {
            let nn = u16::from_le_bytes([bytes[1], bytes[2]]);
            let dst = resolve_operand(reference, nn, names, equates);
            format!("jp {dst}")
        }
        0xe9 => String::from("jp hl"),
        0xc4 | 0xcc | 0xd4 | 0xdc => {
            let nn = u16::from_le_bytes([bytes[1], bytes[2]]);
            let dst = resolve_operand(reference, nn, names, equates);
            format!("call {cond}, {dst}")
        }
        0xcd => {
            let nn = u16::from_le_bytes([bytes[1], bytes[2]]);
            let dst = resolve_operand(reference, nn, names, equates);
            format!("call {dst}")
        }
        0xc6 | 0xce | 0xd6 | 0xde | 0xe6 | 0xee | 0xf6 | 0xfe => {
            let idx = usize::from((op >> 3) & 7);
            let mnemonic = ALU_NAMES[idx];
            let imm = bytes[1];
            match idx {
                0 | 1 | 3 => format!("{mnemonic} a, ${imm:02X}"),
                _ => format!("{mnemonic} ${imm:02X}"),
            }
        }
        0xc7 | 0xcf | 0xd7 | 0xdf | 0xe7 | 0xef | 0xf7 | 0xff => {
            let vec = op & 0x38;
            format!("rst ${vec:02X}")
        }
        0xe0 => {
            let addr = 0xff00 | u16::from(bytes[1]);
            let dst = resolve_operand(reference, addr, names, equates);
            format!("ldh [{dst}], a")
        }
        0xf0 => {
            let addr = 0xff00 | u16::from(bytes[1]);
            let src = resolve_operand(reference, addr, names, equates);
            format!("ldh a, [{src}]")
        }
        0xe2 => String::from("ldh [c], a"),
        0xf2 => String::from("ldh a, [c]"),
        0xea => {
            let nn = u16::from_le_bytes([bytes[1], bytes[2]]);
            let dst = resolve_operand(reference, nn, names, equates);
            format!("ld [{dst}], a")
        }
        0xfa => {
            let nn = u16::from_le_bytes([bytes[1], bytes[2]]);
            let src = resolve_operand(reference, nn, names, equates);
            format!("ld a, [{src}]")
        }
        0xe8 => format!("add sp, {}", format_signed_sp_add(bytes[1])),
        0xf8 => format!("ld hl, sp{}", format_signed_sp_hl(bytes[1])),
        0xf9 => String::from("ld sp, hl"),
        0xf3 => String::from("di"),
        0xfb => String::from("ei"),
        _ => unreachable!("illegal opcodes are emitted as Item::Opaque"),
    }
}

fn format_instruction(
    pc: u16,
    bytes: &[u8],
    reference: Reference,
    names: &Names,
    equates: &mut Equates,
) -> String {
    let op = bytes[0];
    match op {
        0x00..=0x3f => format_low(op, pc, bytes, reference, names, equates),
        0x76 => String::from("halt"),
        0x40..=0x7f => {
            let dst = R8[usize::from((op >> 3) & 7)];
            let src = R8[usize::from(op & 7)];
            format!("ld {dst}, {src}")
        }
        0x80..=0xbf => format_alu_reg(op),
        0xcb => format_cb(bytes[1]),
        0xc0..=0xff => format_high(op, bytes, reference, names, equates),
    }
}

struct Writer<'a> {
    layout: &'a Layout<'a>,
    names: &'a Names,
    equates: Equates,
    body: String,
    /// Bytes written as instructions, observed data, and unexplored data.
    counts: [usize; 3],
}

impl Writer<'_> {
    fn row(&mut self, at: usize) -> usize {
        let layout = self.layout;
        let bank = bank_of(at);
        if at % BANK_LEN == 0 {
            if bank == 0 {
                put!(
                    self.body,
                    "\n; ---- bank 0 (ROM0, image offset $0000) ----\nSECTION \"ROM0\", ROM0[$0000]\n"
                );
            } else {
                put!(
                    self.body,
                    "\n; ---- bank {bank} (ROMX, image offset ${at:04X}) ----\nSECTION \"ROMX_{bank}\", ROMX[$4000], BANK[{bank}]\n"
                );
            }
        }
        for name in self.names.labels.get(&at).into_iter().flatten() {
            put!(self.body, "{name}:\n");
        }
        match layout.items[at].expect("every walk position starts a row") {
            Item::Instruction(len) => {
                let len = usize::from(len);
                let bytes = &layout.image[at..at + len];
                let reference = layout.reference(at, bytes);
                let line =
                    format_instruction(pc_of(at), bytes, reference, self.names, &mut self.equates);
                put!(self.body, "    {line}\n");
                self.counts[0] += len;
                len
            }
            Item::Opaque(len) => {
                let len = usize::from(len);
                let bytes = &layout.image[at..at + len];
                let raw: Vec<_> = bytes.iter().map(|b| format!("${b:02X}")).collect();
                let comment = gb::decode_bytes(pc_of(at), bytes).map_or_else(
                    || String::from("illegal opcode"),
                    |decoded| {
                        if decoded.documented {
                            decoded.text.to_ascii_lowercase()
                        } else {
                            format!("illegal opcode ${:02X}", bytes[0])
                        }
                    },
                );
                put!(self.body, "    db {:<12}; {comment}\n", raw.join(", "));
                self.counts[0] += len;
                len
            }
            Item::Data => self.data(at),
        }
    }

    fn data(&mut self, at: usize) -> usize {
        let layout = self.layout;
        let seen = layout.flags[at] != 0;
        let mut end = at + 1;
        while end < layout.image.len()
            && end % BANK_LEN != 0
            && layout.items[end] == Some(Item::Data)
            && !self.names.labels.contains_key(&end)
            && (layout.flags[end] != 0) == seen
        {
            end += 1;
        }
        if seen {
            self.counts[1] += end - at;
        } else {
            self.body.push_str("    ; unexplored\n");
            self.counts[2] += end - at;
        }
        write_bytes(&mut self.body, &layout.image[at..end]);
        end - at
    }
}

/// Export a Game Boy cartridge ROM image as RGBDS 1.0 assembly source.
///
/// `flags` holds one byte per ROM byte with the bits `CDL_CODE`, `CDL_OPERAND`,
/// `CDL_DATA_READ`, and `CDL_DATA_WRITE`. `symbols` supplies imported labels
/// and non-ROM equates.
///
/// Assembling the output with `rgbasm` and linking with `rgblink` (adding `-x`
/// for images smaller than 32 KiB) reproduces `image` byte for byte.
///
/// # Errors
/// Returns an error if `image` is empty, exceeds [`MAX_BYTES`], or has a
/// different length from `flags`.
pub fn export_rgbds(image: &[u8], flags: &[u8], symbols: &GbSymbols) -> Result<Export, String> {
    if image.is_empty() {
        return Err(String::from("the cartridge ROM image is empty"));
    }
    if image.len() > MAX_BYTES {
        return Err(format!(
            "the cartridge ROM image has {} bytes, over the export limit of {MAX_BYTES}",
            image.len()
        ));
    }
    if flags.len() != image.len() {
        return Err(format!(
            "{} coverage bytes for a ROM image of {} bytes",
            flags.len(),
            image.len()
        ));
    }
    let layout = Layout::new(image, flags);
    let names = Names::new(&layout, symbols);
    let equates = Equates::new(symbols, &names.claimed);
    let mut writer = Writer {
        layout: &layout,
        names: &names,
        equates,
        body: String::new(),
        counts: [0; 3],
    };
    let mut at = 0;
    while at < image.len() {
        at += writer.row(at);
    }
    let [code, data, unseen] = writer.counts;
    let banks = layout.banks;
    let link_hint = if image.len() < 2 * BANK_LEN {
        "rgblink -x -o rom.gb rom.o"
    } else {
        "rgblink -o rom.gb rom.o"
    };
    let mut source = format!(
        "; Exported by TopEmu from the Game Boy code and data logger.\n\
         ; {} bytes ({banks} banks): {code} executed, {data} data, {unseen} unexplored.\n\
         ; Reassemble with:\n\
         ;   rgbasm -o rom.o <file>\n\
         ;   {link_hint}\n",
        image.len(),
    );
    if !writer.equates.used.is_empty() {
        source.push('\n');
        writer.equates.write(&mut source);
    }
    source.push_str(&writer.body);
    Ok(Export {
        source,
        code_bytes: code,
        data_bytes: data,
        unseen_bytes: unseen,
        labels: names.labels.values().map(Vec::len).sum(),
        banks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark_code(flags: &mut [u8], at: usize, len: usize) {
        flags[at] |= CDL_CODE;
        for byte in 1..len {
            flags[at + byte] |= CDL_OPERAND;
        }
    }

    #[test]
    fn rejects_empty_oversized_and_mismatched_inputs() {
        let symbols = GbSymbols::default();
        assert!(export_rgbds(&[], &[], &symbols).is_err());
        assert!(export_rgbds(&[0; 16], &[0; 15], &symbols).is_err());
        let oversized = vec![0u8; MAX_BYTES + 1];
        assert!(export_rgbds(&oversized, &oversized, &symbols).is_err());
    }

    #[test]
    fn formats_all_256_base_and_256_cb_opcodes_without_panics() {
        let mut image = vec![0x00; 0x8000];
        let mut flags = vec![0x00; 0x8000];
        let mut at = 0x0150;
        for op in 0u8..=u8::MAX {
            if op == 0xcb {
                continue;
            }
            let len = usize::from(gb::instruction_len(op));
            image[at] = op;
            if len >= 2 {
                image[at + 1] = if op == 0x10 { 0x00 } else { 0x34 };
            }
            if len == 3 {
                image[at + 2] = 0x12;
            }
            mark_code(&mut flags, at, len);
            at += len;
        }
        for cb in 0u8..=u8::MAX {
            image[at] = 0xcb;
            image[at + 1] = cb;
            mark_code(&mut flags, at, 2);
            at += 2;
        }
        let exported = export_rgbds(&image, &flags, &GbSymbols::default()).unwrap();
        assert_eq!(exported.banks, 2);
        assert_eq!(exported.code_bytes, at - 0x0150);
        assert!(exported.source.contains("SECTION \"ROM0\", ROM0[$0000]\n"));
        assert!(
            exported
                .source
                .contains("SECTION \"ROMX_1\", ROMX[$4000], BANK[1]\n")
        );
        assert!(exported.source.contains("    stop\n"));
        assert!(exported.source.contains("    halt\n"));
        assert!(exported.source.contains("    bit 7, [hl]\n"));
        assert!(exported.source.contains("; illegal opcode $D3\n"));
    }

    #[test]
    fn applies_symbols_equates_and_filters_invalid_or_duplicate_names() {
        let mut image = vec![0xff; 3 * BANK_LEN];
        let mut flags = vec![0; image.len()];
        let bank0: &[u8] = &[
            0xcd, 0x00, 0x40, // $0150: CALL $4000 (ambiguous in 3-bank ROM -> stays numeric)
            0x3e, 0x02, // $0153: LD A, $02
            0xea, 0x00, 0x20, // $0155: LD [$2000], A (MBC write -> stays numeric)
            0xe0, 0x40, // $0158: LDH [$FF40], A -> rLCDC equate
            0xea, 0x00, 0xc0, // $015A: LD [$C000], A -> wScore equate
            0x18, 0xfe, // $015D: JR $015D -> self label
        ];
        image[0x0150..0x0150 + bank0.len()].copy_from_slice(bank0);
        for &(off, len) in &[
            (0x0150, 3),
            (0x0153, 2),
            (0x0155, 3),
            (0x0158, 2),
            (0x015a, 3),
            (0x015d, 2),
        ] {
            mark_code(&mut flags, off, len);
        }
        image[0x4000..0x4004].copy_from_slice(&[0xfa, 0x10, 0x40, 0xc9]);
        mark_code(&mut flags, 0x4000, 3);
        mark_code(&mut flags, 0x4003, 1);
        flags[0x4010] = CDL_DATA_READ;
        image[0x8000] = 0xc9;
        mark_code(&mut flags, 0x8000, 1);

        let mut symbols = GbSymbols::default();
        symbols
            .add_sidecar(
                "game.sym",
                "\
00:0150 Entry
00:0151 MidInsn
00:0153 ld
00:0155 Bad.Local
01:4000 Shared
02:4000 Shared
01:4010 Bank1Byte
00:FF40 rLCDC
00:C000 wScore
",
            )
            .unwrap();

        let exported = export_rgbds(&image, &flags, &symbols).unwrap();
        for expected in [
            "DEF wScore           EQU $C000\n",
            "DEF rLCDC            EQU $FF40\n",
            "Entry:\n",
            "    call $4000\n",
            "    ld [$2000], a\n",
            "    ldh [rLCDC], a\n",
            "    ld [wScore], a\n",
            "Code0_015D:\n    jr Code0_015D\n",
            "Shared:\n    ld a, [Bank1Byte]\n",
            "Bank1Byte:\n    db $FF\n",
            "SECTION \"ROMX_2\", ROMX[$4000], BANK[2]\n    ret\n",
        ] {
            assert!(
                exported.source.contains(expected),
                "{expected:?} missing from:\n{}",
                exported.source
            );
        }
        for forbidden in ["MidInsn", "\nld:\n", "Bad.Local"] {
            assert!(
                !exported.source.contains(forbidden),
                "{forbidden:?} unexpectedly present in:\n{}",
                exported.source
            );
        }
        assert_eq!(exported.source.matches("Shared:").count(), 1);
    }

    #[test]
    fn stops_with_nonzero_padding_and_partial_operands_preserve_bytes() {
        let mut image = vec![0x00; BANK_LEN];
        let mut flags = vec![0x00; BANK_LEN];
        image[0x0150..0x0152].copy_from_slice(&[0x10, 0x42]);
        mark_code(&mut flags, 0x0150, 2);
        // Incomplete 3-byte JP (missing CDL_OPERAND on byte 2) falls back to data.
        image[0x0152..0x0155].copy_from_slice(&[0xc3, 0x50, 0x01]);
        flags[0x0152] = CDL_CODE;
        flags[0x0153] = CDL_OPERAND;

        let exported = export_rgbds(&image, &flags, &GbSymbols::default()).unwrap();
        assert!(exported.source.contains("    db $10, $42    ; stop $42\n"));
        assert!(exported.source.contains("    db $C3, $50\n"));
    }
}
