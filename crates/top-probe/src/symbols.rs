// SPDX-License-Identifier: MPL-2.0
//! CPU-qualified debugger symbols from maps, assembler listings and linked ELFs.
use crate::listing::Cpu;
use alloc::sync::Arc;
use alloc::vec::Vec;
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::{String, ToString},
};
use core::fmt::Display;
use elf::{ElfBytes, abi, endian::AnyEndian};
use gimli::{Dwarf, EndianSlice, RunTimeEndian, Section};

mod asm68k;
mod sdcc;
mod source;
mod vasm;
mod z80;
pub use source::SourceLines;

type DwarfReader<'a> = EndianSlice<'a, RunTimeEndian>;
const MAX_LINE_SECTION: usize = 4 * 1024 * 1024;
const DWARF32_TOMBSTONE: u64 = u32::MAX as u64 - 1;

/// Names can alias one address. At that address the first imported name is
/// displayed. Ambiguous names cannot be used for a breakpoint.
#[derive(Clone, Default, Debug)]
pub struct Symbols {
    maps: BTreeMap<(Cpu, String), (u32, String, usize)>,
    elf_loaded: bool,
    neo_geo: bool,
    labels: BTreeMap<(Cpu, u32), String>,
    names: BTreeMap<(Cpu, String), BTreeMap<u32, String>>,
    z80_source: Arc<SourceLines>,
    source: Arc<SourceLines>,
}

/// A label and its import provenance.
pub struct Symbol<'a> {
    pub name: &'a str,
    pub address: u32,
    pub origin: &'a str,
    pub note: Option<&'static str>,
}

struct TextSymbol<'a> {
    name: &'a str,
    address: u32,
    origin: Option<&'a str>,
}

impl Symbols {
    /// Maximum byte length accepted by the vasm listing importer.
    pub const MAX_VASM_LISTING_BYTES: usize = vasm::MAX_LISTING_BYTES;

    /// Maximum byte length accepted by the Z80 sidecar importers.
    pub const MAX_Z80_SIDECAR_BYTES: usize = z80::MAX_BYTES;

    /// Maximum byte length accepted by the SDCC `.noi` and `.cdb` importers.
    pub const MAX_SDCC_SIDECAR_BYTES: usize = sdcc::MAX_BYTES;

    /// An empty table for the Neo Geo family. The Z80 map there is not the Mega
    /// Drive's, so a Z80 name carries no "outside resident RAM" note and the
    /// import does not warn about it.
    #[must_use]
    pub fn neo_geo() -> Self {
        Self {
            neo_geo: true,
            ..Self::default()
        }
    }

    fn insert(&mut self, cpu: Cpu, address: u32, name: &str, origin: &str) {
        if address <= cpu.mask() {
            self.labels
                .entry((cpu, address))
                .or_insert_with(|| name.into());
        }
        self.names
            .entry((cpu, name.into()))
            .or_default()
            .entry(address)
            .or_insert_with(|| origin.into());
    }

    /// All symbols for one CPU, including aliases, in name and address order.
    pub fn entries(&self, cpu: Cpu) -> impl Iterator<Item = Symbol<'_>> {
        let neo_geo = self.neo_geo;
        self.names
            .range((cpu, String::new())..)
            .take_while(move |((owner, _), _)| *owner == cpu)
            .flat_map(move |((_, name), addresses)| {
                addresses.iter().map(move |(&address, origin)| Symbol {
                    name,
                    address,
                    origin,
                    note: (cpu == Cpu::Z80 && !neo_geo)
                        .then(|| z80::outside_resident_ram(address))
                        .flatten(),
                })
            })
    }

    #[must_use]
    pub fn is_z80_symbol_table(text: &str) -> bool {
        z80::detect(text).is_some()
    }

    #[must_use]
    pub fn is_z88dk_symbol_table(text: &str) -> bool {
        matches!(z80::detect(text), Some(z80::Format::Z88dk))
    }

    /// Import a `SjASMPlus` symbol table or z88dk z80asm map/symbol table.
    /// # Errors
    /// Unrecognized formats, malformed records or debugger size limits.
    pub fn add_z80_symbols(&mut self, file: &str, text: &str) -> Result<Vec<String>, String> {
        let format =
            z80::detect(text).ok_or_else(|| format!("{file}: unknown Z80 symbol format"))?;
        let mut warnings = BTreeSet::new();
        let entries = z80::symbols(text, format, |line, warning| {
            warnings.insert(format!("{file}: line {line}: {warning}"));
        })
        .map_err(|error| format!("{file}: {error}"))?;
        let outside = entries
            .iter()
            .filter(|entry| !self.neo_geo && z80::outside_resident_ram(entry.address).is_some())
            .count();
        if outside != 0 {
            warnings.insert(format!(
                "{file}: {outside} Z80 symbols outside resident RAM ($0000–$1FFF)"
            ));
        }
        for entry in entries {
            self.import_entry(
                file,
                Cpu::Z80,
                entry.address,
                entry.name,
                entry.origin.unwrap_or(file),
                &mut warnings,
            );
        }
        Ok(warnings.into_iter().collect())
    }

    #[must_use]
    pub fn is_sdcc_noi(text: &str) -> bool {
        sdcc::detect_noi(text)
    }

    #[must_use]
    pub fn is_sdcc_cdb(text: &str) -> bool {
        sdcc::detect_cdb(text)
    }

    /// Import Z80 names from an SDCC linker `NoICE` file (`sdld -j`). Returns warnings.
    /// # Errors
    /// Malformed records or debugger size limits.
    pub fn add_sdcc_noi(&mut self, file: &str, text: &str) -> Result<Vec<String>, String> {
        let (entries, outside) = sdcc::noi(text).map_err(|error| format!("{file}: {error}"))?;
        let mut warnings = BTreeSet::new();
        if outside != 0 {
            warnings.insert(format!(
                "{file}: {outside} values above $FFFF are no Z80 addresses and were skipped"
            ));
        }
        for entry in entries {
            self.import_entry(
                file,
                Cpu::Z80,
                entry.address,
                entry.name,
                file,
                &mut warnings,
            );
        }
        Ok(warnings.into_iter().collect())
    }

    /// Import Z80 source lines from an SDCC linker SDCDB file (`sdld -y`): lines
    /// of assembly and of C.
    /// # Errors
    /// Malformed records or debugger size limits.
    pub fn add_sdcc_cdb(&mut self, file: &str, text: &str) -> Result<Vec<String>, String> {
        let lines = sdcc::cdb(text).map_err(|error| format!("{file}: {error}"))?;
        Arc::make_mut(&mut self.z80_source)
            .append(lines)
            .map_err(|error| format!("{file}: {error}"))?;
        Ok(Vec::new())
    }

    /// Import instruction starts from a `SjASMPlus` version 1 SLD file.
    /// # Errors
    /// Unsupported versions, malformed traces or debugger size limits.
    pub fn add_sjasmplus_sld(&mut self, file: &str, text: &str) -> Result<Vec<String>, String> {
        let (lines, omitted) = z80::sld(text).map_err(|error| format!("{file}: {error}"))?;
        Arc::make_mut(&mut self.z80_source)
            .append(lines)
            .map_err(|error| format!("{file}: {error}"))?;
        Ok(if omitted {
            alloc::vec![format!(
                "{file}: skipped ambiguous traces or traces outside Z80 RAM ($0000–$3FFF)"
            )]
        } else {
            Vec::new()
        })
    }

    /// Import a vasm old listing or SN Systems ASM68K fixed-column listing.
    /// # Errors
    /// Unsupported or malformed listings and debugger size limits.
    pub fn add_listing(&mut self, file: &str, text: &str) -> Result<Vec<String>, String> {
        if !asm68k::detect(text) {
            return self.add_vasm_listing(file, text);
        }
        let entries = asm68k::parse(text).map_err(|error| format!("{file}: {error}"))?;
        let mut warnings = BTreeSet::new();
        for entry in entries {
            self.import_entry(
                file,
                Cpu::M68k,
                entry.address,
                entry.name,
                file,
                &mut warnings,
            );
        }
        Ok(warnings.into_iter().collect())
    }

    /// The nearest label on this CPU and the byte offset from it.
    #[must_use]
    pub fn resolve(&self, cpu: Cpu, pc: u32) -> Option<(&str, u32)> {
        let ((_, address), name) = self.labels.range((cpu, 0)..=(cpu, pc)).next_back()?;
        Some((name, pc - address))
    }

    /// Resolve a unique name, optionally qualified with `m68k:` or `z80:`.
    #[must_use]
    pub fn lookup(&self, name: &str) -> Option<(Cpu, u32)> {
        let (filter, name) = if let Some((cpu, name)) = name
            .split_once(':')
            .filter(|(p, _)| matches!(*p, "z80" | "m68k"))
        {
            (Some(if cpu == "z80" { Cpu::Z80 } else { Cpu::M68k }), name)
        } else {
            (None, name)
        };
        let mut result = None;
        for cpu in [Cpu::M68k, Cpu::Z80] {
            if filter.is_some_and(|f| f != cpu) {
                continue;
            }
            if let Some(set) = self.names.get(&(cpu, name.into())) {
                if set.len() != 1 || result.is_some() {
                    return None;
                }
                let (&address, _) = set.first_key_value()?;
                if address > cpu.mask() {
                    return None;
                }
                result = Some((cpu, address));
            }
        }
        result
    }

    /// Add a §4.2.1 text map atomically. Diagnostics carry its filename and line.
    /// # Errors
    /// Malformed lines, out-of-range addresses, and duplicate CPU-qualified names.
    pub fn add_map(&mut self, file: &str, text: &str) -> Result<(), String> {
        let mut pending = alloc::vec::Vec::new();
        let mut seen = BTreeSet::new();
        for (index, line) in text.lines().enumerate() {
            let error = |msg: &str| format!("{file}:{}: {msg}", index + 1);
            let mut fields = line.split('#').next().unwrap_or("").split_whitespace();
            let Some(tag) = fields.next() else { continue };
            if self.elf_loaded {
                return Err(error("load maps before ELF files"));
            }
            let cpu = match tag {
                "m68k" => Cpu::M68k,
                "z80" => Cpu::Z80,
                _ => return Err(error("unknown CPU")),
            };
            let value = fields.next().ok_or_else(|| error("missing address"))?;
            let address = u32::from_str_radix(value, 16)
                .ok()
                .filter(|a| *a <= cpu.mask() && value.bytes().all(|c| c.is_ascii_hexdigit()))
                .ok_or_else(|| error("invalid address"))?;
            let name = fields.next().ok_or_else(|| error("missing label"))?;
            if fields.next().is_some() {
                return Err(error("unexpected text after label"));
            }
            if self.names.contains_key(&(cpu, name.into())) || !seen.insert((cpu, name)) {
                return Err(error("duplicate name"));
            }
            pending.push((cpu, address, name, index + 1));
        }
        for (cpu, address, name, line) in pending {
            self.maps
                .insert((cpu, name.into()), (address, file.into(), line));
            self.insert(cpu, address, name, file);
        }
        Ok(())
    }

    #[must_use]
    pub fn source_lines(&self) -> &SourceLines {
        &self.source
    }

    /// Source coordinates for the named CPU.
    #[must_use]
    pub fn source_lines_for(&self, cpu: Cpu) -> &SourceLines {
        match cpu {
            Cpu::M68k => self.source_lines(),
            Cpu::Z80 => &self.z80_source,
        }
    }

    /// Cache source text via the host that opened the sidecar. The loader receives
    /// the recorded path, the compilation directory (if known), and the
    /// maximum accepted byte count. The host validates both paths before using
    /// them. Read failures stay with the file.
    pub fn load_sources(
        &mut self,
        mut read: impl FnMut(&str, Option<&str>, usize) -> Result<String, String>,
    ) {
        Arc::make_mut(&mut self.source).load_text(&mut read);
        Arc::make_mut(&mut self.z80_source).load_text(read);
    }

    /// Import 68000 labels and source coordinates from a vasm `-Fbin -Lfmt=old` listing.
    /// Returns warnings for conflicting author-map bindings.
    /// # Errors
    /// Unsupported or malformed listings and debugger size limits.
    pub fn add_vasm_listing(&mut self, file: &str, text: &str) -> Result<Vec<String>, String> {
        let vasm::Listing { lines, mut entries } =
            vasm::parse(text).map_err(|error| format!("{file}: {error}"))?;
        Arc::make_mut(&mut self.source)
            .append(lines)
            .map_err(|error| format!("{file}: {error}"))?;
        let cpu = Cpu::M68k;
        for (address, _) in &mut entries {
            *address &= cpu.mask();
        }
        let mut warnings = BTreeSet::new();
        self.import_entries(file, cpu, entries, &mut warnings);
        Ok(warnings.into_iter().collect())
    }

    /// Import a linked 68000 or Z80 executable, including uncompressed DWARF
    /// subprograms and labels. The ELF machine identifies the CPU. Returns
    /// warnings for compressed DWARF and conflicting author-map bindings.
    /// # Errors
    /// Unsupported files, malformed symbol/debug data, or out-of-range addresses.
    pub fn add_elf(&mut self, file: &str, data: &[u8]) -> Result<Vec<String>, String> {
        self.import_elf(file, data)
            .map_err(|error| format!("{file}: {error}"))
    }

    fn import_elf(&mut self, file: &str, data: &[u8]) -> Result<Vec<String>, String> {
        let elf = ElfBytes::<AnyEndian>::minimal_parse(data).map_err(message)?;
        let cpu = match elf.ehdr.e_machine {
            abi::EM_68K => Cpu::M68k,
            abi::EM_Z80 => Cpu::Z80,
            m => return Err(format!("unsupported ELF machine {m}")),
        };
        if elf.ehdr.e_type != abi::ET_EXEC {
            return Err("expected a linked ELF executable".into());
        }
        let mut entries = alloc::vec::Vec::new();
        for (syms, names) in [
            elf.symbol_table().map_err(message)?,
            elf.dynamic_symbol_table().map_err(message)?,
        ]
        .into_iter()
        .flatten()
        {
            for i in 0..syms.len() {
                let sym = syms.get(i).map_err(message)?;
                if sym.st_shndx == abi::SHN_UNDEF
                    || sym.st_shndx >= abi::SHN_LORESERVE
                    || !matches!(
                        sym.st_symtype(),
                        abi::STT_FUNC | abi::STT_OBJECT | abi::STT_NOTYPE
                    )
                {
                    continue;
                }
                let section = elf
                    .section_headers()
                    .ok_or("missing sections")?
                    .get(usize::from(sym.st_shndx))
                    .map_err(message)?;
                if section.sh_flags & u64::from(abi::SHF_ALLOC) != 0 {
                    add_entry(
                        &mut entries,
                        cpu,
                        sym.st_value,
                        names.get(sym.st_name as usize).map_err(message)?,
                    )?;
                }
            }
        }
        // GNU ld gives discarded code a DWARF address of 0. Keep 0 only
        // when an allocated section starts there.
        let zero_is_mapped = elf.section_headers().is_some_and(|headers| {
            headers.iter().any(|h| {
                h.sh_flags & u64::from(abi::SHF_ALLOC) != 0 && h.sh_addr == 0 && h.sh_size != 0
            })
        });
        let mut warnings = BTreeSet::new();
        if let Some(warning) = self.import_dwarf(&elf, file, cpu, zero_is_mapped, &mut entries)? {
            warnings.insert(warning);
        }
        self.import_entries(file, cpu, entries, &mut warnings);
        self.elf_loaded = true;
        Ok(warnings.into_iter().collect())
    }

    fn import_entries(
        &mut self,
        file: &str,
        cpu: Cpu,
        entries: Vec<(u32, String)>,
        warnings: &mut BTreeSet<String>,
    ) {
        for (address, name) in entries {
            self.import_entry(file, cpu, address, &name, file, warnings);
        }
    }

    fn import_entry(
        &mut self,
        file: &str,
        cpu: Cpu,
        address: u32,
        name: &str,
        origin: &str,
        warnings: &mut BTreeSet<String>,
    ) {
        if let Some((mapped, map, line)) = self.maps.get(&(cpu, name.into()))
            && *mapped != address
        {
            warnings.insert(format!(
                "{file}: {cpu}:{name} at ${address:X} conflicts with {map}:{line} at ${mapped:X}"
            ));
        } else {
            self.insert(cpu, address, name, origin);
        }
    }

    fn import_dwarf(
        &mut self,
        elf: &ElfBytes<AnyEndian>,
        file: &str,
        cpu: Cpu,
        zero_is_mapped: bool,
        entries: &mut Vec<(u32, String)>,
    ) -> Result<Option<String>, String> {
        if let Some(section) = compressed_dwarf_section(elf)? {
            self.set_source_diagnostic(None);
            return Ok(Some(format!(
                "{file}: compressed DWARF ({section}) is unsupported; skipping DWARF"
            )));
        }
        let gather_lines = cpu == Cpu::M68k
            && elf
                .section_header_by_name(".debug_line")
                .map_err(message)?
                .is_some();
        let mut lines = Ok(SourceLines::default());
        let elf_entries = entries.len();
        let imported = dwarf_symbols(elf, gather_lines.then_some(&mut lines), |address, name| {
            if discarded_dwarf_address(address, zero_is_mapped) {
                Ok(())
            } else {
                add_entry(entries, cpu, address, name)
            }
        });
        if !gather_lines {
            imported?;
            self.set_source_diagnostic(None);
            return Ok(None);
        }
        if imported.is_err() {
            entries.truncate(elf_entries);
        }
        let imported_lines = imported
            .and(lines)
            .and_then(|lines| Arc::make_mut(&mut self.source).append(lines));
        let diagnostic = imported_lines
            .err()
            .map(|error| format!("{file}: DWARF source lines not loaded: {error}"));
        self.set_source_diagnostic(diagnostic.clone());
        Ok(diagnostic)
    }

    fn set_source_diagnostic(&mut self, diagnostic: Option<String>) {
        if self.source.diagnostic != diagnostic {
            Arc::make_mut(&mut self.source).diagnostic = diagnostic;
        }
    }
}
fn add_entry(
    entries: &mut Vec<(u32, String)>,
    cpu: Cpu,
    address: u64,
    name: &str,
) -> Result<(), String> {
    // The 68000 drives only A23-A1 (crates/top-m68000/src/state.rs §2.1, `PC`). Work RAM
    // linked at $FFFF0000, for absolute short addressing, is $FF0000.
    let addr = u32::try_from(address)
        .ok()
        .map(|a| if cpu == Cpu::M68k { a & cpu.mask() } else { a })
        .filter(|a| *a <= cpu.mask())
        .ok_or_else(|| format!("{name}: address outside {cpu} space"))?;
    if !name.is_empty() {
        entries.push((addr, name.to_string()));
    }
    Ok(())
}

fn discarded_dwarf_address(address: u64, zero_is_mapped: bool) -> bool {
    // GNU ld uses zero. LLD uses all ones, or all ones less one in ranges.
    address == 0 && !zero_is_mapped
        || (DWARF32_TOMBSTONE..=u64::from(u32::MAX)).contains(&address)
        || address >= u64::MAX - 1
}

fn message(error: impl Display) -> String {
    error.to_string()
}

fn compressed_dwarf_section<'a>(elf: &ElfBytes<'a, AnyEndian>) -> Result<Option<&'a str>, String> {
    let (Some(headers), Some(names)) = elf.section_headers_with_strtab().map_err(message)? else {
        return Ok(None);
    };
    for header in headers {
        let name = names.get(header.sh_name as usize).map_err(message)?;
        if name.starts_with(".zdebug_")
            || (name.starts_with(".debug_")
                && header.sh_flags & u64::from(abi::SHF_COMPRESSED) != 0)
        {
            return Ok(Some(name));
        }
    }
    Ok(None)
}

fn dwarf_symbols(
    elf: &ElfBytes<AnyEndian>,
    mut lines: Option<&mut Result<SourceLines, String>>,
    mut add: impl FnMut(u64, &str) -> Result<(), String>,
) -> Result<(), String> {
    let endian = match elf.ehdr.endianness {
        AnyEndian::Little => RunTimeEndian::Little,
        AnyEndian::Big => RunTimeEndian::Big,
    };
    let dwarf = Dwarf::load(|id| -> Result<_, String> {
        let bytes = if let Some(header) = elf.section_header_by_name(id.name()).map_err(message)? {
            elf.section_data(&header).map_err(message)?.0
        } else {
            &[]
        };
        if id == gimli::SectionId::DebugLine && lines.is_some() && bytes.len() > MAX_LINE_SECTION {
            return Err("DWARF line section exceeds the debugger's size limit".into());
        }
        Ok(EndianSlice::new(bytes, endian))
    })?;
    let mut units = dwarf.units();
    let mut programs = BTreeSet::new();
    while let Some(header) = units.next().map_err(message)? {
        let mut unit = dwarf.unit(header).map_err(message)?;
        if let Some(result) = &mut lines
            && let Ok(table) = result
            && let Some(program) = unit.line_program.take()
            && programs.insert(program.header().offset().0)
            && let Err(error) = table.read_program(&dwarf, &unit, program)
        {
            **result = Err(error);
        }
        let mut dies = unit.entries();
        while let Some((_, entry)) = dies.next_dfs().map_err(message)? {
            if !matches!(entry.tag(), gimli::DW_TAG_subprogram | gimli::DW_TAG_label) {
                continue;
            }
            let Some(name) = entry.attr_value(gimli::DW_AT_name).map_err(message)? else {
                continue;
            };
            let name = dwarf
                .attr_string(&unit, name)
                .map_err(message)?
                .to_string()
                .map_err(message)?;
            if let Some(value) = entry.attr_value(gimli::DW_AT_low_pc).map_err(message)? {
                if let Some(address) = dwarf.attr_address(&unit, value).map_err(message)? {
                    add(address, name)?;
                }
            } else if let Some(range) = dwarf
                .die_ranges(&unit, entry)
                .map_err(message)?
                .next()
                .map_err(message)?
            {
                add(range.begin, name)?;
            }
        }
    }
    if let Some(result) = lines
        && programs.is_empty()
        && !dwarf.debug_line.reader().is_empty()
    {
        *result = Err("no compilation unit references the DWARF line section".into());
    }
    Ok(())
}
