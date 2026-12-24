// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 debugger symbols and source lines (6507, cartridge banks).
//!
//! Used in: the Atari 2600 debugger (M-A26 DBG-6, DBG-6c). The importers read the
//! text sidecars of DASM, batari Basic, ca65/ld65 (cc65), ACME and 64tass, and the
//! linked ELF file of llvm-mos. Nothing here touches an emulated bus.
//!
//! Overview
//!
//! A program's labels and source lines come from the files its assembler
//! writes next to the image. The importers turn them into [`Place`]s: where a
//! name or a source line lives on the 6507's bus, and, when the format says,
//! where its byte lives in the cartridge image. A bank-switched cartridge maps
//! several banks to one bus window, so the bus address alone names more than
//! one byte. The image offset is what tells them apart. A host that knows the
//! image offset of the byte at a program counter (the code/data logger and the
//! trace already do) asks [`A2600Symbols::resolve`] and
//! [`SourceMap::line_for`] with it.
//!
//! Places
//!
//! 1. The 6507 has 13 address lines \[1]. Every address an importer accepts,
//!    `$0000..=$FFFF`, is reduced to its low 13 bits, so `$F000`, `$D000` and
//!    `$1000` name one location. A value above `$FFFF` is not an address
//!    (DASM lists constants beside labels) and is skipped with a warning.
//! 2. Address line A12 selects the cartridge \[1]. Only symbols and rows in the
//!    cartridge window (`$1000..=$1FFF` and its mirrors) carry an image offset.
//!    Registers, RIOT RAM and cartridge RAM never do.
//! 3. The image offset is the offset of a byte in the file the assembler or
//!    linker wrote. The bank-qualified spelling of a place is `BANK:ADDRESS`,
//!    where `BANK` is the image offset divided by 4096. A mapper whose banks
//!    are not 4 KiB uses the offset itself; the divisor is a naming
//!    convention, not part of the place.
//!
//! Formats and what each yields
//!
//! 4. DASM `-s` symbol file: `name  value  (flags)`, between a banner and a
//!    footer. It holds every label and every constant, with no way to tell
//!    them apart. A local `.name` is written `scope.name`; scope `0` is the
//!    whole program unless the source uses `SUBROUTINE`, and is shown as
//!    `.name`. Values are relocated (`RORG`) bus addresses, so two banks
//!    share them. Confidence: observed on DASM 2.20.18 output \[2].
//! 5. DASM `-l` listing: `line  address  bytes  source`, where the address is
//!    the unrelocated program counter, that is the image position plus the
//!    first `ORG`. Pairing it with the symbol file gives each label its image
//!    offset (the listed address of the label, minus the lowest cartridge
//!    address the listing emits or starts at) and each emitted row its source
//!    line. The bus address of a row is its listed address plus the shift
//!    between the nearest preceding label's two addresses. A row printed with
//!    `????` or a `U` address has no address of its own. A line that starts
//!    with `-` is inside a false conditional. An assignment prints its value
//!    where bytes would be, so assignment rows are not code. A row whose
//!    bytes end in `*` shows only the first bytes; the row covers those.
//!    Confidence: observed \[2].
//! 6. batari Basic runs DASM on the assembly it generates. The listing of
//!    `game.bas.asm` carries comments of the form `;;line N;;` that name the
//!    line of `game.bas`. Rows after such a comment are reported as lines of
//!    the Basic file until the next global label. The kernel's own rows keep
//!    the generated file's lines. The numbered statement labels `.L0`, `.L1`,
//!    and so on, which carry the same mapping, are not imported as names.
//!    Confidence: observed on batari Basic 1.9 \[3].
//! 7. ld65 `--dbgfile` (version 2): tab-separated records of `key=value` pairs.
//!    A symbol's segment and value give its bus address, and the segment's
//!    output-file offset (`ooffs`) its image offset. A `line` record lists the
//!    spans it covers. Lines that a C compiler passed through (`type=1`) win
//!    over the generated assembly lines they contain. Symbols inside scopes are
//!    qualified `outer::name`; a cheap local is `parent:@name`. Imports have no
//!    value and are skipped. Confidence: observed on ca65/ld65/cc65 2.18 and a
//!    2.19 build \[4]. llvm-mos writes DWARF in an ELF, not this file (item 12).
//! 8. ACME `--symbollist` (`name = $f000`, plus a tag) and `--vicelabels`
//!    (`al C:f000 .name`) list global labels and constants. Cheap locals are
//!    not listed. The `--report` file adds line numbers and the unrelocated
//!    program counter of each row, in fixed columns, and is paired the same
//!    way as a DASM listing. Confidence: observed on ACME 0.97 \[5].
//! 9. 64tass `--labels` writes the same `name = $f000` assignments, or with
//!    `--vice-labels` the VICE form, which also lists locals as
//!    `global:local`. Its `--list` listing prints the output offset and the
//!    program counter of every row, so labels pair by exact bus address. The
//!    listing has no source line numbers, so no lines come from it. Confidence:
//!    observed on 64tass 1.59 \[6].
//! 10. A `TopEmu` text map line is `a2600 [BANK:]ADDRESS name`, in hexadecimal.
//!     A map name wins over an importer's binding for the same name.
//!
//! Export
//!
//! 11. [`export_dasm`] goes the other way: from an image, the code/data logger's
//!     flags and the symbols to DASM source that assembles back into the same
//!     bytes. Its own header is the specification.
//!
//! llvm-mos
//!
//! 12. The linker writes the program as a 32-bit little-endian ELF executable
//!     whose machine number is 0x1966 (the MOS 6502 back end), next to the
//!     image: `game.bin` comes with `game.bin.elf`. [`A2600Symbols::add_llvm_mos`]
//!     reads its symbol table and its DWARF line table. Confidence: observed on
//!     llvm-mos SDK v23.4.0 \[7].
//! 13. Symbols come from the ELF symbol table. A symbol must sit in an allocated
//!     section; absolute symbols (constants such as `__cart_rom_size`),
//!     section and file symbols and compiler-local `.L` labels are skipped.
//!     Where a typed symbol (function or object) and an untyped marker share a
//!     place, the typed one is the name shown. Values are linked addresses.
//!     Confidence: observed \[7].
//! 14. A linked address has 16 bits the 6507 sees and, above them, a segment
//!     kind. Kind 0 is fixed memory (RAM, the registers and the unbanked part
//!     of the ROM). Kind 1 is a switchable ROM bank whose number is in bits 16
//!     to 23, and kind 2 is cartridge RAM (from the link scripts; no fixture has one). The `TigerVision` 3E layout of the SDK
//!     links bank `n` at `0x01nn____`, and its debug line table uses these
//!     addresses, so a line of a banked function names its bank by itself.
//!     Confidence: observed on the SDK's 3E and 4K link scripts \[7].
//! 15. The image offset of a byte in the cartridge window (address line A12) is
//!     found from the host's layout, the image length and the bank length of
//!     its mapper, since the ELF does not say how the linker packed the image.
//!     A bank-qualified byte is bank number times bank length plus its offset in
//!     the window modulo the bank length. A fixed byte of a program with banks
//!     is in the last bank, and of one without banks at its window offset
//!     modulo the image length (`$F000` is offset 0 of a 4 KiB or a 2 KiB
//!     image). Confidence: observed for the SDK's 4K and 3E images, whose
//!     images are the linker's flat output; assumed for other mappers.
//! 16. The line table has one row per statement start of a function section.
//!     A row covers the bytes up to the next statement row, rows of one line
//!     that touch are one row, and a row that is not a statement start is part
//!     of the row before it. A row outside ROM (a discarded function has
//!     address 0) is skipped. A file under the compilation directory is named
//!     relative to it. A line table that cannot be read is a warning; the names
//!     still load.
//!
//! Known unknowns
//!
//! - None recorded as numbered unknowns (the A26 block U-1400..U-1459 is full).
//!   Open question: how another llvm-mos mapper (anything but the SDK's 4K and
//!   3E) packs its ROM image. Item 15 is the rule for those two; an image that
//!   a different link script lays out differently gets wrong image offsets, and
//!   so wrong bank names, until its rule is added.
//!
//! References
//!
//! - \[1] `TopEmu` Atari 2600 bus model: `crates/top-session/src/debug/a2600.rs`
//!   (`BUS_MASK`, `mirror`).
//! - \[2] DASM 2.20.18, <https://dasm-assembler.github.io/>; fixtures in
//!   `crates/top-probe/tests/fixtures/a2600/dasm`.
//! - \[3] batari Basic 1.9, <https://github.com/batari-basic/batari-Basic>;
//!   fixtures in `crates/top-probe/tests/fixtures/a2600/bb`.
//! - \[4] cc65 `ld65` users guide, `--dbgfile`,
//!   <https://cc65.github.io/doc/ld65.html>; fixtures in
//!   `crates/top-probe/tests/fixtures/a2600/{ca65,cc65}`.
//! - \[5] ACME 0.97, <https://sourceforge.net/projects/acme-crossass/>;
//!   fixtures in `crates/top-probe/tests/fixtures/a2600/acme`.
//! - \[6] 64tass 1.59, <https://tass64.sourceforge.net/>; fixtures in
//!   `crates/top-probe/tests/fixtures/a2600/tass`.
//! - \[7] llvm-mos SDK v23.4.0, <https://llvm-mos.org/>; its Atari 2600 link
//!   scripts and `llvm-readelf` / `llvm-dwarfdump` output on our own sources;
//!   fixtures in `crates/top-probe/tests/fixtures/a2600/llvm-mos`.

pub mod a7800;
mod acme;
mod ca65;
pub(crate) mod dasm;
mod export;
mod labels;
pub(crate) mod listing;
pub(crate) mod llvm_mos;
mod source;
mod tass;

use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::{String, ToString},
    vec::Vec,
};
pub use export::{CDL_CODE, CDL_DATA_READ, CDL_DATA_WRITE, CDL_OPERAND, Export, export_dasm};
use source::RawRow;
pub use source::SourceMap;

/// The 6507 drives 13 address lines.
pub const BUS_MASK: u32 = 0x1fff;
/// Address line A12: the cartridge.
const WINDOW: u32 = 0x1000;
/// Bytes of a 4 KiB bank, for [`Place::bank`].
const BANK_BYTES: u32 = 4096;
/// The longest distance from a symbol that still names an address.
const MAX_OFFSET: u32 = 0x1000;
const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_SYMBOLS: usize = 65_536;
const MAX_ROWS: usize = 262_144;
const MAX_FILES: usize = 4096;

/// Digits only, at most eight.
fn hex(field: &str) -> Option<u32> {
    if field.is_empty() || field.len() > 8 || !field.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(field, 16).ok()
}

/// Where a symbol or a source row lives.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Place {
    /// The 13-bit bus address.
    pub address: u16,
    /// Offset of the byte in the cartridge image, when the format says.
    pub image: Option<u32>,
}

impl Place {
    /// A place at `address`, reduced to the 6507's 13 address lines.
    #[must_use]
    #[allow(clippy::cast_possible_truncation, reason = "masked to 13 bits")]
    pub const fn new(address: u32, image: Option<u32>) -> Self {
        Self {
            address: (address & BUS_MASK) as u16,
            image,
        }
    }

    /// The 4 KiB bank of the image offset.
    #[must_use]
    pub const fn bank(self) -> Option<u32> {
        match self.image {
            Some(image) => Some(image / BANK_BYTES),
            None => None,
        }
    }
}

/// The image offset of the byte at bus address `address` in ROM bank `bank` of a
/// cartridge whose banks are `bank_len` bytes: what a host that knows the bank a
/// byte was fetched from asks [`A2600Symbols::resolve`] with. A `bank_len` of zero
/// is one byte.
#[must_use]
pub fn image_offset(bank: u32, bank_len: u32, address: u32) -> u32 {
    let bank_len = bank_len.max(1);
    bank.saturating_mul(bank_len)
        .saturating_add((address & BUS_MASK) % bank_len)
}

/// How a cartridge image is cut into banks, which an ELF file does not say. The
/// host knows it from the mapper.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ImageLayout {
    /// Bytes of the whole image.
    pub image_len: u32,
    /// Bytes of one ROM bank, in the numbering of [`image_offset`]. For an
    /// unbanked cartridge, the image length.
    pub bank_len: u32,
}

/// Whether `bytes` are a linked ELF file of the llvm-mos (MOS 6502) back end, for
/// [`A2600Symbols::add_llvm_mos`].
#[must_use]
pub fn is_llvm_mos_elf(bytes: &[u8]) -> bool {
    llvm_mos::is_elf(bytes)
}

/// How many cartridge symbols of `symbols` (a DASM symbol file, or an ACME or
/// 64tass label file) `listing` does not mention, so that they would have no
/// bank. Zero is a complete pairing. `None` when either text is not a file the
/// importers read, or the two are not of one assembler. A host with several
/// listings beside one symbol file keeps the one with the fewest.
#[must_use]
pub fn unpaired_symbols(symbols: &str, listing: &str) -> Option<usize> {
    let (named, listed) = if dasm::is_symbol_file(symbols) {
        if !dasm::is_listing(listing) {
            return None;
        }
        let (mut named, _) = dasm::symbols(symbols).ok()?;
        let listed = dasm::listing(listing).ok()?;
        if listed.basic {
            named.retain(|symbol| !dasm::is_statement_label(&symbol.name));
        }
        (named, listed)
    } else {
        let format = labels::detect(symbols)?;
        let (named, _) = labels::parse(symbols, format).ok()?;
        let listed = if acme::is_report(listing) {
            acme::report(listing)
        } else if tass::is_listing(listing) {
            tass::listing(listing)
        } else {
            return None;
        };
        (named, listed.ok()?)
    };
    Some(listed.place(named).2)
}

#[derive(Clone, Debug)]
struct Entry {
    name: String,
    place: Place,
    origin: String,
}

/// A name and where it lives.
#[derive(Clone, Copy, Debug)]
pub struct Symbol<'a> {
    pub name: &'a str,
    pub place: Place,
    /// The file the name came from.
    pub origin: &'a str,
}

/// The kind of file a host has in front of it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sidecar {
    /// A `TopEmu` text map: [`A2600Symbols::add_map`].
    Map,
    /// A DASM symbol file: [`A2600Symbols::add_dasm`].
    DasmSymbols,
    /// A DASM listing, the companion of a DASM symbol file.
    DasmListing,
    /// An ld65 debug info file: [`A2600Symbols::add_ca65`].
    Ca65DebugInfo,
    /// An ACME or 64tass label file: [`A2600Symbols::add_labels`].
    Labels,
    /// An ACME report, the companion of a label file.
    AcmeReport,
    /// A 64tass listing, the companion of a label file.
    TassListing,
}

/// Classify a sidecar by its text.
///
/// A text map is recognised by its first line that is not blank or a `#`
/// comment, which is what [`A2600Symbols::add_map`] skips. A `;` line is the
/// banner of an ACME report or a 64tass listing and a comment of a label file,
/// never part of a map, so it does not hide the lines after it.
#[must_use]
pub fn detect(text: &str) -> Option<Sidecar> {
    let first = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'));
    if first.is_some_and(|line| line.starts_with("a2600 ")) {
        Some(Sidecar::Map)
    } else if ca65::is_debug_info(text) {
        Some(Sidecar::Ca65DebugInfo)
    } else if dasm::is_listing(text) {
        Some(Sidecar::DasmListing)
    } else if acme::is_report(text) {
        Some(Sidecar::AcmeReport)
    } else if tass::is_listing(text) {
        Some(Sidecar::TassListing)
    } else if dasm::is_symbol_file(text) {
        Some(Sidecar::DasmSymbols)
    } else if labels::detect(text).is_some() {
        Some(Sidecar::Labels)
    } else {
        None
    }
}

/// Names and source lines of one Atari 2600 program.
///
/// A name can alias an address. At an address the first imported name is
/// displayed. A name that means two places cannot be looked up.
#[derive(Clone, Debug, Default)]
pub struct A2600Symbols {
    entries: Vec<Entry>,
    names: BTreeMap<String, Vec<usize>>,
    /// Entries with an image offset, by offset.
    by_image: BTreeMap<u32, Vec<usize>>,
    /// Entries without one, by bus address.
    by_bus: BTreeMap<u16, Vec<usize>>,
    /// Names a text map defined, with the map's file.
    authored: BTreeMap<String, (Place, String)>,
    source: SourceMap,
}

impl A2600Symbols {
    /// All symbols, in name order.
    pub fn entries(&self) -> impl Iterator<Item = Symbol<'_>> {
        self.names.values().flatten().map(|&id| {
            let entry = &self.entries[id];
            Symbol {
                name: &entry.name,
                place: entry.place,
                origin: &entry.origin,
            }
        })
    }

    /// The place of a name that means exactly one.
    #[must_use]
    pub fn lookup(&self, name: &str) -> Option<Place> {
        match self.names.get(name)?.as_slice() {
            [only] => Some(self.entries[*only].place),
            _ => None,
        }
    }

    /// Every place a name means.
    pub fn places(&self, name: &str) -> impl Iterator<Item = Place> {
        self.names
            .get(name)
            .into_iter()
            .flatten()
            .map(|&id| self.entries[id].place)
    }

    /// The nearest name at or before a program counter, and the distance.
    /// `image` is the image offset of the byte there, when the caller knows it.
    /// Without it, a cartridge address is named only by symbols that carry no
    /// bank. A name never reaches across the cartridge boundary or farther
    /// than 4 KiB.
    #[must_use]
    pub fn resolve(&self, address: u32, image: Option<u32>) -> Option<(&str, u32)> {
        let address = address & BUS_MASK;
        if address & WINDOW != 0
            && let Some(image) = image
            && let Some((&at, ids)) = self.by_image.range(..=image).next_back()
            && image - at < MAX_OFFSET
        {
            return Some((&self.entries[ids[0]].name, image - at));
        }
        let (&at, ids) = self
            .by_bus
            .range(..=Place::new(address, None).address)
            .next_back()?;
        let at = u32::from(at);
        (at & WINDOW == address & WINDOW && address - at < MAX_OFFSET)
            .then(|| (self.entries[ids[0]].name.as_str(), address - at))
    }

    /// The source rows.
    #[must_use]
    pub fn source(&self) -> &SourceMap {
        &self.source
    }

    /// The source rows, for a host to record the text of the files they name.
    pub fn source_mut(&mut self) -> &mut SourceMap {
        &mut self.source
    }

    /// Whether nothing has been imported: no name and no source row.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && !self.source.has_data()
    }

    /// Import a `TopEmu` text map.
    ///
    /// # Errors
    /// Malformed lines, a bank outside the cartridge window, and duplicate names.
    pub fn add_map(&mut self, file: &str, text: &str) -> Result<Vec<String>, String> {
        let mut pending = Vec::new();
        let mut seen = BTreeSet::new();
        for (index, line) in text.lines().enumerate() {
            let error = |message: &str| format!("{file}:{}: {message}", index + 1);
            let mut fields = line.split('#').next().unwrap_or("").split_whitespace();
            let Some(tag) = fields.next() else { continue };
            if tag != "a2600" {
                return Err(error("unknown CPU"));
            }
            let value = fields.next().ok_or_else(|| error("missing address"))?;
            let (bank, address) = value
                .split_once(':')
                .map_or((None, value), |(bank, address)| (Some(bank), address));
            let address = hex(address)
                .filter(|&address| address <= 0xffff)
                .ok_or_else(|| error("invalid address"))?;
            let image = match bank {
                None => None,
                Some(bank) => {
                    let bank = hex(bank)
                        .filter(|&bank| bank < 0x1000)
                        .ok_or_else(|| error("invalid bank"))?;
                    if address & WINDOW == 0 {
                        return Err(error("a bank needs an address in the cartridge window"));
                    }
                    Some(bank * BANK_BYTES + (address & (BANK_BYTES - 1)))
                }
            };
            let name = fields.next().ok_or_else(|| error("missing label"))?;
            if fields.next().is_some() {
                return Err(error("unexpected text after label"));
            }
            if self.names.contains_key(name) || !seen.insert(name) {
                return Err(error("duplicate name"));
            }
            pending.push((name, Place::new(address, image)));
        }
        for (name, place) in pending {
            self.authored.insert(name.into(), (place, file.into()));
            self.insert(name.into(), place, file);
        }
        Ok(Vec::new())
    }

    /// Import a DASM symbol file and, when given, its listing. The listing
    /// tells which bank each cartridge label is in and supplies the source
    /// lines. A listing of a batari Basic program reports the lines of the
    /// Basic source.
    ///
    /// # Errors
    /// Unrecognized or malformed files and debugger size limits.
    pub fn add_dasm(
        &mut self,
        file: &str,
        symbols: &str,
        listing: Option<(&str, &str)>,
    ) -> Result<Vec<String>, String> {
        if !dasm::is_symbol_file(symbols) {
            return Err(format!("{file}: not a DASM symbol file"));
        }
        let (mut named, skipped) =
            dasm::symbols(symbols).map_err(|error| format!("{file}: {error}"))?;
        let listed = match listing {
            None => None,
            Some((name, text)) => {
                if !dasm::is_listing(text) {
                    return Err(format!("{name}: not a DASM listing"));
                }
                let parsed = if self.source.full_bus {
                    dasm::relocated_listing(text)
                } else {
                    dasm::listing(text)
                };
                Some(parsed.map_err(|error| format!("{name}: {error}"))?)
            }
        };
        if !self.source.full_bus && listed.as_ref().is_some_and(|listed| listed.basic) {
            named.retain(|symbol| !dasm::is_statement_label(&symbol.name));
        }
        self.import(file, named, skipped, listed)
    }

    /// Import an ACME or 64tass label file and, when given, a listing: the
    /// ACME report, or the 64tass listing. A listing gives each cartridge
    /// label its bank. The ACME report also gives source lines.
    ///
    /// # Errors
    /// Unrecognized or malformed files and debugger size limits.
    pub fn add_labels(
        &mut self,
        file: &str,
        text: &str,
        listing: Option<(&str, &str)>,
    ) -> Result<Vec<String>, String> {
        let format = labels::detect(text).ok_or_else(|| format!("{file}: unknown label format"))?;
        let (named, skipped) =
            labels::parse(text, format).map_err(|error| format!("{file}: {error}"))?;
        let listed = match listing {
            None => None,
            Some((name, text)) => {
                let parsed = if acme::is_report(text) {
                    acme::report(text)
                } else if tass::is_listing(text) {
                    tass::listing(text)
                } else {
                    Err("not an ACME report or a 64tass listing".to_string())
                };
                Some(parsed.map_err(|error| format!("{name}: {error}"))?)
            }
        };
        self.import(file, named, skipped, listed)
    }

    /// Import an ld65 debug info file (version 2).
    ///
    /// # Errors
    /// Unrecognized or malformed files and debugger size limits.
    pub fn add_ca65(&mut self, file: &str, text: &str) -> Result<Vec<String>, String> {
        if !ca65::is_debug_info(text) {
            return Err(format!("{file}: not an ld65 debug info file"));
        }
        let ca65::Parsed {
            symbols,
            rows,
            skipped,
        } = ca65::parse(text).map_err(|error| format!("{file}: {error}"))?;
        let mut warnings = BTreeSet::new();
        skipped_warning(&mut warnings, file, skipped);
        self.commit(file, symbols, rows, warnings)
    }

    /// Import a linked llvm-mos ELF file: its symbol table and its DWARF line
    /// table, with image offsets from `layout`.
    ///
    /// # Errors
    /// Files that are no llvm-mos ELF, malformed ELF data and debugger size limits.
    /// A line table that cannot be read is a warning, and the names still load.
    pub fn add_llvm_mos(
        &mut self,
        file: &str,
        bytes: &[u8],
        layout: ImageLayout,
    ) -> Result<Vec<String>, String> {
        let llvm_mos::Parsed {
            symbols,
            rows,
            warnings,
        } = llvm_mos::parse(bytes, layout).map_err(|error| format!("{file}: {error}"))?;
        let warnings = warnings
            .into_iter()
            .map(|warning| format!("{file}: {warning}"))
            .collect();
        self.commit(file, symbols, rows, warnings)
    }

    fn import(
        &mut self,
        file: &str,
        named: Vec<listing::Named>,
        skipped: usize,
        listed: Option<listing::Listing>,
    ) -> Result<Vec<String>, String> {
        let mut warnings = BTreeSet::new();
        skipped_warning(&mut warnings, file, skipped);
        let (symbols, rows) = match listed {
            Some(listed) => {
                let (symbols, rows, missing) = if self.source.full_bus {
                    a7800::place_listing(listed, named)
                } else {
                    listed.place(named)
                };
                if missing != 0 {
                    warnings.insert(format!(
                        "{file}: {missing} cartridge symbols are not in the listing and have no bank"
                    ));
                }
                (symbols, rows)
            }
            None => (
                named
                    .into_iter()
                    .map(|symbol| {
                        let place = if self.source.full_bus {
                            a7800::place(symbol.bus, None)
                        } else {
                            Place::new(symbol.bus, None)
                        };
                        (symbol.name, place)
                    })
                    .collect(),
                Vec::new(),
            ),
        };
        self.commit(file, symbols, rows, warnings)
    }

    /// Add everything or nothing.
    fn commit(
        &mut self,
        file: &str,
        symbols: Vec<(String, Place)>,
        rows: Vec<RawRow>,
        mut warnings: BTreeSet<String>,
    ) -> Result<Vec<String>, String> {
        if self.entries.len() + symbols.len() > MAX_SYMBOLS {
            return Err(format!("{file}: too many symbols"));
        }
        self.source
            .append(rows)
            .map_err(|error| format!("{file}: {error}"))?;
        for (name, place) in symbols {
            if let Some((authored, map)) = self.authored.get(&name) {
                if authored.address != place.address {
                    warnings.insert(format!(
                        "{file}: {name} at ${:X} conflicts with {map} at ${:X}",
                        place.address, authored.address
                    ));
                }
                continue;
            }
            self.insert(name, place, file);
        }
        Ok(warnings.into_iter().collect())
    }

    fn insert(&mut self, name: String, place: Place, origin: &str) {
        let known = self.names.get(&name);
        if known.is_some_and(|ids| ids.iter().any(|&id| self.entries[id].place == place)) {
            return;
        }
        let id = self.entries.len();
        match place.image {
            Some(image) => self.by_image.entry(image).or_default().push(id),
            None => self.by_bus.entry(place.address).or_default().push(id),
        }
        self.names.entry(name.clone()).or_default().push(id);
        self.entries.push(Entry {
            name,
            place,
            origin: origin.into(),
        });
    }
}

fn skipped_warning(warnings: &mut BTreeSet<String>, file: &str, skipped: usize) {
    if skipped != 0 {
        warnings.insert(format!(
            "{file}: {skipped} values above $FFFF are not addresses and were skipped"
        ));
    }
}
