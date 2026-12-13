// SPDX-License-Identifier: MPL-2.0
//! Cheat code decoding and the deterministic patch engine.
//!
//! # Overview
//! A cheat device of the period does one of two things. A Game Genie sits
//! between the console and the cartridge and substitutes bytes on ROM
//! reads that match an address (and, on the 8-bit device, an expected
//! "compare" byte). A Pro Action Replay (PAR) writes chosen RAM bytes again
//! on every field, so a game cannot overwrite them for long. This crate
//! decodes the public code formats for the Mega Drive family and the
//! Master System family into plain patches, and applies those patches at
//! two fixed points chosen by the session layer:
//!
//! * ROM patches are consulted on the cartridge read path
//!   (`Patches::rom_word` / `Patches::rom_byte`). The cartridge holds an
//!   empty patch set by default and the read path tests that set with one
//!   branch, so a session with no cheats enabled pays no lookup.
//! * RAM patches are written once per field, at the start of the field,
//!   before the guest runs (`Patches::ram_writes`). The session applies
//!   them through the same page-import barrier it uses for host memory
//!   mirrors, so state hashing, rewind and run-ahead see ordinary RAM.
//!
//! # State, rewind, run-ahead and replays
//! Cheats are session state, never savestate state. Nothing in this crate
//! is serialized into a state image, so no savestate identity changes. A
//! loaded state restores guest RAM and the session then reapplies the
//! currently enabled RAM patches on the next field; ROM patches are a
//! read overlay and are unaffected by loads. Rewind restores earlier RAM
//! and the next retained field reapplies the current list, which is the
//! same behaviour as the physical PAR hardware. Run-ahead fields are
//! speculative: RAM patches apply inside them exactly as in retained
//! fields, and the discarded speculation discards the writes with it.
//! A replay or movie recorded with cheats enabled only reproduces with
//! the same cheat list enabled; cheats are recorded in session state by
//! the frontend, as the games index requires ("record enabled codes in
//! session state"), and the integrity report counts applied RAM writes
//! as outside writes, so a cheated run never claims stock integrity.
//!
//! # Code formats
//! * Mega Drive Game Genie: eight symbols `XXXX-XXXX` over the alphabet
//!   `ABCDEFGHJKLMNPRSTVWXYZ0123456789`, five bits each. The forty bits
//!   are a fixed permutation of a 24-bit address and a 16-bit replacement
//!   word. There is no compare byte.
//! * Master System / Game Gear Game Genie: six or nine hex digits
//!   `ABC-DEF` / `ABC-DEF-GHI`. `AB` is the replacement byte, `CDE` the
//!   low twelve address bits, `F` the high address nibble exclusive-ored
//!   with `0xF`. The optional `G..I` group carries the compare byte in
//!   digits `G` and `I`: the byte `(G << 4) | I` rotated right by two and
//!   exclusive-ored
//!   with `0xBA`. Digit `H` is a check ("cloak") nibble; it is parsed
//!   but not enforced (see unknowns).
//! * Master System / Game Gear PAR: eight hex digits `00AAAAVV`. The
//!   first byte is ignored, `AAAA` is a Z80 address, `VV` the byte
//!   written there every field.
//! * Mega Drive PAR and raw codes on any system: `ADDRESS:VALUE` in hex
//!   (an `=` separator is also accepted). A two-digit value writes one
//!   RAM byte; a four-digit value writes one RAM word (big-endian on the
//!   Mega Drive, little-endian on the Master System).
//!
//! # Quirks
//! 1. Mega Drive Game Genie patches a whole aligned 16-bit word. The
//!    code address is a cartridge address; a patch outside the mapped
//!    ROM window simply never matches a read.
//! 2. Master System Game Genie addresses are Z80 logical addresses. A
//!    patch matches a ROM read only when the compare byte, if the code
//!    carries one, equals the byte the cartridge would have driven.
//!    This is how the hardware avoids patching the wrong ROM bank.
//! 3. RAM patches with an address outside RAM are accepted at decode
//!    time and ignored by the applier, mirroring a PAR writing to a
//!    decoded-but-absent address. The frontend validates ranges for
//!    display before enabling a code.
//!
//! # Known unknowns
//! * The exact cloak-nibble rule for the 8-bit Game Genie check digit
//!   `H` is described inconsistently in public notes, so this crate does
//!   not reject a code whose check digit does not match any published
//!   rule. The compare byte itself is unaffected.
//! * Encrypted Mega Drive PAR codes (a later Datel variant) are not
//!   decoded; only the raw address:value form is. The games index stores
//!   codes as opaque strings, so such a code fails validation with a
//!   clear message instead of applying wrongly.
//!
//! # References
//! * B. Westley, "lamp.c" header (1993), westley.org/hqx/lamp.c: the
//!   Mega Drive Game Genie bit permutation and the worked example
//!   `SCRA-BJX0` = address `0x009C76`, value `0x5478`.
//! * "How the Game Genie Worked", cheatarcade.com: independent statement
//!   of the same Mega Drive example and alphabet.
//! * SMS Power development wiki, "Game Genie" and "Pro Action Replay"
//!   pages: the 8-bit code layout, address formula and PAR layout.
//! * Pan Docs (gbdev), "Gamegenie/Shark Cheats": the shared 8-bit
//!   Game Genie digit layout and compare-byte rotation and XOR mask.
//! * Tower-of-Power/games, `cheats/README.md` and
//!   `schema/cheats-v1.schema.json`: the index code kinds
//!   (`game-genie`, `par`, `ram`) and the `ADDRESS:VALUE` raw example.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec::Vec;
use core::fmt;

/// The console family a code was written for. The 32X and Mega CD use
/// [`System::MegaDrive`] for codes that address Mega Drive memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum System {
    MegaDrive,
    MasterSystem,
}

/// A code kind, named as the games index names it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    GameGenie,
    Par,
    Ram,
}

impl Kind {
    /// The games-index string for this kind.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::GameGenie => "game-genie",
            Self::Par => "par",
            Self::Ram => "ram",
        }
    }

    /// Parse a games-index kind string.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "game-genie" => Some(Self::GameGenie),
            "par" => Some(Self::Par),
            "ram" => Some(Self::Ram),
            _ => None,
        }
    }
}

/// One decoded patch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Patch {
    /// Replace the 16-bit word read from ROM `address` (Mega Drive).
    RomWord { address: u32, value: u16 },
    /// Replace the byte read from ROM `address` (Master System). The
    /// patch applies only when `compare` is `None` or equals the byte
    /// the cartridge would have driven.
    RomByte {
        address: u32,
        value: u8,
        compare: Option<u8>,
    },
    /// Write one byte to RAM `address` every field.
    RamByte { address: u32, value: u8 },
    /// Write one 16-bit word to RAM `address` every field, in the
    /// system's native byte order.
    RamWord { address: u32, value: u16 },
}

/// Why a code could not be decoded. Messages are written for display
/// beside the code entry field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DecodeError {
    Empty,
    WrongLength,
    BadCharacter(char),
    BadHexDigit(char),
    MissingSeparator,
    AddressTooWide,
    ValueTooWide,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("Enter a code."),
            Self::WrongLength => f.write_str("The code has the wrong number of characters."),
            Self::BadCharacter(c) => {
                write!(f, "The character '{c}' is not used by this code format.")
            }
            Self::BadHexDigit(c) => write!(f, "The character '{c}' is not a hex digit."),
            Self::MissingSeparator => {
                f.write_str("Write the code as ADDRESS:VALUE, for example FF0000:00FF.")
            }
            Self::AddressTooWide => f.write_str("The address has too many digits."),
            Self::ValueTooWide => {
                f.write_str("The value must be two digits (byte) or four digits (word).")
            }
        }
    }
}

/// The alphabet of Mega Drive Game Genie codes, in value order.
const MD_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPRSTVWXYZ0123456789";

/// Names of the forty code bits in code order (most significant bit of
/// each symbol first). Uppercase names are address bits, in the order
/// `A` (most significant) to `X`; lowercase names are data bits, `a` to
/// `p`. This is the published permutation; see the module references.
const MD_BIT_NAMES: &[u8; 40] = b"ijklmnopIJKLMNOPABCDEFGHdefghabcQRSTUVWX";

/// Decode one code for `system` written in the `kind` format.
///
/// # Errors
/// Returns a displayable error for any malformed code.
pub fn decode(system: System, kind: Kind, code: &str) -> Result<Patch, DecodeError> {
    let code = code.trim();
    if code.is_empty() {
        return Err(DecodeError::Empty);
    }
    match (system, kind) {
        (System::MegaDrive, Kind::GameGenie) => decode_md_game_genie(code),
        (System::MasterSystem, Kind::GameGenie) => decode_sms_game_genie(code),
        (System::MasterSystem, Kind::Par) => decode_sms_par(code),
        // Mega Drive PAR codes are published in the raw
        // address:value form, so both kinds share the raw decoder.
        (System::MegaDrive, Kind::Par) | (_, Kind::Ram) => decode_raw(code, 6),
    }
}

fn decode_md_game_genie(code: &str) -> Result<Patch, DecodeError> {
    let mut named = [(0u8, 0u8); 40];
    let mut count = 0usize;
    for c in code.chars() {
        if c == '-' || c.is_whitespace() {
            continue;
        }
        let upper = c.to_ascii_uppercase();
        let Some(value) = MD_ALPHABET
            .iter()
            .position(|&symbol| char::from(symbol) == upper)
        else {
            return Err(DecodeError::BadCharacter(c));
        };
        if count >= 8 {
            return Err(DecodeError::WrongLength);
        }
        let value = u8::try_from(value).unwrap_or(0);
        for step in 0..5 {
            named[count * 5 + step] = (MD_BIT_NAMES[count * 5 + step], value >> (4 - step) & 1);
        }
        count += 1;
    }
    if count != 8 {
        return Err(DecodeError::WrongLength);
    }
    let bit = |name: u8| -> u32 {
        u32::from(
            named
                .iter()
                .find(|(n, _)| *n == name)
                .map_or(0, |(_, b)| *b),
        )
    };
    let mut address = 0u32;
    for name in b"ABCDEFGHIJKLMNOPQRSTUVWX" {
        address = address << 1 | bit(*name);
    }
    let mut value = 0u32;
    for name in b"abcdefghijklmnop" {
        value = value << 1 | bit(*name);
    }
    Ok(Patch::RomWord {
        address,
        value: u16::try_from(value).unwrap_or(0),
    })
}

fn hex_digits(code: &str) -> Result<[u8; 9], DecodeError> {
    let mut digits = [0u8; 9];
    let mut count = 0usize;
    for c in code.chars() {
        if c == '-' || c.is_whitespace() {
            continue;
        }
        if count >= 9 {
            return Err(DecodeError::WrongLength);
        }
        digits[count] = c.to_digit(16).map_or_else(
            || Err(DecodeError::BadHexDigit(c)),
            |v| Ok(u8::try_from(v).unwrap_or(0)),
        )?;
        count += 1;
    }
    if count != 6 && count != 9 {
        return Err(DecodeError::WrongLength);
    }
    // Short codes carry no compare. The caller checks the length.
    Ok(digits)
}

fn decode_sms_game_genie(code: &str) -> Result<Patch, DecodeError> {
    let digit_count = code
        .chars()
        .filter(|c| *c != '-' && !c.is_whitespace())
        .count();
    let digits = hex_digits(code)?;
    let value = digits[0] << 4 | digits[1];
    let low = u32::from(digits[2]) << 8 | u32::from(digits[3]) << 4 | u32::from(digits[4]);
    let address = low | u32::from(digits[5] ^ 0xF) << 12;
    let compare = if digit_count == 9 {
        let packed = digits[6] << 4 | digits[8];
        Some(packed.rotate_right(2) ^ 0xBA)
    } else {
        None
    };
    Ok(Patch::RomByte {
        address,
        value,
        compare,
    })
}

fn decode_sms_par(code: &str) -> Result<Patch, DecodeError> {
    let mut digits = [0u8; 8];
    let mut count = 0usize;
    for c in code.chars() {
        if c == '-' || c.is_whitespace() {
            continue;
        }
        if count >= 8 {
            return Err(DecodeError::WrongLength);
        }
        digits[count] = c.to_digit(16).map_or_else(
            || Err(DecodeError::BadHexDigit(c)),
            |v| Ok(u8::try_from(v).unwrap_or(0)),
        )?;
        count += 1;
    }
    if count != 8 {
        return Err(DecodeError::WrongLength);
    }
    let address = u32::from(digits[2]) << 12
        | u32::from(digits[3]) << 8
        | u32::from(digits[4]) << 4
        | u32::from(digits[5]);
    Ok(Patch::RamByte {
        address,
        value: digits[6] << 4 | digits[7],
    })
}

fn decode_raw(code: &str, max_address_digits: usize) -> Result<Patch, DecodeError> {
    let (address, value) = code
        .split_once([':', '='])
        .ok_or(DecodeError::MissingSeparator)?;
    let parse = |text: &str| -> Result<u32, DecodeError> {
        let text = text.trim().strip_prefix("0x").unwrap_or(text.trim());
        if text.is_empty() {
            return Err(DecodeError::WrongLength);
        }
        let mut value: u32 = 0;
        for c in text.chars() {
            let digit = c.to_digit(16).ok_or(DecodeError::BadHexDigit(c))?;
            value = value
                .checked_mul(16)
                .and_then(|v| v.checked_add(digit))
                .ok_or(DecodeError::AddressTooWide)?;
        }
        Ok(value)
    };
    let address_text = address.trim().strip_prefix("0x").unwrap_or(address.trim());
    let value_text = value.trim().strip_prefix("0x").unwrap_or(value.trim());
    if address_text.len() > max_address_digits {
        return Err(DecodeError::AddressTooWide);
    }
    let address = parse(address)?;
    let value = parse(value)?;
    match value_text.len() {
        1..=2 => Ok(Patch::RamByte {
            address,
            value: u8::try_from(value).map_err(|_| DecodeError::ValueTooWide)?,
        }),
        3..=4 => Ok(Patch::RamWord {
            address,
            value: u16::try_from(value).map_err(|_| DecodeError::ValueTooWide)?,
        }),
        _ => Err(DecodeError::ValueTooWide),
    }
}

/// A named code as the user keeps it: the original text plus its enable
/// flag. The patch is decoded from the text on demand, so the stored
/// form stays exactly what the user typed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserCheat {
    pub name: alloc::string::String,
    pub kind: Kind,
    pub code: alloc::string::String,
    pub enabled: bool,
}

/// The enabled patches of one session, split by application point.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Patches {
    rom_words: Vec<(u32, u16)>,
    rom_bytes: Vec<(u32, u8, Option<u8>)>,
    ram: Vec<Patch>,
}

impl Patches {
    /// An empty set. Sessions start here and pay nothing for it.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Build the enabled set from decoded patches in list order. Later
    /// patches win over earlier ones at the same ROM address.
    #[must_use]
    pub fn from_patches(patches: impl IntoIterator<Item = Patch>) -> Self {
        let mut set = Self::new();
        for patch in patches {
            match patch {
                Patch::RomWord { address, value } => set.rom_words.push((address, value)),
                Patch::RomByte {
                    address,
                    value,
                    compare,
                } => set.rom_bytes.push((address, value, compare)),
                ram @ (Patch::RamByte { .. } | Patch::RamWord { .. }) => set.ram.push(ram),
            }
        }
        set
    }

    /// True when nothing is enabled. The hot paths test this first and
    /// skip every lookup when it is true.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rom_words.is_empty() && self.rom_bytes.is_empty() && self.ram.is_empty()
    }

    /// True when no ROM patch can match a cartridge read.
    #[must_use]
    pub fn rom_is_empty(&self) -> bool {
        self.rom_words.is_empty() && self.rom_bytes.is_empty()
    }

    /// The replacement word for a ROM read at `address`, if a patch
    /// targets it. Call only when [`Self::rom_is_empty`] is false.
    #[must_use]
    pub fn rom_word(&self, address: u32) -> Option<u16> {
        self.rom_words
            .iter()
            .rev()
            .find(|(target, _)| *target == address)
            .map(|(_, value)| *value)
    }

    /// The replacement byte for a ROM read at `address`, if a patch
    /// targets it and its compare byte matches `current`.
    #[must_use]
    pub fn rom_byte(&self, address: u32, current: u8) -> Option<u8> {
        self.rom_bytes
            .iter()
            .rev()
            .find(|(target, _, compare)| {
                *target == address && compare.is_none_or(|expected| expected == current)
            })
            .map(|(_, value, _)| *value)
    }

    /// The RAM writes for one field, in list order.
    #[must_use]
    pub fn ram_writes(&self) -> &[Patch] {
        &self.ram
    }
}

/// A guest memory the engine can write, in the system's own addressing.
pub trait Memory {
    /// Write one byte at a system address. Addresses outside RAM are
    /// ignored by the implementation.
    fn write_byte(&mut self, address: u32, value: u8);
}

/// Apply one field of RAM patches to `memory`. Word writes use the
/// system's native byte order.
pub fn apply_ram(system: System, patches: &Patches, memory: &mut impl Memory) {
    for patch in patches.ram_writes() {
        match *patch {
            Patch::RamByte { address, value } => memory.write_byte(address, value),
            Patch::RamWord { address, value } => {
                let bytes = match system {
                    System::MegaDrive => value.to_be_bytes(),
                    System::MasterSystem => value.to_le_bytes(),
                };
                memory.write_byte(address, bytes[0]);
                memory.write_byte(address.wrapping_add(1), bytes[1]);
            }
            Patch::RomWord { .. } | Patch::RomByte { .. } => {}
        }
    }
}
