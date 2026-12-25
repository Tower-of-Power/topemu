// SPDX-License-Identifier: MPL-2.0
//! GBA sidecars. Linked ARM ELF32 symbols and DWARF use execution addresses,
//! including code copied from ROM to IWRAM or EWRAM at startup. ARM ELF function
//! values may carry the Thumb bit. Mapping symbols are metadata, and odd data
//! addresses remain intact. GNU ld maps and agbcc projects' objdump-derived
//! .sym files supply names when DWARF is unavailable.
//!
//! References: Arm AAELF32 §5.5 and §5.6, GNU ld --print-map, and
//! pret/pokeemerald Makefile (the `syms` target).

use super::{SourceLines, compressed_dwarf_section, dwarf_symbols, message};
use alloc::{collections::BTreeMap, format, string::String, vec::Vec};
use elf::{ElfBytes, abi, endian::AnyEndian};

pub const SIDECAR_EXTENSIONS: [&str; 3] = ["elf", "map", "sym"];
pub const MAX_SIDECAR_BYTES: usize = 64 * 1024 * 1024;
const MAX_SYMBOLS: usize = 262_144;
// Legacy ARM ELF marks Thumb functions with a processor-specific symbol type.
const STT_ARM_TFUNC: u8 = 13;

#[derive(Clone, Debug)]
pub struct GbaSymbols {
    names: BTreeMap<String, BTreeMap<u32, String>>,
    count: usize,
    labels: BTreeMap<u32, String>,
    source: SourceLines,
}

impl Default for GbaSymbols {
    fn default() -> Self {
        Self {
            names: BTreeMap::new(),
            count: 0,
            labels: BTreeMap::new(),
            source: SourceLines::linear(),
        }
    }
}

impl GbaSymbols {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.count == 0 && !self.source.has_data()
    }

    #[must_use]
    pub fn lookup(&self, name: &str) -> Option<u32> {
        let addresses = self.names.get(name)?;
        (addresses.len() == 1)
            .then(|| addresses.keys().next().copied())
            .flatten()
    }

    /// All imported bindings as name, CPU address and origin file.
    pub fn entries(&self) -> impl Iterator<Item = (&str, u32, &str)> {
        self.names.iter().flat_map(|(name, addresses)| {
            addresses
                .iter()
                .map(move |(&address, origin)| (name.as_str(), address, origin.as_str()))
        })
    }

    /// Find a cartridge's sidecars through host-supplied bounded readers.
    /// Missing files are routine. Individual import errors become diagnostics.
    pub fn load(
        image_name: &str,
        mut read: impl FnMut(&str, usize) -> Result<Option<Vec<u8>>, String>,
        source: impl FnMut(&str, Option<&str>, usize) -> Result<String, String>,
    ) -> (Self, Vec<String>) {
        let stem = image_name
            .rsplit_once('.')
            .map_or(image_name, |(stem, _)| stem);
        let mut symbols = GbaSymbols::default();
        let mut messages = Vec::new();
        for extension in SIDECAR_EXTENSIONS {
            for candidate in
                [stem, image_name]
                    .into_iter()
                    .take(if stem == image_name { 1 } else { 2 })
            {
                let name = format!("{candidate}.{extension}");
                match read(&name, MAX_SIDECAR_BYTES) {
                    Ok(None) => {}
                    Ok(Some(bytes)) => match symbols.import_named(&name, &bytes) {
                        Ok(warnings) => {
                            messages.extend(
                                warnings
                                    .into_iter()
                                    .map(|warning| format!("{name}: {warning}")),
                            );
                            break;
                        }
                        Err(error) => messages.push(format!("{name}: {error}")),
                    },
                    Err(error) => messages.push(format!("{name}: {error}")),
                }
            }
        }
        symbols.load_sources(source);
        (symbols, messages)
    }

    #[must_use]
    pub fn resolve(&self, pc: u32) -> Option<(&str, u32)> {
        let (&start, name) = self.labels.range(..=pc).next_back()?;
        (start >> 24 == pc >> 24 && pc - start < 0x10000).then_some((name, pc - start))
    }

    #[must_use]
    pub const fn source(&self) -> &SourceLines {
        &self.source
    }

    pub fn load_sources(
        &mut self,
        read: impl FnMut(&str, Option<&str>, usize) -> Result<String, String>,
    ) {
        self.source.load_text(read);
    }

    /// Imports one sidecar at a time. Return DWARF warnings separately so its
    /// symbol table can be used even if compiled without readable debug info.
    ///
    /// # Errors
    /// Unsupported or malformed input, or a sidecar exceeding the size limit.
    pub fn import(&mut self, data: &[u8]) -> Result<Vec<String>, String> {
        self.import_named("In-memory sidecar", data)
    }

    fn import_named(&mut self, origin: &str, data: &[u8]) -> Result<Vec<String>, String> {
        if data.len() > MAX_SIDECAR_BYTES {
            return Err("GBA sidecar exceeds the size limit".into());
        }
        if data.starts_with(b"\x7fELF") {
            return self.add_elf(origin, data);
        }
        let text = core::str::from_utf8(data).map_err(message)?;
        let mut in_map = false;
        let mut entries = Vec::new();
        for line in text.lines() {
            if line.trim() == "Linker script and memory map" {
                in_map = true;
            }
            if let Some((address, name)) = text_symbol(line, in_map) {
                if entries.len() == MAX_SYMBOLS {
                    return Err("too many GBA symbols".into());
                }
                entries.push((address, name));
            }
        }
        if entries.is_empty() {
            return Err("no GBA symbols found".into());
        }
        for (address, name) in entries {
            self.insert(address, name, origin);
        }
        Ok(Vec::new())
    }

    fn insert(&mut self, address: u32, name: &str, origin: &str) {
        if name.starts_with('$') || name.starts_with(".L") || name.is_empty() {
            return;
        }
        if self.count >= MAX_SYMBOLS {
            return;
        }
        let addresses = self.names.entry(name.into()).or_default();
        if let alloc::collections::btree_map::Entry::Vacant(entry) = addresses.entry(address) {
            entry.insert(origin.into());
            self.labels.entry(address).or_insert_with(|| name.into());
            self.count += 1;
        }
    }

    fn add_elf(&mut self, origin: &str, data: &[u8]) -> Result<Vec<String>, String> {
        let elf = ElfBytes::<AnyEndian>::minimal_parse(data).map_err(message)?;
        if data.get(4..6) != Some(&[1, 1])
            || elf.ehdr.e_type != abi::ET_EXEC
            || elf.ehdr.e_machine != abi::EM_ARM
        {
            return Err("expected a linked little-endian ARM ELF32 executable".into());
        }
        let mut entries = Vec::new();
        if let Some((table, strings)) = elf.symbol_table().map_err(message)? {
            if table.len() > MAX_SYMBOLS {
                return Err("too many GBA ELF symbols".into());
            }
            let headers = elf.section_headers().ok_or("missing ELF section headers")?;
            for index in 0..table.len() {
                let symbol = table.get(index).map_err(message)?;
                let kind = symbol.st_symtype();
                if symbol.st_shndx == abi::SHN_UNDEF
                    || symbol.st_shndx >= abi::SHN_LORESERVE
                    || !matches!(
                        kind,
                        abi::STT_FUNC | abi::STT_OBJECT | abi::STT_NOTYPE | STT_ARM_TFUNC
                    )
                {
                    continue;
                }
                let section = headers.get(usize::from(symbol.st_shndx)).map_err(message)?;
                if section.sh_flags & u64::from(abi::SHF_ALLOC) == 0 {
                    continue;
                }
                let name = strings.get(symbol.st_name as usize).map_err(message)?;
                let address = u32::try_from(symbol.st_value).map_err(message)?;
                entries.push((
                    if matches!(kind, abi::STT_FUNC | STT_ARM_TFUNC) {
                        address & !1
                    } else {
                        address
                    },
                    name,
                ));
            }
        }

        let compressed = compressed_dwarf_section(&elf)?;
        for (address, name) in entries {
            self.insert(address, name, origin);
        }
        let mut warnings = Vec::new();
        if let Some(section) = compressed {
            warnings.push(format!("compressed DWARF section {section} is unsupported"));
            return Ok(warnings);
        }
        let mut lines = Ok(SourceLines::linear());
        if let Err(error) = dwarf_symbols(
            &elf,
            Some(&mut lines),
            |(pc, len)| matches!(pc >> 24, 2 | 3 | 8..=13).then_some((pc & !1, len)),
            |address, name| {
                if let Ok(address) = u32::try_from(address)
                    && matches!(address >> 24, 2 | 3 | 8..=13)
                    && !self.names.contains_key(name)
                {
                    self.insert(address & !1, name, origin);
                }
                Ok(())
            },
        ) {
            warnings.push(format!("GBA DWARF: {error}"));
        }
        if let Err(error) = lines.and_then(|table| self.source.append(table)) {
            warnings.push(format!("GBA source lines: {error}"));
        }
        Ok(warnings)
    }
}

fn hex(field: &str) -> Option<u32> {
    u32::from_str_radix(field.strip_prefix("0x").unwrap_or(field), 16).ok()
}

fn text_symbol(line: &str, in_map: bool) -> Option<(u32, &str)> {
    let line = line.split('#').next()?;
    let mut fields = line.split_whitespace();
    let first = fields.next()?;
    let address = hex(if first == "arm" {
        fields.next()?
    } else {
        first
    })?;
    let second = fields.next()?;
    let name = match (fields.next(), fields.next()) {
        (None, None) if !in_map || first.starts_with("0x") => second,
        (Some(_), None) if !in_map && second.len() == 1 => line.split_whitespace().last()?,
        (Some(size), Some(name)) if !in_map && second.len() == 1 && hex(size).is_some() => name,
        (Some("="), _) if in_map && first.starts_with("0x") => second,
        _ => return None,
    };
    (matches!(address >> 24, 2 | 3 | 8..=13)
        && !name.starts_with(['.', '*', '$'])
        && !name.contains(['(', ')', '/', '='])
        && !name.as_bytes().first().is_some_and(u8::is_ascii_digit))
    .then_some((address, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_linked_ram_and_rom_bindings_and_ignores_map_sections() {
        let mut symbols = GbaSymbols::default();
        symbols.import(b"Linker script and memory map\n.iwram 0x03000000 0x40 load address 0x08001000\n 0x03000004 hot_loop\n 0x03000011 byte_flag = .\n").unwrap();
        symbols
            .import(b"08000200 g 00000014 entry_point\n02000003 g 00000001 byte_object\n")
            .unwrap();
        assert_eq!(symbols.lookup("entry_point"), Some(0x0800_0200));
        assert_eq!(symbols.lookup("byte_object"), Some(0x0200_0003));
        assert_eq!(symbols.lookup("byte_flag"), Some(0x0300_0011));
        assert_eq!(symbols.resolve(0x0300_0006), Some(("hot_loop", 2)));
        assert_eq!(symbols.lookup(".iwram"), None);
    }
}
