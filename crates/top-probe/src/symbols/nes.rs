// SPDX-License-Identifier: MPL-2.0
//! NES debugger symbols and source coordinates.
//!
//! CPU addresses and offsets within PRG-ROM, internal RAM, work RAM, and save
//! RAM are separate locations. A debugger supplies the current cartridge
//! mapping when projecting physical symbols to CPU addresses.
//!
//! 1. ld65 v2 records resolve scopes and segment-relative spans. For a
//!    file-backed segment, subtract the iNES header and trainer from
//!    `ooffs` before using it as a PRG offset. cc65 C rows take precedence
//!    over the generated assembly they describe. Confidence: documented by
//!    ld65 and observed in the in-repo cc65 fixtures.
//! 2. Mesen labels use offsets into each memory space. FCEUX `NameList`s use a
//!    CPU address and, for ROM, a hexadecimal physical 16 KiB page number.
//!    Confidence: documented; these page numbers are independent of mapper
//!    bank registers.
//! 3. asm6 lists logical addresses without bank or original line numbers.
//!    NESASM lists an 8 KiB bank, logical address, and line number. See the
//!    listing importer for the supported columns and source-file markers.
//! 4. llvm-mos addresses and hardware register numbers follow the SDK NES
//!    target and MOS DWARF specifications. See the ELF importer for projection.
//!
//! References:
//! - ld65 User's Guide: <https://cc65.github.io/doc/ld65.html>
//! - Mesen label files: <https://www.mesen.ca/docs/debugging/debuggerintegration.html#mesen-label-files-mlb>
//! - FCEUX `NameList`s: <https://fceux.com/web/help/NLFilesFormat.html>
//! - FCEUX physical page convention: <https://fceux.com/web/help/Debugger.html>

mod elf;
mod labels;
mod listing;

use super::{SourceLines, ld65};
use alloc::{collections::BTreeMap, format, string::String, sync::Arc, vec::Vec};

/// Offset added to PRG-ROM positions in the combined source coordinate table.
/// Lower coordinates are CPU addresses.
pub const PRG_SOURCE_BASE: u32 = 0x1_0000;

/// Maximum accepted sidecar size in bytes.
pub const MAX_SIDECAR_BYTES: usize = 16 * 1024 * 1024;
const MAX_SYMBOLS: usize = 65_536;

/// Where a label applies. Cartridge offsets exclude the iNES header and trainer.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum NesLocation {
    Cpu(u16),
    InternalRam(u16),
    PrgRom(u32),
    WorkRam(u32),
    SaveRam(u32),
}

impl NesLocation {
    /// The numeric address or offset in this location's own address space.
    #[must_use]
    pub fn offset(self) -> u32 {
        match self {
            Self::Cpu(offset) | Self::InternalRam(offset) => u32::from(offset),
            Self::PrgRom(offset) | Self::WorkRam(offset) | Self::SaveRam(offset) => offset,
        }
    }

    /// The coordinate used by the shared source table.
    #[must_use]
    pub fn source_coordinate(self) -> Option<u32> {
        match self {
            Self::Cpu(address) => Some(u32::from(address)),
            Self::PrgRom(offset) => PRG_SOURCE_BASE.checked_add(offset),
            Self::InternalRam(_) | Self::WorkRam(_) | Self::SaveRam(_) => None,
        }
    }
}

/// A label or comment from a sidecar, optionally covering a range of bytes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NesSymbol {
    pub location: NesLocation,
    pub name: Option<Arc<str>>,
    pub comment: Option<Arc<str>>,
    pub origin: Arc<str>,
    pub len: u32,
}

impl NesSymbol {
    fn new(location: NesLocation, name: &str, comment: &str, file: &str, len: u32) -> Self {
        Self {
            location,
            name: (!name.is_empty()).then(|| name.into()),
            comment: (!comment.is_empty()).then(|| comment.into()),
            origin: file.into(),
            len,
        }
    }
}

/// Information about the image used to interpret linker offsets.
#[derive(Clone, Copy, Debug)]
pub struct NesSymbolLayout {
    pub prg_len: u32,
    pub prg_file_offset: u32,
    /// PRG page size for bank-qualified llvm-mos addresses.
    pub elf_bank_size: u32,
}

impl NesSymbolLayout {
    fn ld65_place(self, (pc, image): ld65::Location) -> Option<NesLocation> {
        match image {
            Some(offset) if self.prg_len != 0 => {
                let offset = offset.checked_sub(self.prg_file_offset)?;
                (offset < self.prg_len).then_some(if pc >= 0x4020 {
                    NesLocation::PrgRom(offset)
                } else {
                    NesLocation::Cpu(pc)
                })
            }
            _ => Some(NesLocation::Cpu(pc)),
        }
    }
}

/// Names, comments and source coordinates from the loaded NES sidecars.
#[derive(Clone, Debug)]
pub struct NesSymbols {
    exact: BTreeMap<NesLocation, Vec<NesSymbol>>,
    ranges: BTreeMap<NesLocation, Vec<NesSymbol>>,
    count: usize,
    source: SourceLines,
}

impl Default for NesSymbols {
    fn default() -> Self {
        Self {
            exact: BTreeMap::new(),
            ranges: BTreeMap::new(),
            count: 0,
            source: SourceLines::linear(),
        }
    }
}

impl NesSymbols {
    /// All loaded labels and comments, including aliases.
    pub fn entries(&self) -> impl Iterator<Item = &NesSymbol> {
        self.exact.values().flatten()
    }

    /// All locations for a case-sensitive name.
    pub fn lookup<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a NesSymbol> {
        self.entries()
            .filter(move |entry| entry.name.as_deref() == Some(name))
    }

    /// Labels at an exact address, followed by any explicit ranges containing it.
    pub fn at(&self, location: NesLocation) -> impl Iterator<Item = &NesSymbol> {
        self.exact.get(&location).into_iter().flatten().chain(
            self.ranges
                .range(..location)
                .rev()
                .take_while(move |(start, _)| {
                    core::mem::discriminant(*start) == core::mem::discriminant(&location)
                })
                .flat_map(move |(start, entries)| {
                    let delta = location.offset() - start.offset();
                    entries.iter().filter(move |entry| delta < entry.len)
                }),
        )
    }

    /// Source coordinates for both logical CPU and physical PRG positions.
    #[must_use]
    pub fn source(&self) -> &SourceLines {
        &self.source
    }

    /// Cache source text using the same host contract as the other debuggers.
    /// The host validates the recorded path and compilation directory.
    pub fn load_sources(
        &mut self,
        read: impl FnMut(&str, Option<&str>, usize) -> Result<String, String>,
    ) {
        self.source.load_text(read);
    }

    /// Import a ca65/ld65 v2 debug file, including cc65 source lines.
    ///
    /// # Errors
    /// Malformed or unsupported records, or debugger size limits.
    pub fn add_dbg(
        &mut self,
        file: &str,
        text: &str,
        layout: NesSymbolLayout,
    ) -> Result<Vec<String>, String> {
        let parsed = ld65::parse(bounded(text)?)?;
        let entries = parsed
            .symbols
            .iter()
            .filter_map(|(name, place)| {
                Some(NesSymbol::new(
                    layout.ld65_place(*place)?,
                    name,
                    "",
                    file,
                    1,
                ))
            })
            .collect();
        let mut lines = SourceLines::linear();
        for row in parsed.rows {
            if let Some(location) = layout.ld65_place(row.location) {
                let len = match location {
                    NesLocation::PrgRom(offset) => row.len.min(layout.prg_len - offset),
                    _ => row.len.min(PRG_SOURCE_BASE - u32::from(row.location.0)),
                };
                if row.line != 0
                    && let Some(coordinate) = location.source_coordinate()
                {
                    lines.add_listing_row(&row.file, row.line, coordinate, len)?;
                }
            }
        }
        self.add(entries, lines)?;
        Ok(if parsed.skipped == 0 {
            Vec::new()
        } else {
            alloc::vec![format!(
                "{file}: skipped {} values outside the 16-bit CPU bus",
                parsed.skipped
            )]
        })
    }

    /// Import Mesen or Mesen 2 labels and comments.
    ///
    /// # Errors
    /// Invalid records or debugger size limits.
    pub fn add_mlb(&mut self, file: &str, text: &str) -> Result<(), String> {
        self.add_entries(labels::mlb(file, text)?)
    }

    /// Import a FCEUX `NameList`. `None` selects the RAM file.
    ///
    /// # Errors
    /// Invalid records or debugger size limits.
    pub fn add_nl(&mut self, file: &str, text: &str, bank: Option<u32>) -> Result<(), String> {
        self.add_entries(labels::nl(file, text, bank)?)
    }

    /// Import an asm6 or NESASM listing.
    ///
    /// # Errors
    /// Unsupported listings or debugger size limits.
    pub fn add_listing(
        &mut self,
        file: &str,
        text: &str,
        layout: NesSymbolLayout,
    ) -> Result<(), String> {
        let (entries, source) = listing::parse(file, text, layout.prg_len)?;
        self.add(entries, source)
    }

    /// Import a linked llvm-mos ELF, preserving symbols if DWARF is unreadable.
    ///
    /// # Errors
    /// Unsupported or malformed ELF files or debugger size limits.
    pub fn add_elf(
        &mut self,
        file: &str,
        data: &[u8],
        layout: NesSymbolLayout,
    ) -> Result<Vec<String>, String> {
        let elf::Imported {
            entries,
            source,
            warnings,
        } = elf::parse(file, data, layout)?;
        self.add(entries, source)?;
        Ok(warnings)
    }

    fn add(&mut self, entries: Vec<NesSymbol>, lines: SourceLines) -> Result<(), String> {
        self.check_entries(&entries)?;
        self.source.append(lines)?;
        self.insert(entries);
        Ok(())
    }

    fn add_entries(&mut self, entries: Vec<NesSymbol>) -> Result<(), String> {
        self.check_entries(&entries)?;
        self.insert(entries);
        Ok(())
    }

    fn check_entries(&self, entries: &[NesSymbol]) -> Result<(), String> {
        if self.count + entries.len() > MAX_SYMBOLS {
            return Err("too many NES symbols".into());
        }
        Ok(())
    }

    fn insert(&mut self, entries: Vec<NesSymbol>) {
        self.count += entries.len();
        for entry in entries {
            if entry.len > 1 {
                self.ranges
                    .entry(entry.location)
                    .or_default()
                    .push(entry.clone());
            }
            self.exact.entry(entry.location).or_default().push(entry);
        }
    }
}

fn bounded(text: &str) -> Result<&str, String> {
    if text.len() > MAX_SIDECAR_BYTES {
        return Err("sidecar exceeds the debugger's size limit".into());
    }
    Ok(text.trim_start_matches('\u{feff}'))
}
