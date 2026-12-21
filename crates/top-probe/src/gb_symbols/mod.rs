// SPDX-License-Identifier: MPL-2.0
//! Game Boy debugger symbols and C source lines (#834).
//!
//! These tables hold host metadata. Importing sidecars never reads a file,
//! accesses the emulated bus, or changes the machine.
//!
//! 1. RGBDS `.sym` files carry hexadecimal `bank:address name` labels.
//!    Numeric constants have no bank and are omitted. RGBDS `.map` files
//!    carry hexadecimal addresses beneath decimal bank headings. \[1]
//! 2. GBDK-2020 `NoICE` definitions and `ASxxxx` map symbols use linked addresses.
//!    Bits 16 and up carry the bank in a packed address. Wide and compact
//!    hexadecimal `ASxxxx` tables are accepted. `NoICE` definitions outside the
//!    supported bank range are omitted. \[2]\[3]
//! 3. WLA-DX `.sym` imports the `[labels]` and `[symbols]` address tables.
//!    Definitions, breakpoints, and assembly line metadata are omitted. \[4]
//! 4. `SDCC` `.cdb` C line records use the same linked addresses as `NoICE`.
//!    The importer reads only `L:C$` records below `$8000`, skipping assembly
//!    `L:A$` records.
//!    Lines extend to the next record in the same bank and bus window, up to
//!    32 bytes. A trailing row covers one byte. Later records at the same
//!    address win within a file. \[2]\[5]
//! 5. Imports are atomic per file. The first imported name at an address
//!    supplies the display name. Different banks can bind the same name.
//!    Nearest-label lookup stays within a single bank and bus window.
//!
//! Format evidence comes from the toolchain manuals and documented output
//! shapes. The tests use hand-authored fixtures.
//!
//! References
//!
//! - \[1] RGBDS linker manual, <https://rgbds.gbdev.io/docs/rgblink.1>.
//! - \[2] GBDK-2020 tools, <https://gbdk.org/docs/api/docs_links_and_tools.html>,
//!   and the documented packed bank example,
//!   <https://gbdev.gg8.se/forums/viewtopic.php?id=748>.
//! - \[3] `ASxxxx` linker documentation, <https://shop-pdp.net/ashtml/asmlnk.htm>.
//! - \[4] WLA-DX symbol tables, <https://wla-dx.readthedocs.io/en/latest/symbols.html>.
//! - \[5] SDCC CDB format, <https://www.bound-t.com/tech_notes/tn-cdb.pdf>.

mod gbdk;
mod rgbds;
mod source;
mod wla;

#[cfg(test)]
mod tests;

use alloc::{collections::BTreeMap, string::String, vec::Vec};
use core::fmt::{self, Display, Formatter};

pub use source::{GbSourceMap, SourceLocation, SourceResolver};

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_SYMBOLS: usize = 65_536;

/// Extensions recognized beside a Game Boy cartridge image.
pub const SIDECAR_EXTENSIONS: [&str; 4] = ["sym", "noi", "map", "cdb"];

/// Physical bank and logical SM83 bus address.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct GbSymbolAddress {
    pub bank: u16,
    pub addr: u16,
}

impl GbSymbolAddress {
    #[must_use]
    pub const fn new(bank: u16, addr: u16) -> Self {
        Self { bank, addr }
    }

    /// Parse hexadecimal `BB:AAAA` notation.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (bank, addr) = crate::gb::parse_banked_address(text)?;
        Some(Self::new(bank?, addr))
    }

    pub(super) const fn same_window(self, other: Self) -> bool {
        self.bank == other.bank && window(self.addr) == window(other.addr)
    }
}

impl Display for GbSymbolAddress {
    fn fmt(&self, out: &mut Formatter<'_>) -> fmt::Result {
        write!(out, "{:02X}:{:04X}", self.bank, self.addr)
    }
}

const fn window(addr: u16) -> u16 {
    match addr {
        0x0000..=0x3fff => 0x0000,
        0x4000..=0x7fff => 0x4000,
        0x8000..=0x9fff => 0x8000,
        0xa000..=0xbfff => 0xa000,
        0xc000..=0xcfff => 0xc000,
        0xd000..=0xdfff => 0xd000,
        0xe000..=0xefff => 0xe000,
        0xf000..=0xfdff => 0xf000,
        0xfe00..=0xfe9f => 0xfe00,
        0xfea0..=0xfeff => 0xfea0,
        0xff00..=0xff7f => 0xff00,
        0xff80..=0xfffe => 0xff80,
        0xffff => 0xffff,
    }
}

/// A symbol and the sidecar that supplied it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SymbolEntry<'a> {
    pub address: GbSymbolAddress,
    pub name: &'a str,
    pub origin: &'a str,
}

/// Counts of newly bound labels and imported source rows.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ImportReport {
    pub symbols: usize,
    pub source_rows: usize,
}

/// Failure to import one sidecar.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImportError {
    UnsupportedFormat,
    SizeLimit,
    InvalidLine { line: usize },
}

impl Display for ImportError {
    fn fmt(&self, out: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedFormat => out.write_str("unrecognized Game Boy symbol format"),
            Self::SizeLimit => out.write_str("Game Boy symbol data exceeds debugger limits"),
            Self::InvalidLine { line } => {
                write!(out, "invalid Game Boy symbol record at line {line}")
            }
        }
    }
}

impl core::error::Error for ImportError {}

type Labels<'a> = Vec<(GbSymbolAddress, &'a str)>;

/// Bank-qualified labels and source mappings for one cartridge.
#[derive(Default)]
pub struct GbSymbols {
    labels: BTreeMap<GbSymbolAddress, Vec<(String, usize)>>,
    origins: Vec<String>,
    count: usize,
    source: GbSourceMap,
}

impl GbSymbols {
    /// Import one sidecar by its filename and contents. Call in precedence
    /// order, normally `.sym`, `.noi`, `.map`, and `.cdb`.
    ///
    /// # Errors
    /// Unknown formats, malformed records and size limits reject the file
    /// without altering previously imported data.
    pub fn add_sidecar(&mut self, origin: &str, text: &str) -> Result<ImportReport, ImportError> {
        if text.len() > MAX_BYTES || origin.len() > source::MAX_PATH {
            return Err(ImportError::SizeLimit);
        }
        let text = text.trim_start_matches('\u{feff}');
        let labels = match origin.rsplit_once('.').map(|(_, ext)| ext) {
            Some(ext) if ext.eq_ignore_ascii_case("sym") => {
                if wla::recognizes(text) {
                    wla::sym(text)?
                } else {
                    rgbds::sym(text)?
                }
            }
            Some(ext) if ext.eq_ignore_ascii_case("map") => {
                if gbdk::recognizes_map(text) {
                    gbdk::map(text)?
                } else {
                    rgbds::map(text)?
                }
            }
            Some(ext) if ext.eq_ignore_ascii_case("noi") => gbdk::noi(text)?,
            Some(ext) if ext.eq_ignore_ascii_case("cdb") => {
                return Ok(ImportReport {
                    source_rows: self.source.add(gbdk::cdb(text)?)?,
                    ..ImportReport::default()
                });
            }
            _ => return Err(ImportError::UnsupportedFormat),
        };
        self.add_labels(origin, labels)
    }

    fn add_labels(
        &mut self,
        origin: &str,
        labels: Labels<'_>,
    ) -> Result<ImportReport, ImportError> {
        if self.count + labels.len() > MAX_SYMBOLS {
            return Err(ImportError::SizeLimit);
        }
        let origin_index = self.origins.len();
        let mut added = 0;
        for (address, name) in labels {
            let at = self.labels.entry(address).or_default();
            if at.iter().all(|(prior, _)| prior != name) {
                at.push((String::from(name), origin_index));
                added += 1;
            }
        }
        if added != 0 {
            self.origins.push(String::from(origin));
            self.count += added;
        }
        Ok(ImportReport {
            symbols: added,
            ..ImportReport::default()
        })
    }

    /// Iterate in bank/address order, then by import order for aliases.
    pub fn entries(&self) -> impl Iterator<Item = SymbolEntry<'_>> {
        self.labels.iter().flat_map(move |(&address, names)| {
            names.iter().map(move |(name, origin)| SymbolEntry {
                address,
                name,
                origin: &self.origins[*origin],
            })
        })
    }

    /// Resolve a unique label name or a bank-qualified name (`BB:label`).
    #[must_use]
    pub fn lookup(&self, name: &str) -> Option<GbSymbolAddress> {
        let (bank, name) = if let Some((bank, local)) = name.split_once(':')
            && let Some(bank) = hex_u16(bank)
        {
            (Some(bank), local)
        } else {
            (None, name)
        };
        let mut matches = self.entries().filter(|entry| {
            entry.name == name && bank.is_none_or(|bank| bank == entry.address.bank)
        });
        let first = matches.next()?;
        matches.next().is_none().then_some(first.address)
    }

    /// Find a label and displacement within this bank and bus window.
    #[must_use]
    pub fn resolve(&self, address: GbSymbolAddress) -> Option<(&str, u16)> {
        let (&start, names) = self.labels.range(..=address).next_back()?;
        if !start.same_window(address) {
            return None;
        }
        Some((&names.first()?.0, address.addr - start.addr))
    }

    #[must_use]
    pub const fn source(&self) -> &GbSourceMap {
        &self.source
    }

    /// Read source text through a host resolver and return unavailable paths.
    #[must_use]
    pub fn load_sources(&mut self, resolver: &mut dyn SourceResolver) -> Vec<String> {
        self.source.load(resolver)
    }
}

pub(super) fn lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.lines().enumerate().filter_map(|(i, line)| {
        let line = line.split_once(';').map_or(line, |(left, _)| left).trim();
        (!line.is_empty()).then_some((i + 1, line))
    })
}

pub(super) fn hex_u16(text: &str) -> Option<u16> {
    u16::try_from(hex_u32(text)?).ok()
}

pub(super) fn hex_u32(text: &str) -> Option<u32> {
    let digits = text
        .strip_prefix('$')
        .or_else(|| text.strip_prefix("0x"))
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
}

pub(super) fn push_label<'a>(
    labels: &mut Labels<'a>,
    address: GbSymbolAddress,
    name: &'a str,
    line: usize,
) -> Result<(), ImportError> {
    if name.is_empty() || name.contains(char::is_whitespace) {
        return Err(ImportError::InvalidLine { line });
    }
    if labels.len() == MAX_SYMBOLS || name.len() > source::MAX_PATH {
        return Err(ImportError::SizeLimit);
    }
    labels.push((address, name));
    Ok(())
}
