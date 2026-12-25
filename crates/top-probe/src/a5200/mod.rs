// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 debugger symbols and source lines (SALLY, cartridge banks).
//!
//! Used in: the Atari 5200 debugger (M-A52 DBG-7). The importers read the text
//! sidecars of MADS, xasm, `ATasm`, DASM and ca65/ld65 (cc65), and the linked
//! ELF files of llvm-mos. Nothing here touches an emulated bus. Source-level
//! stepping and breakpoints are in the session (`top_session`, `a5200/symbols.rs`).
//!
//! Places
//!
//! 1. A [`Place`] is a 16-bit bus address, an assembler bank and, when the
//!    format says where the byte lies in the output file, an image offset. The
//!    cartridge window is `$4000..=$BFFF` \[1]; only addresses in it carry an
//!    image offset.
//! 2. An assembler bank is the number MADS writes beside a label or a row
//!    (its virtual bank). It is not a cartridge bank number: MADS does not say
//!    how one maps to the other. Bank 0 is the default, and a lookup in another
//!    bank falls back to it.
//! 3. An image offset separates the banks of a bank-switched cartridge
//!    (Bounty Bob, SuperCart \[1]), which share bus addresses. ld65 and DASM
//!    with its listing supply it. The host asks [`A5200Symbols::resolve`] and
//!    [`A5200Symbols::line_for`] with the offset of the byte it fetched.
//! 4. The bank-qualified spelling of a place is `BB:AAAA` in hexadecimal, and
//!    `AAAA` for bank 0.
//!
//! Formats. "Unconfirmed" means the assembler's public documentation does not
//! specify the detail; U-1958 lists them.
//!
//! 5. MADS `-t` label table (`.lab`): a banner, the line `Label table:`, then
//!    `bank value name` rows in hexadecimal. Scoped names are dotted
//!    (`PROC.LABEL`) and a label of a macro expansion ends in `::n`. Bank
//!    values `$FFF9..=$FFFF` mark the kind of a label \[2]: `$FFFA` (array),
//!    `$FFFB` (structured data) and `$FFFF` (procedure) are addresses and are
//!    imported in bank 0; `$FFF9` (parameter), `$FFFC` (`SpartaDOS` X symbol),
//!    `$FFFD` (macro) and `$FFFE` (structure) are not and are left out. The
//!    column separator is unconfirmed; any blank is accepted. Confidence:
//!    documented for MADS 1.9.5, unconfirmed for 2.x.
//! 6. MADS `-l` listing (`.lst`): `line [bank,]address bytes` and, after a
//!    tab, the source. `line = [bank,]value` is an assignment, with the name
//!    first in the source. `FFFF>` and `2000-200D>` open a block; its first
//!    bytes are at the start of the range \[2]. A `Source: path` line naming
//!    the file that follows is unconfirmed; without one the rows belong to the
//!    listing's name with `.asm`. Listing rows give lines and assignments, not
//!    code labels.
//! 7. xasm `-l` and `-t`. The MADS manual says its listing format is the XASM
//!    one plus the bank \[2], so item 6 reads it. xasm's manual does not
//!    specify either file \[3]. Unconfirmed: the label table starts with
//!    `Label table:`, may close a listing, and its rows end in `value name`,
//!    with one-letter flags before them.
//! 8. `ATasm` `-g` listing: its change log says the file starts with `mads ` so
//!    that debuggers can read it \[4]; item 6 reads it (unconfirmed beyond
//!    that). `ATasm` `-l` symbol export: the layout is unconfirmed. Lines of the
//!    form `name = $hhhh`, `name =hhhh` or `name: hhhh` are read, and lines
//!    ending in `:` are headings.
//! 9. ld65 `--dbgfile`, including cc65's `atari5200` target and its C lines:
//!    the parser and its rules are shared with the other 6502 consoles, see
//!    `symbols/ld65.rs` and item 7 of the header of [`crate::a2600`] \[5].
//! 10. DASM `-s` and `-l`: the parsers and the pairing are those of
//!     [`crate::a2600`] (items 4 and 5 there), with the 5200's cartridge window.
//!     A listed address below `$4000` has no image offset.
//! 11. llvm-mos linked ELF files: the reader is that of [`crate::a2600`]
//!     (items 12 to 16 there). The `atari5200-supercart` link script \[6] puts
//!     the fixed region at `$00004000`, bank `n` at `$01004000 + n * $10000`
//!     and repeats the fixed region at the start of every 32 KiB bank of the
//!     image. A banked address has the image offset
//!     `n * $8000 + address - $4000`. With one bank the fixed region has the
//!     offset `address - $4000`; with more it lies in every bank and so has
//!     none. The cartridge tail at `$BFC0` has the offset of the last bank.
//!
//! Known unknowns: U-1958 (importer details the documentation leaves open).
//!
//! References
//!
//! - \[1] `TopEmu` Atari 5200 cartridge boards: `crates/top-cart/src/a5200/mod.rs`.
//! - \[2] Mad-Assembler English manual,
//!   <https://github.com/tebe6502/Mad-Assembler/blob/master/doc/mads_eng.html>.
//! - \[3] xasm manual page,
//!   <https://github.com/pfusik/xasm/blob/master/xasm.1.asciidoc>.
//! - \[4] `ATasm` manual, <https://github.com/CycoPH/atasm>.
//! - \[5] cc65 `ld65` users guide, <https://cc65.github.io/doc/ld65.html>.
//! - \[6] llvm-mos SDK, `mos-platform/atari5200-supercart/link.ld`,
//!   <https://github.com/llvm-mos/llvm-mos-sdk>.

pub mod export;
mod llvm;
mod text;

use crate::{
    a2600::{
        dasm,
        listing::{Listing, Window},
        unpaired_symbols,
    },
    symbols::ld65,
};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::String,
    vec::Vec,
};
use core::fmt;

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_SYMBOLS: usize = 65_536;
const MAX_ROWS: usize = 262_144;
const MAX_FILES: usize = 4096;
/// The longest distance from a symbol that still names an address.
const MAX_OFFSET: u32 = 0x1000;

fn in_cart(address: u32) -> bool {
    (0x4000..0xc000).contains(&address)
}

const WINDOW: Window = Window {
    bus_mask: 0xffff,
    cart_base: 0x4000,
    in_cart,
};

/// How the shared dispatcher locates cartridge bytes.
#[derive(Clone, Copy)]
pub(crate) enum AssemblyTarget {
    A5200(u32),
    Xegs(Window),
}

impl AssemblyTarget {
    fn window(self) -> Window {
        match self {
            Self::A5200(_) => WINDOW,
            Self::Xegs(window) => window,
        }
    }

    fn dasm_listing(self, input: &str) -> Result<Listing, String> {
        match self {
            Self::A5200(_) => dasm::listing(input),
            Self::Xegs(_) => dasm::relocated_listing(input),
        }
    }

    fn unpaired_dasm(self, symbols: &str, listing: &str) -> Option<usize> {
        match self {
            // Keep the 5200's existing sidecar selection order.
            Self::A5200(_) => unpaired_symbols(symbols, listing),
            Self::Xegs(window) => {
                let (named, _) = dasm::symbols(symbols).ok()?;
                Some(self.dasm_listing(listing).ok()?.pair(named, window).missing)
            }
        }
    }
}

/// Where a symbol or a source row lives.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Place {
    pub address: u16,
    /// The assembler's bank number, 0 where the format has none.
    pub bank: u16,
    /// Offset of the byte in the output file, when the format says.
    pub image: Option<u32>,
}

impl Place {
    /// A place in assembler bank `bank` with no image offset.
    #[must_use]
    pub const fn banked(bank: u16, address: u16) -> Self {
        Self {
            address,
            bank,
            image: None,
        }
    }

    /// A place at `address` whose byte is at `image` in the output file. An
    /// address outside the cartridge window drops the offset.
    #[must_use]
    pub fn new(address: u16, image: Option<u32>) -> Self {
        Self::in_window(address, image, WINDOW)
    }

    fn in_window(address: u16, image: Option<u32>, window: Window) -> Self {
        Self {
            address,
            bank: 0,
            image: image.filter(|_| (window.in_cart)(u32::from(address))),
        }
    }
}

/// The bank-qualified spelling, `BB:AAAA`, or `AAAA` in bank 0.
impl fmt::Display for Place {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.bank != 0 {
            write!(out, "{:02X}:", self.bank)?;
        }
        write!(out, "{:04X}", self.address)
    }
}

/// Why an import was refused. Nothing of the file was added.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportError {
    pub file: String,
    /// The line at fault, counted from 1, when the importer knows it.
    pub line: Option<usize>,
    pub kind: ErrorKind,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ErrorKind {
    /// The file is over the debugger's size limit.
    TooLarge,
    /// The file is not of the expected format.
    UnknownFormat,
    /// A record of a recognized file cannot be read.
    Malformed(&'static str),
    /// A debugger limit on the named items.
    TooMany(&'static str),
    /// A diagnostic of the shared DASM or ld65 parser.
    Parser(String),
}

impl fmt::Display for ImportError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}: ", self.file)?;
        if let Some(line) = self.line {
            write!(out, "line {line}: ")?;
        }
        match &self.kind {
            ErrorKind::TooLarge => out.write_str("file exceeds the debugger's size limit"),
            ErrorKind::UnknownFormat => out.write_str("unrecognized format"),
            ErrorKind::Malformed(message) => out.write_str(message),
            ErrorKind::TooMany(what) => write!(out, "too many {what}"),
            ErrorKind::Parser(message) => out.write_str(message),
        }
    }
}

impl core::error::Error for ImportError {}

/// The kind of file a host has in front of it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sidecar {
    /// A MADS or xasm label table: [`A5200Symbols::add_label_table`].
    LabelTable,
    /// A MADS, xasm or `ATasm` listing: [`A5200Symbols::add_listing`].
    Listing,
    /// An ld65 debug info file: [`A5200Symbols::add_ld65`].
    Ld65DebugInfo,
    /// A DASM symbol file: [`A5200Symbols::add_dasm`].
    DasmSymbols,
    /// A DASM listing, the companion of a DASM symbol file.
    DasmListing,
}

/// Classify a sidecar by its text. An `ATasm` symbol export is not recognized,
/// since it cannot be told from other label files; a host calls
/// [`A5200Symbols::add_atasm_symbols`] on the user's word.
#[must_use]
pub fn detect(text: &str) -> Option<Sidecar> {
    if ld65::is_debug_info(text) {
        Some(Sidecar::Ld65DebugInfo)
    } else if dasm::is_listing(text) {
        Some(Sidecar::DasmListing)
    } else if dasm::is_symbol_file(text) {
        Some(Sidecar::DasmSymbols)
    } else if text::is_label_table(text) {
        Some(Sidecar::LabelTable)
    } else if text::is_listing(text) {
        Some(Sidecar::Listing)
    } else {
        None
    }
}

/// A name and where it lives.
#[derive(Clone, Copy, Debug)]
pub struct Symbol<'a> {
    pub name: &'a str,
    pub place: Place,
    /// The file the name came from.
    pub origin: &'a str,
}

#[derive(Clone, Debug)]
struct Entry {
    name: String,
    place: Place,
    origin: String,
}

/// A source row as an importer found it.
struct RawRow {
    file: String,
    line: u32,
    place: Place,
    /// Bytes the row covers.
    len: u32,
}

#[derive(Clone, Debug)]
struct Row {
    file: usize,
    line: u32,
    len: u32,
}

/// Names and source lines of one Atari 5200 program.
///
/// At an address the first imported name is displayed. A name that means two
/// places cannot be looked up.
#[derive(Clone, Debug, Default)]
pub struct A5200Symbols {
    entries: Vec<Entry>,
    names: BTreeMap<String, Vec<usize>>,
    /// Entries with an image offset, by offset.
    by_image: BTreeMap<u32, Vec<usize>>,
    /// Entries without one, by bank and address.
    by_bus: BTreeMap<(u16, u16), Vec<usize>>,
    files: Vec<String>,
    file_ids: BTreeMap<String, usize>,
    rows: Vec<Row>,
    image_rows: BTreeMap<u32, usize>,
    bus_rows: BTreeMap<(u16, u16), usize>,
    lines: BTreeMap<(usize, u32), Vec<Place>>,
    /// What a host read of the source files, by recorded path: the text, or
    /// why there is none.
    texts: BTreeMap<String, Result<String, String>>,
}

impl A5200Symbols {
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

    /// The nearest name at or before a program counter, and the distance.
    /// `image` is the offset of the byte there and `bank` the assembler bank,
    /// 0 when the caller knows none. A name never reaches across the cartridge
    /// boundary or 4 KiB.
    #[must_use]
    pub fn resolve(&self, address: u16, bank: u16, image: Option<u32>) -> Option<(&str, u32)> {
        let cart = in_cart(u32::from(address));
        let banked = image.filter(|_| cart).and_then(|image| {
            let (&at, ids) = self.by_image.range(..=image).next_back()?;
            let offset = image - at;
            // A name in the previous bank of the image is not behind this byte.
            (offset < MAX_OFFSET && offset <= u32::from(address) - 0x4000)
                .then(|| (self.entries[ids[0]].name.as_str(), offset))
        });
        let plain = [bank, 0].into_iter().find_map(|bank| {
            let (&(_, at), ids) = self.by_bus.range((bank, 0)..=(bank, address)).next_back()?;
            let offset = u32::from(address - at);
            (in_cart(u32::from(at)) == cart && offset < MAX_OFFSET)
                .then(|| (self.entries[ids[0]].name.as_str(), offset))
        });
        match (banked, plain) {
            (Some(banked), Some(plain)) if plain.1 < banked.1 => Some(plain),
            (banked, plain) => banked.or(plain),
        }
    }

    /// Look up the exact bus address and payload byte, with an optional
    /// fallback to an unqualified address. The caller owns the mapper policy.
    pub(crate) fn exact_name(
        &self,
        address: u16,
        image: Option<u32>,
        allow_plain: bool,
    ) -> Option<&str> {
        image
            .and_then(|offset| self.by_image.get(&offset))
            .into_iter()
            .flatten()
            .find(|&&id| self.entries[id].place.address == address)
            .or_else(|| {
                allow_plain.then_some(())?;
                let bank = self.plain_bank(address)?;
                self.by_bus.get(&(bank, address))?.first()
            })
            .map(|&id| self.entries[id].name.as_str())
    }

    /// The assembler bank whose names describe a bus address in every mapping:
    /// bank 0, or else the only bank with a name there.
    pub(crate) fn plain_bank(&self, address: u16) -> Option<u16> {
        let mut found = None;
        let mut bank = 0;
        while let Some((&(next, at), _)) = self.by_bus.range((bank, address)..).next() {
            if at == address {
                if next == 0 {
                    return Some(0);
                }
                if found.replace(next).is_some() {
                    return None;
                }
            }
            // A bank that starts below the address still has to be searched.
            bank = if next > bank && at < address {
                next
            } else if let Some(after) = next.checked_add(1) {
                after
            } else {
                break;
            };
        }
        found
    }

    /// The file and line that produced the byte at a program counter.
    #[must_use]
    pub fn line_for(&self, address: u16, bank: u16, image: Option<u32>) -> Option<(&str, u32)> {
        let row = &self.rows[self.row_for(address, bank, image)?];
        Some((&self.files[row.file], row.line))
    }

    /// A key for the line [`Self::line_for`] names: equal keys are the same file
    /// and line, and it is meaningful only for this table.
    #[must_use]
    pub fn line_key(&self, address: u16, bank: u16, image: Option<u32>) -> Option<(usize, u32)> {
        let row = &self.rows[self.row_for(address, bank, image)?];
        Some((row.file, row.line))
    }

    fn row_for(&self, address: u16, bank: u16, image: Option<u32>) -> Option<usize> {
        let by_image = image
            .filter(|_| in_cart(u32::from(address)))
            .and_then(|offset| {
                let (&start, &row) = self.image_rows.range(..=offset).next_back()?;
                (offset - start < self.rows[row].len).then_some(row)
            });
        by_image.or_else(|| {
            [bank, 0].into_iter().find_map(|bank| {
                let (&(_, start), &row) = self
                    .bus_rows
                    .range((bank, 0)..=(bank, address))
                    .next_back()?;
                (u32::from(address - start) < self.rows[row].len).then_some(row)
            })
        })
    }

    /// The places of every row of this exact file and line.
    #[must_use]
    pub fn places_for(&self, file: &str, line: u32) -> &[Place] {
        self.file_ids
            .get(file)
            .and_then(|&file| self.lines.get(&(file, line)))
            .map_or(&[], Vec::as_slice)
    }

    /// The first line at or after `line` that has code, and the places of its rows.
    #[must_use]
    pub fn code_at_or_after(&self, file: &str, line: u32) -> Option<(u32, &[Place])> {
        let file = *self.file_ids.get(file)?;
        let (&(owner, actual), places) = self.lines.range((file, line)..).next()?;
        (owner == file).then_some((actual, places.as_slice()))
    }

    /// The recorded path, or the one file whose path ends with `file` after a
    /// separator, such as a base name.
    #[must_use]
    pub fn resolve_file(&self, file: &str) -> Option<&str> {
        if let Some((path, _)) = self.file_ids.get_key_value(file) {
            return Some(path);
        }
        let mut matches = self.file_ids.keys().filter(|path| {
            path.strip_suffix(file)
                .is_some_and(|prefix| prefix.ends_with(['/', '\\']))
        });
        let path = matches.next()?;
        matches.next().is_none().then_some(path.as_str())
    }

    /// Every place a name means.
    pub fn places(&self, name: &str) -> impl Iterator<Item = Place> {
        self.names
            .get(name)
            .into_iter()
            .flatten()
            .map(|&id| self.entries[id].place)
    }

    /// Whether nothing has been imported: no name and no source row.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.rows.is_empty()
    }

    #[must_use]
    pub fn has_lines(&self) -> bool {
        !self.rows.is_empty()
    }

    /// Record the text of a source file, or why a host could not read it. The
    /// importers never read source text: the host does, from the recorded paths
    /// in [`Self::files`].
    pub fn set_text(&mut self, file: &str, text: Result<String, String>) {
        self.texts.insert(file.into(), text);
    }

    /// The text of a recorded source file, or the reason a host gave for having
    /// none. `None` when the host recorded nothing for it.
    #[must_use]
    pub fn text(&self, file: &str) -> Option<Result<&str, &str>> {
        self.texts
            .get(file)
            .map(|text| text.as_ref().map(String::as_str).map_err(String::as_str))
    }

    /// Import the files a host found for one program, each by its content: ELF,
    /// ld65, a label table, a listing, a DASM symbol file with its listing, or
    /// an `ATasm` symbol export. `image_len` is the cartridge payload length,
    /// which an ELF file needs. Returns what the user should be told; a refused
    /// file adds nothing and does not stop the others.
    pub fn import_files(&mut self, files: &[(&str, &[u8])], image_len: u32) -> Vec<String> {
        self.import_for(files, AssemblyTarget::A5200(image_len))
    }

    pub(crate) fn import_for(
        &mut self,
        files: &[(&str, &[u8])],
        target: AssemblyTarget,
    ) -> Vec<String> {
        let mut messages = Vec::new();
        let listings: Vec<(&str, &str)> = files
            .iter()
            .filter_map(|&(name, bytes)| {
                let text = core::str::from_utf8(bytes).ok()?;
                (detect(text) == Some(Sidecar::DasmListing)).then_some((name, text))
            })
            .collect();
        let has_dasm_symbols = files.iter().any(|&(_, bytes)| {
            core::str::from_utf8(bytes).is_ok_and(|text| detect(text) == Some(Sidecar::DasmSymbols))
        });
        for &(name, bytes) in files {
            let result = if bytes.starts_with(b"\x7fELF") {
                match target {
                    AssemblyTarget::A5200(image_len) => self.add_llvm_mos(name, bytes, image_len),
                    AssemblyTarget::Xegs(_) => Err(error(name, ErrorKind::UnknownFormat)),
                }
            } else if let Ok(text) = core::str::from_utf8(bytes) {
                match detect(text) {
                    Some(Sidecar::Ld65DebugInfo) => match target {
                        AssemblyTarget::A5200(_) => self.add_ld65(name, text),
                        AssemblyTarget::Xegs(window) => ld65::check_cart_output(text)
                            .map_err(|detail| error(name, ErrorKind::Parser(detail)))
                            .and_then(|()| self.add_ld65_in_window(name, text, window)),
                    },
                    Some(Sidecar::LabelTable) => self.add_label_table(name, text),
                    Some(Sidecar::Listing) => self.add_listing(name, text),
                    Some(Sidecar::DasmSymbols) => {
                        let listing = listings
                            .iter()
                            .filter_map(|&listing| {
                                target
                                    .unpaired_dasm(text, listing.1)
                                    .map(|left| (left, listing))
                            })
                            .min_by_key(|&(left, _)| left)
                            .map(|(_, listing)| listing);
                        self.add_dasm_for(name, text, listing, target.window(), |input| {
                            target.dasm_listing(input)
                        })
                    }
                    // Read with its symbol file.
                    Some(Sidecar::DasmListing) if has_dasm_symbols => continue,
                    Some(Sidecar::DasmListing) => Err(error(
                        name,
                        ErrorKind::Malformed("a DASM listing needs its symbol file"),
                    )),
                    None => self.add_atasm_symbols(name, text),
                }
            } else {
                Err(error(name, ErrorKind::UnknownFormat))
            };
            match result {
                Ok(warnings) => messages.extend(warnings),
                Err(error) => messages.push(format!("symbols not loaded: {error}")),
            }
        }
        messages
    }

    /// Every file that has at least one row, by recorded path.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.file_ids.keys().map(String::as_str)
    }

    /// Import a MADS `.lab` or xasm label table.
    ///
    /// # Errors
    /// Unrecognized or malformed files and debugger size limits.
    pub fn add_label_table(&mut self, file: &str, input: &str) -> Result<Vec<String>, ImportError> {
        check_size(file, input)?;
        let parsed = text::label_table(input).map_err(|fault| fault.in_file(file))?;
        self.commit(file, parsed.symbols, Vec::new(), parsed.skipped)
    }

    /// Import a MADS, xasm or `ATasm` listing: source lines and assignments,
    /// and the label table when one closes the listing.
    ///
    /// # Errors
    /// Unrecognized or malformed files and debugger size limits.
    pub fn add_listing(&mut self, file: &str, input: &str) -> Result<Vec<String>, ImportError> {
        check_size(file, input)?;
        let parsed = text::listing(file, input).map_err(|fault| fault.in_file(file))?;
        self.commit(file, parsed.symbols, parsed.rows, parsed.skipped)
    }

    /// Import an `ATasm` `-l` symbol export.
    ///
    /// # Errors
    /// Unrecognized or malformed files and debugger size limits.
    pub fn add_atasm_symbols(
        &mut self,
        file: &str,
        input: &str,
    ) -> Result<Vec<String>, ImportError> {
        check_size(file, input)?;
        let parsed = text::atasm_symbols(input).map_err(|fault| fault.in_file(file))?;
        self.commit(file, parsed.symbols, Vec::new(), parsed.skipped)
    }

    /// Import an ld65 debug info file (version 2), from ca65, cc65 or another
    /// front end of ld65.
    ///
    /// # Errors
    /// Unrecognized or malformed files and debugger size limits.
    pub fn add_ld65(&mut self, file: &str, input: &str) -> Result<Vec<String>, ImportError> {
        self.add_ld65_in_window(file, input, WINDOW)
    }

    fn add_ld65_in_window(
        &mut self,
        file: &str,
        input: &str,
        window: Window,
    ) -> Result<Vec<String>, ImportError> {
        check_size(file, input)?;
        if !ld65::is_debug_info(input) {
            return Err(error(file, ErrorKind::UnknownFormat));
        }
        let parsed = ld65::parse(input).map_err(|e| error(file, ErrorKind::Parser(e)))?;
        let symbols = parsed
            .symbols
            .into_iter()
            .map(|(name, (address, image))| (name, Place::in_window(address, image, window)))
            .collect();
        let rows = parsed
            .rows
            .into_iter()
            .map(|row| RawRow {
                file: row.file,
                line: row.line,
                place: Place::in_window(row.location.0, row.location.1, window),
                len: row.len,
            })
            .collect();
        self.commit(file, symbols, rows, parsed.skipped)
    }

    /// Import a DASM symbol file and, when given, its listing, which supplies
    /// image offsets and source lines.
    ///
    /// # Errors
    /// Unrecognized or malformed files and debugger size limits.
    pub fn add_dasm(
        &mut self,
        file: &str,
        symbols: &str,
        listing: Option<(&str, &str)>,
    ) -> Result<Vec<String>, ImportError> {
        self.add_dasm_for(file, symbols, listing, WINDOW, dasm::listing)
    }

    fn add_dasm_for(
        &mut self,
        file: &str,
        symbols: &str,
        listing: Option<(&str, &str)>,
        window: Window,
        read_listing: impl FnOnce(&str) -> Result<Listing, String>,
    ) -> Result<Vec<String>, ImportError> {
        check_size(file, symbols)?;
        if !dasm::is_symbol_file(symbols) {
            return Err(error(file, ErrorKind::UnknownFormat));
        }
        let (named, skipped) =
            dasm::symbols(symbols).map_err(|e| error(file, ErrorKind::Parser(e)))?;
        let listed: Option<Listing> = match listing {
            None => None,
            Some((name, input)) => {
                if !dasm::is_listing(input) {
                    return Err(error(name, ErrorKind::UnknownFormat));
                }
                Some(read_listing(input).map_err(|e| error(name, ErrorKind::Parser(e)))?)
            }
        };
        let Some(listed) = listed else {
            let symbols = named
                .into_iter()
                .filter_map(|symbol| {
                    let address = u16::try_from(symbol.bus).ok()?;
                    Some((symbol.name, Place::new(address, None)))
                })
                .collect();
            return self.commit(file, symbols, Vec::new(), skipped);
        };
        let paired = listed.pair(named, window);
        let symbols = paired
            .symbols
            .into_iter()
            .filter_map(|(name, bus, image)| {
                let address = u16::try_from(bus).ok()?;
                Some((name, Place::in_window(address, image, window)))
            })
            .collect();
        // A relocated row address wraps like the 16-bit program counter.
        let rows = paired
            .rows
            .into_iter()
            .map(|row| {
                let [low, high, ..] = row.bus.to_le_bytes();
                RawRow {
                    file: row.file,
                    line: row.line,
                    place: Place::in_window(u16::from_le_bytes([low, high]), row.image, window),
                    len: row.len,
                }
            })
            .collect();
        let mut warnings = self.commit(file, symbols, rows, skipped)?;
        if paired.missing != 0 {
            warnings.push(format!(
                "{file}: {} cartridge symbols are not in the listing and have no bank",
                paired.missing
            ));
        }
        Ok(warnings)
    }

    /// Add everything or nothing.
    fn commit(
        &mut self,
        file: &str,
        symbols: Vec<(String, Place)>,
        rows: Vec<RawRow>,
        skipped: usize,
    ) -> Result<Vec<String>, ImportError> {
        if self.entries.len() + symbols.len() > MAX_SYMBOLS {
            return Err(error(file, ErrorKind::TooMany("symbols")));
        }
        if self.rows.len() + rows.len() > MAX_ROWS {
            return Err(error(file, ErrorKind::TooMany("source rows")));
        }
        let new_files: BTreeSet<&str> = rows
            .iter()
            .map(|row| row.file.as_str())
            .filter(|name| !self.file_ids.contains_key(*name))
            .collect();
        if self.files.len() + new_files.len() > MAX_FILES {
            return Err(error(file, ErrorKind::TooMany("source files")));
        }
        for row in rows {
            self.add_row(row);
        }
        for (name, place) in symbols {
            self.insert(name, place, file);
        }
        Ok(if skipped == 0 {
            Vec::new()
        } else {
            alloc::vec![format!(
                "{file}: {skipped} values are not 16-bit addresses and were skipped"
            )]
        })
    }

    /// The first row at a byte wins, so a macro expansion cannot hide the line
    /// that defined the code.
    fn add_row(&mut self, row: RawRow) {
        let taken = match row.place.image {
            Some(offset) => self.image_rows.contains_key(&offset),
            None => self
                .bus_rows
                .contains_key(&(row.place.bank, row.place.address)),
        };
        if taken {
            return;
        }
        let file = if let Some(&id) = self.file_ids.get(&row.file) {
            id
        } else {
            let id = self.files.len();
            self.file_ids.insert(row.file.clone(), id);
            self.files.push(row.file);
            id
        };
        let index = self.rows.len();
        match row.place.image {
            Some(offset) => self.image_rows.insert(offset, index),
            None => self
                .bus_rows
                .insert((row.place.bank, row.place.address), index),
        };
        self.lines
            .entry((file, row.line))
            .or_default()
            .push(row.place);
        self.rows.push(Row {
            file,
            line: row.line,
            len: row.len.max(1),
        });
    }

    fn insert(&mut self, name: String, place: Place, origin: &str) {
        let known = self.names.get(&name);
        if known.is_some_and(|ids| ids.iter().any(|&id| self.entries[id].place == place)) {
            return;
        }
        let id = self.entries.len();
        match place.image {
            Some(image) => self.by_image.entry(image).or_default().push(id),
            None => self
                .by_bus
                .entry((place.bank, place.address))
                .or_default()
                .push(id),
        }
        self.names.entry(name.clone()).or_default().push(id);
        self.entries.push(Entry {
            name,
            place,
            origin: origin.into(),
        });
    }
}

fn error(file: &str, kind: ErrorKind) -> ImportError {
    ImportError {
        file: file.into(),
        line: None,
        kind,
    }
}

fn check_size(file: &str, input: &str) -> Result<(), ImportError> {
    if input.len() > MAX_BYTES {
        Err(error(file, ErrorKind::TooLarge))
    } else {
        Ok(())
    }
}
