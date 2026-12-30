// SPDX-License-Identifier: MPL-2.0
//! SH-2 names and source lines from the linked ELF of a 32X program.
//!
//! Sidecars are display data: nothing here reaches the machine.
//!
//! # Format rules
//!
//! 1. A linked ELF is `ELFCLASS32`, `ELFDATA2MSB`, `ET_EXEC`, with machine 42
//!    (`EM_SH`) [1]. Every other class, byte order, type or machine is refused.
//!    `e_flags` names the core variant and is not checked, because linkers
//!    leave it zero for mixed input. Confidence: documented.
//! 2. Names come from `.symtab`. A stripped file without usable names there
//!    falls back to `.dynsym` [2]. Only `FUNC`, `OBJECT` and `NOTYPE` symbols
//!    of allocated sections count. Undefined, absolute, common, empty and `.L`
//!    names are ignored. Confidence: documented.
//! 3. DWARF subprograms and labels name only addresses without a symbol. Source
//!    lines come from `.debug_line` versions 2 to 5, uncompressed [3]. Damaged
//!    DWARF leaves the symbol names and one warning.
//! 4. `st_value` is the run address. Load addresses (`p_paddr`) never move a
//!    name, so code copied from ROM to SDRAM is named where it runs.
//! 5. One address shows a function before an object before an untyped label,
//!    then global before weak before local, then by name. The order of the file
//!    does not matter. Confidence: a choice of this debugger.
//! 6. Address bit 29 selects the cache-through copy of the areas that hold the
//!    boot ROM, cartridge, framebuffer and SDRAM [4]. A name belongs to the
//!    storage, so it is bound at both addresses when the current board map
//!    answers both with the same bytes. The caller supplies that map. Nothing
//!    here assumes one.
//! 7. The names are not checked against the loaded program.
//!
//! # References
//!
//! - [1] System V ABI, "ELF Header":
//!   <https://www.sco.com/developers/gabi/latest/ch4.eheader.html>
//! - [2] System V ABI, "Symbol Table":
//!   <https://www.sco.com/developers/gabi/latest/ch4.symtab.html>
//! - [3] DWARF Debugging Information Format, version 5, section 6.2:
//!   <https://dwarfstd.org/doc/DWARF5.pdf>
//! - [4] Hitachi SH7604 hardware manual, section 8, "Cache", address space
//!   and cache-through area. The board map is in
//!   `crates/top-core/src/x32/debugger.rs:160-215`.

use super::{
    SourceLines, linear_dwarf, message,
    qualified::{MAX_ROWS, valid_name},
};
use alloc::{
    collections::BTreeSet,
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::ops::Range;
use elf::{ElfBytes, abi, endian::AnyEndian, string_table::StringTable, symbol::SymbolTable};
use top_host_api::evidence::LocationScope;

/// The most bytes a host should hand over for one ELF file.
pub const MAX_ELF_BYTES: usize = 16 * 1024 * 1024;

const PAGE: u32 = 0x1000;
/// Enough for the whole cartridge area, SDRAM, both framebuffers and boot ROMs.
const MAX_PAGES: usize = 2048;
/// Alignment of the next attempt after an address without storage. Names in
/// between are tried too, because a byte lane can answer alone.
const HOLE: u32 = 16;
const CACHE_THROUGH: u32 = 0x2000_0000;
/// DWARF names sort after every symbol of the same address.
const DWARF_RANK: u8 = u8::MAX;

/// The field order is the display order (format rule 5).
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Entry {
    pub address: u32,
    pub rank: u8,
    pub name: String,
    pub size: Option<u32>,
}

/// The names and source lines of one ELF file, at the addresses it was linked
/// for. Not yet bound to any storage.
#[derive(Clone, Debug)]
pub struct Sh2Elf {
    entries: Vec<Entry>,
    source: SourceLines,
    skipped: usize,
    warnings: Vec<String>,
}

/// A window that receives names and the window they were linked for. Both show
/// the same storage to the same CPU and can be equal.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Sh2Window {
    pub target: LocationScope,
    pub linked: LocationScope,
}

/// The bytes that both windows of a [`Sh2Window`] show.
pub(super) struct Overlap {
    pub linked: Range<u32>,
    pub target: u32,
}

impl Sh2Window {
    /// `None` when the windows share no byte.
    pub(super) fn overlap(self) -> Option<Overlap> {
        let (target, linked) = (self.target, self.linked);
        if target.cpu() != linked.cpu()
            || target.plane().store != linked.plane().store
            || target.unit().get() != 1
            || linked.unit().get() != 1
        {
            return None;
        }
        let end = |scope: LocationScope| {
            let range = scope.logical();
            scope.physical_start() + (range.end - range.start)
        };
        let first = target.physical_start().max(linked.physical_start());
        let last = end(target).min(end(linked));
        let len = last.checked_sub(first).filter(|len| *len != 0)?;
        let at = |scope: LocationScope| scope.logical().start + (first - scope.physical_start());
        // Both ends must fit, so no later addition can overflow.
        u32::try_from(at(target) + len).ok()?;
        Some(Overlap {
            linked: u32::try_from(at(linked)).ok()?..u32::try_from(at(linked) + len).ok()?,
            target: u32::try_from(at(target)).ok()?,
        })
    }
}

impl Sh2Elf {
    /// Read a linked big-endian SH ELF32 file.
    ///
    /// # Errors
    /// Another kind of file, a malformed or oversized one, or one without a
    /// single name or source line.
    pub fn parse(data: &[u8]) -> Result<Self, String> {
        if data.len() > MAX_ELF_BYTES {
            return Err("ELF exceeds the debugger's size limit".into());
        }
        let elf = ElfBytes::<AnyEndian>::minimal_parse(data).map_err(message)?;
        // ELFCLASS32, ELFDATA2MSB.
        if data.get(4..6) != Some(&[1, 2]) || elf.ehdr.e_type != abi::ET_EXEC {
            return Err("expected a linked big-endian ELF32 executable".into());
        }
        if elf.ehdr.e_machine != abi::EM_SH {
            return Err(format!("unsupported ELF machine {}", elf.ehdr.e_machine));
        }
        let mut skipped = 0;
        let mut entries = Vec::new();
        if let Some((table, names)) = elf.symbol_table().map_err(message)? {
            entries = symbols(&elf, &table, &names, &mut skipped)?;
        }
        if entries.is_empty() {
            if let Some((table, names)) = elf.dynamic_symbol_table().map_err(message)? {
                entries = symbols(&elf, &table, &names, &mut skipped)?;
            }
        }
        let mut warnings = Vec::new();
        let mut source = SourceLines::linear();
        match dwarf(&elf, &mut entries) {
            Ok(Ok(lines)) => {
                // Appending sorts the rows, which later queries rely on.
                if let Err(error) = source.append(lines) {
                    warnings.push(format!("DWARF source lines not loaded: {error}"));
                }
            }
            Ok(Err(error)) => warnings.push(format!("DWARF source lines not loaded: {error}")),
            Err(error) => warnings.push(format!("DWARF not loaded: {error}")),
        }
        entries.sort_unstable();
        let mut seen = BTreeSet::new();
        entries.retain(|entry| seen.insert((entry.address, entry.name.clone())));
        if entries.is_empty() && !source.has_data() {
            return Err(warnings
                .pop()
                .unwrap_or_else(|| "no symbols or source lines".into()));
        }
        Ok(Self {
            entries,
            source,
            skipped,
            warnings,
        })
    }

    /// Every name as `(address, name, size)`, by address and then in display
    /// order.
    pub fn symbols(&self) -> impl Iterator<Item = (u32, &str, Option<u32>)> {
        self.entries
            .iter()
            .map(|entry| (entry.address, entry.name.as_str(), entry.size))
    }

    /// Source rows at link addresses.
    #[must_use]
    pub fn source(&self) -> &SourceLines {
        &self.source
    }

    /// Symbols whose spelling the debugger cannot reference.
    #[must_use]
    pub fn skipped(&self) -> usize {
        self.skipped
    }

    /// What was wrong with the DWARF sections.
    #[must_use]
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub(super) fn entries_in(&self, range: &Range<u32>) -> &[Entry] {
        let at = |address: u32| {
            self.entries
                .partition_point(|entry| entry.address < address)
        };
        self.entries
            .get(at(range.start)..at(range.end))
            .unwrap_or_default()
    }

    /// Pair every window this file was linked for with the windows that show
    /// the same storage. `resolve` returns the CPU's current window around an
    /// address, if storage answers there. With `only`, that window is the sole
    /// target. Otherwise the targets are the linked windows and their cached or
    /// cache-through copies (format rule 6).
    ///
    /// # Errors
    /// The names and rows spread over more than 8 MiB of pages.
    pub fn windows(
        &self,
        only: Option<LocationScope>,
        resolve: impl Fn(u32) -> Option<LocationScope>,
    ) -> Result<Vec<Sh2Window>, String> {
        let resolve = |address: u32| {
            resolve(address).filter(|scope| scope.logical().contains(&u64::from(address)))
        };
        let mut found = BTreeSet::new();
        for page in self.pages()? {
            let mut offset = 0;
            while offset < PAGE {
                let address = page * PAGE + offset;
                let Some(linked) = resolve(address) else {
                    let next = (offset | (HOLE - 1)) + 1;
                    let after = self
                        .entries
                        .partition_point(|entry| entry.address <= address);
                    offset = self
                        .entries
                        .get(after)
                        .map_or(next, |entry| next.min(entry.address - page * PAGE));
                    continue;
                };
                let targets = match only {
                    Some(target) => [Some(target), None],
                    None => [Some(linked), alias(linked, &resolve)],
                };
                for target in targets.into_iter().flatten() {
                    let window = Sh2Window { target, linked };
                    if window.overlap().is_some() {
                        found.insert(window);
                    }
                }
                let next = linked.logical().end - u64::from(page * PAGE);
                offset = u32::try_from(next).unwrap_or(PAGE);
            }
        }
        Ok(found.into_iter().collect())
    }

    fn pages(&self) -> Result<BTreeSet<u32>, String> {
        let mut pages: BTreeSet<u32> = self
            .entries
            .iter()
            .map(|entry| entry.address / PAGE)
            .collect();
        if !self.source.add_pages(PAGE, MAX_PAGES, &mut pages) || pages.len() > MAX_PAGES {
            return Err("ELF addresses spread over more than 8 MiB".into());
        }
        Ok(pages)
    }
}

/// The other address of a window whose bytes the cache can hold.
fn alias(
    linked: LocationScope,
    resolve: &impl Fn(u32) -> Option<LocationScope>,
) -> Option<LocationScope> {
    let start = u32::try_from(linked.logical().start).ok()?;
    if start >= 2 * CACHE_THROUGH {
        return None;
    }
    let other = resolve(start ^ CACHE_THROUGH)?;
    let len = |scope: LocationScope| scope.logical().end - scope.logical().start;
    (other.plane() == linked.plane()
        && other.physical_start() == linked.physical_start()
        && len(other) == len(linked))
    .then_some(other)
}

fn symbols(
    elf: &ElfBytes<AnyEndian>,
    table: &SymbolTable<AnyEndian>,
    names: &StringTable,
    skipped: &mut usize,
) -> Result<Vec<Entry>, String> {
    let headers = elf.section_headers().ok_or("missing sections")?;
    let mut entries = Vec::new();
    for index in 0..table.len() {
        let symbol = table.get(index).map_err(message)?;
        if symbol.st_shndx == abi::SHN_UNDEF || symbol.st_shndx >= abi::SHN_LORESERVE {
            continue;
        }
        let kind = match symbol.st_symtype() {
            abi::STT_FUNC => 0,
            abi::STT_OBJECT => 1,
            abi::STT_NOTYPE => 2,
            _ => continue,
        };
        let binding = match symbol.st_bind() {
            abi::STB_GLOBAL => 0,
            abi::STB_WEAK => 1,
            _ => 2,
        };
        let section = headers.get(usize::from(symbol.st_shndx)).map_err(message)?;
        if section.sh_flags & u64::from(abi::SHF_ALLOC) == 0 {
            continue;
        }
        let index = usize::try_from(symbol.st_name).map_err(message)?;
        let name = names.get(index).map_err(message)?;
        if name.is_empty() || name.starts_with(".L") {
            continue;
        }
        if !valid_name(name) {
            *skipped += 1;
            continue;
        }
        if entries.len() == MAX_ROWS {
            return Err("too many symbols".into());
        }
        entries.push(Entry {
            address: u32::try_from(symbol.st_value).map_err(message)?,
            rank: 3 * kind + binding,
            name: name.to_string(),
            size: u32::try_from(symbol.st_size).ok().filter(|size| *size != 0),
        });
    }
    Ok(entries)
}

/// Add DWARF names to addresses without one. The inner error is a damaged line
/// table, which keeps the names.
fn dwarf(
    elf: &ElfBytes<AnyEndian>,
    entries: &mut Vec<Entry>,
) -> Result<Result<SourceLines, String>, String> {
    let named: BTreeSet<u32> = entries.iter().map(|entry| entry.address).collect();
    let mut found = Vec::new();
    let room = MAX_ROWS - entries.len();
    let lines = linear_dwarf(
        elf,
        |pc| pc,
        |address, name| {
            let Ok(address) = u32::try_from(address) else {
                return Err(format!("{name}: address above 32 bits"));
            };
            if named.contains(&address) || name.starts_with(".L") || !valid_name(name) {
                return Ok(());
            }
            if found.len() == room {
                return Err("too many symbols".into());
            }
            found.push(Entry {
                address,
                rank: DWARF_RANK,
                name: name.to_string(),
                size: None,
            });
            Ok(())
        },
    )?;
    entries.append(&mut found);
    Ok(lines)
}
