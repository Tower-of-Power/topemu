// SPDX-License-Identifier: MPL-2.0
//! PC-FX V810 debugger symbols and source coordinates.
//!
//! Sidecars are display data: nothing here reaches the machine.
//!
//! # Format rules
//!
//! 1. A linked ELF is `ELFCLASS32`, little-endian, `ET_EXEC`, with machine
//!    `0x9081` (the V810 value of the pinned GNU toolchain, see
//!    `docs/tools/V810-GCC.md`) or 36 (`EM_V800`, the value the ELF registry
//!    gives NEC's V800 series) [1, 2]. The other V850 values are refused.
//!    Confidence: the toolchain value is read from its pinned patch; the
//!    registry value is documented.
//! 2. Names come from `FUNC`, `OBJECT` and `NOTYPE` symbols of allocated
//!    sections and from DWARF subprograms and labels. `.L` names and absolute
//!    symbols are skipped. Source lines come from `.debug_line` through the
//!    reader the other ELF importers use (DWARF 2 to 5, uncompressed).
//! 3. A text map has one `v810 ADDRESS name` per line, the address in
//!    hexadecimal and `#` starting a comment. Maps are read before ELF files
//!    and their bindings win.
//! 4. Addresses are full 32-bit CPU addresses. The boot ROM answers the whole
//!    of `0xF000_0000..=0xFFFF_FFFF` with 1 MiB repeated (the board map in
//!    `top-core`), so every address in that range is folded onto
//!    `0xFFF0_0000..=0xFFFF_FFFF`, on import and on query. Main RAM has no
//!    mirror. A program that runs from another mirror therefore shows the same
//!    names, and a line breakpoint names the folded address only.
//!
//! # References
//!
//! - [1] System V ABI, "ELF Header", `e_machine`:
//!   <https://www.sco.com/developers/gabi/latest/ch4.eheader.html>
//! - [2] `jbrandwood/v810-gcc` at `7d37f0ed46d862c81e309136b441994f18a0af25`,
//!   `patch/binutils-2.27-v810.patch`.

use super::{
    SourceLines, compressed_dwarf_section, discarded_dwarf_address, dwarf_symbols, message,
};
use alloc::{
    collections::{BTreeMap, BTreeSet, btree_map::Entry},
    format,
    string::{String, ToString},
    vec::Vec,
};
use elf::{ElfBytes, abi, endian::AnyEndian};

/// `e_machine` of the pinned GNU V810 toolchain.
pub const EM_PCFX_V810: u16 = 0x9081;
/// The extensions of the sidecars a host looks for beside an image.
pub const SIDECAR_EXTENSIONS: [&str; 3] = ["map", "sym", "elf"];
/// The most bytes a host should hand over for one text map.
pub const MAX_MAP_BYTES: usize = 8 * 1024 * 1024;
/// The most bytes a host should hand over for one ELF file.
pub const MAX_ELF_BYTES: usize = 16 * 1024 * 1024;
/// The most bindings one program carries.
pub const MAX_SYMBOLS: usize = 65_536;
/// A name never reaches this far from its address.
pub const MAX_DISTANCE: u32 = 0x1_0000;

const BOOT_ROM_REGION: u32 = 0xf000_0000;
const BOOT_ROM_FOLD: u32 = 0x0ff0_0000;

/// Fold a boot ROM mirror onto the highest one (format rule 4).
#[must_use]
pub const fn canonical(address: u32) -> u32 {
    if address >= BOOT_ROM_REGION {
        address | BOOT_ROM_FOLD
    } else {
        address
    }
}

/// A name and where it lives.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct V810Symbol<'a> {
    pub name: &'a str,
    pub address: u32,
    /// The file the name came from.
    pub origin: &'a str,
}

/// Names and source lines of one PC-FX program. Names can alias an address,
/// where the first imported one is displayed.
#[derive(Clone, Debug)]
pub struct V810Symbols {
    maps: BTreeMap<String, (u32, String, usize)>,
    elf_loaded: bool,
    labels: BTreeMap<u32, String>,
    names: BTreeMap<String, BTreeMap<u32, String>>,
    count: usize,
    source: SourceLines,
}

impl Default for V810Symbols {
    fn default() -> Self {
        Self {
            maps: BTreeMap::new(),
            elf_loaded: false,
            labels: BTreeMap::new(),
            names: BTreeMap::new(),
            count: 0,
            source: SourceLines::linear(),
        }
    }
}

impl V810Symbols {
    /// All names, including aliases, in name and address order.
    pub fn entries(&self) -> impl Iterator<Item = V810Symbol<'_>> {
        self.names.iter().flat_map(|(name, addresses)| {
            addresses.iter().map(move |(&address, origin)| V810Symbol {
                name,
                address,
                origin,
            })
        })
    }

    /// The address a name means, when it means exactly one.
    #[must_use]
    pub fn lookup(&self, name: &str) -> Option<u32> {
        let addresses = self.names.get(name)?;
        match (addresses.len(), addresses.first_key_value()) {
            (1, Some((&address, _))) => Some(address),
            _ => None,
        }
    }

    /// The nearest name at or before `pc` and the distance from it, below
    /// [`MAX_DISTANCE`].
    #[must_use]
    pub fn resolve(&self, pc: u32) -> Option<(&str, u32)> {
        let pc = canonical(pc);
        let (&address, name) = self.labels.range(..=pc).next_back()?;
        let distance = pc - address;
        (distance < MAX_DISTANCE).then_some((name.as_str(), distance))
    }

    /// The file and line that produced the byte at `pc`.
    #[must_use]
    pub fn line_for(&self, pc: u32) -> Option<(&str, u32)> {
        self.source.line_for(canonical(pc))
    }

    /// Where to stop for a line of `file`, given as recorded or as a unique
    /// suffix such as its base name. A line without code binds to the next one
    /// that has some; the first value is the line it bound to.
    #[must_use]
    pub fn line_addresses(&self, file: &str, line: u32) -> Option<(u32, Vec<u32>)> {
        let file = self.source.resolve_file(file)?;
        let (actual, ranges) = self.source.code_at_or_after(file, line)?;
        Some((actual, ranges.iter().map(|range| range.start).collect()))
    }

    /// The source table, for excerpts and diagnostics. Its queries take
    /// [`canonical`] addresses.
    #[must_use]
    pub fn source(&self) -> &SourceLines {
        &self.source
    }

    /// Cache source text through the host that opened the sidecar, as
    /// [`super::Symbols::load_sources`] does.
    pub fn load_sources(
        &mut self,
        read: impl FnMut(&str, Option<&str>, usize) -> Result<String, String>,
    ) {
        self.source.load_text(read);
    }

    /// Import the files a host found beside an image as `(name, bytes)` pairs.
    /// Text maps are read before ELF files, whatever order they arrive in. A
    /// file that fails to import does not stop the others; the result holds
    /// every message.
    pub fn import<'a>(
        &mut self,
        files: impl IntoIterator<Item = (&'a str, &'a [u8])>,
    ) -> Vec<String> {
        let (elfs, maps): (Vec<_>, Vec<_>) = files
            .into_iter()
            .partition(|(_, bytes)| bytes.starts_with(b"\x7fELF"));
        let mut messages = Vec::new();
        for (name, bytes) in maps {
            let result = core::str::from_utf8(bytes)
                .map_err(|_| format!("{name}: invalid UTF-8"))
                .and_then(|text| {
                    if is_text_map(text) {
                        self.add_map(name, text)
                    } else {
                        Err(format!("{name}: not a TopEmu text map"))
                    }
                });
            if let Err(error) = result {
                messages.push(format!("symbols not loaded: {error}"));
            }
        }
        for (name, bytes) in elfs {
            match self.add_elf(name, bytes) {
                Ok(warnings) => messages.extend(warnings),
                Err(error) => messages.push(format!("symbols not loaded: {error}")),
            }
        }
        messages
    }

    /// Add a text map, all of it or none of it.
    ///
    /// # Errors
    /// Oversized or malformed text, duplicate names, more than
    /// [`MAX_SYMBOLS`] bindings, or a map after an ELF file.
    pub fn add_map(&mut self, file: &str, text: &str) -> Result<(), String> {
        if text.len() > MAX_MAP_BYTES {
            return Err(format!("{file}: file is too large"));
        }
        let mut pending = Vec::new();
        let mut seen = BTreeSet::new();
        for (index, line) in text.lines().enumerate() {
            let error = |message: &str| format!("{file}:{}: {message}", index + 1);
            let mut fields = line.split('#').next().unwrap_or("").split_whitespace();
            let Some(tag) = fields.next() else { continue };
            if self.elf_loaded {
                return Err(error("load maps before ELF files"));
            }
            if tag != "v810" {
                return Err(error("unknown CPU"));
            }
            let value = fields.next().ok_or_else(|| error("missing address"))?;
            let address = u32::from_str_radix(value, 16)
                .ok()
                .filter(|_| value.bytes().all(|byte| byte.is_ascii_hexdigit()))
                .ok_or_else(|| error("invalid address"))?;
            let name = fields.next().ok_or_else(|| error("missing label"))?;
            if fields.next().is_some() {
                return Err(error("unexpected text after label"));
            }
            if self.names.contains_key(name) || !seen.insert(name) {
                return Err(error("duplicate name"));
            }
            pending.push((canonical(address), name, index + 1));
        }
        if self.count + pending.len() > MAX_SYMBOLS {
            return Err(format!("{file}: too many symbols"));
        }
        for (address, name, line) in pending {
            self.maps.insert(name.into(), (address, file.into(), line));
            self.insert(address, name, file);
        }
        Ok(())
    }

    /// Import a linked V810 ELF file. Returns warnings for unreadable DWARF,
    /// which leaves the symbol table's names, and for bindings a text map
    /// overrides.
    ///
    /// # Errors
    /// Unsupported or malformed files and debugger size limits. Nothing is
    /// imported then.
    pub fn add_elf(&mut self, file: &str, data: &[u8]) -> Result<Vec<String>, String> {
        self.import_elf(file, data)
            .map_err(|error| format!("{file}: {error}"))
    }

    fn import_elf(&mut self, file: &str, data: &[u8]) -> Result<Vec<String>, String> {
        if data.len() > MAX_ELF_BYTES {
            return Err("ELF exceeds the debugger's size limit".into());
        }
        let elf = ElfBytes::<AnyEndian>::minimal_parse(data).map_err(message)?;
        if !matches!(elf.ehdr.e_machine, EM_PCFX_V810 | abi::EM_V800) {
            return Err(format!("unsupported ELF machine {}", elf.ehdr.e_machine));
        }
        // ELFCLASS32, ELFDATA2LSB.
        if data.get(4..6) != Some(&[1, 1]) || elf.ehdr.e_type != abi::ET_EXEC {
            return Err("expected a linked little-endian ELF32 executable".into());
        }
        let mut entries = elf_entries(&elf)?;
        let mut warnings = BTreeSet::new();
        let mut lines = SourceLines::linear();
        match dwarf(&elf) {
            Ok((names, source)) => {
                entries.extend(names);
                match source {
                    Ok(source) => lines = source,
                    Err(error) => {
                        warnings.insert(format!("{file}: DWARF source lines not loaded: {error}"));
                    }
                }
            }
            Err(error) => {
                warnings.insert(format!("{file}: DWARF not loaded: {error}"));
            }
        }
        if self.count + entries.len() > MAX_SYMBOLS {
            return Err("too many symbols".into());
        }
        if let Err(error) = self.source.append(lines) {
            warnings.insert(format!("{file}: DWARF source lines not loaded: {error}"));
        }
        for (address, name) in entries {
            if let Some((mapped, map, line)) = self.maps.get(&name)
                && *mapped != address
            {
                warnings.insert(format!(
                    "{file}: v810:{name} at ${address:08X} conflicts with {map}:{line} at ${mapped:08X}"
                ));
            } else {
                self.insert(address, &name, file);
            }
        }
        self.elf_loaded = true;
        Ok(warnings.into_iter().collect())
    }

    fn insert(&mut self, address: u32, name: &str, origin: &str) {
        self.labels.entry(address).or_insert_with(|| name.into());
        let addresses = self.names.entry(name.into()).or_default();
        if let Entry::Vacant(entry) = addresses.entry(address) {
            entry.insert(origin.into());
            self.count += 1;
        }
    }
}

/// Whether the first line that is not blank or a comment carries the map tag.
fn is_text_map(text: &str) -> bool {
    text.lines()
        .find_map(|line| {
            line.split('#')
                .next()
                .unwrap_or("")
                .split_whitespace()
                .next()
        })
        .is_none_or(|tag| tag == "v810")
}

fn push(entries: &mut Vec<(u32, String)>, address: u64, name: &str) -> Result<(), String> {
    if name.is_empty() || name.starts_with(".L") {
        return Ok(());
    }
    if entries.len() == MAX_SYMBOLS {
        return Err("too many symbols".into());
    }
    let address = u32::try_from(address).map_err(|_| format!("{name}: address above 32 bits"))?;
    entries.push((canonical(address), name.to_string()));
    Ok(())
}

fn elf_entries(elf: &ElfBytes<AnyEndian>) -> Result<Vec<(u32, String)>, String> {
    let mut entries = Vec::new();
    let Some((table, names)) = elf.symbol_table().map_err(message)? else {
        return Ok(entries);
    };
    let headers = elf.section_headers().ok_or("missing sections")?;
    for index in 0..table.len() {
        let symbol = table.get(index).map_err(message)?;
        if symbol.st_shndx == abi::SHN_UNDEF
            || symbol.st_shndx >= abi::SHN_LORESERVE
            || !matches!(
                symbol.st_symtype(),
                abi::STT_FUNC | abi::STT_OBJECT | abi::STT_NOTYPE
            )
        {
            continue;
        }
        let section = headers.get(usize::from(symbol.st_shndx)).map_err(message)?;
        if section.sh_flags & u64::from(abi::SHF_ALLOC) != 0 {
            let name = names.get(symbol.st_name as usize).map_err(message)?;
            push(&mut entries, symbol.st_value, name)?;
        }
    }
    Ok(entries)
}

type Dwarf = (Vec<(u32, String)>, Result<SourceLines, String>);

/// DWARF names and source lines. A bad line table keeps the names.
fn dwarf(elf: &ElfBytes<AnyEndian>) -> Result<Dwarf, String> {
    if let Some(section) = compressed_dwarf_section(elf)? {
        return Err(format!("compressed section {section} is unsupported"));
    }
    // Zero is GNU ld's address for discarded code, unless a section is there.
    let zero_is_mapped = elf.section_headers().is_some_and(|headers| {
        headers.iter().any(|header| {
            header.sh_addr == 0
                && header.sh_size != 0
                && header.sh_flags & u64::from(abi::SHF_ALLOC) != 0
        })
    });
    let mut names = Vec::new();
    let mut lines = Ok(if zero_is_mapped {
        SourceLines::linear_from_zero()
    } else {
        SourceLines::linear()
    });
    let has_lines = elf
        .section_header_by_name(".debug_line")
        .map_err(message)?
        .is_some();
    dwarf_symbols(
        elf,
        has_lines.then_some(&mut lines),
        |(pc, len)| Some((canonical(pc), len)),
        |address, name| {
            if discarded_dwarf_address(address, zero_is_mapped) {
                Ok(())
            } else {
                push(&mut names, address, name)
            }
        },
    )?;
    Ok((names, lines))
}
