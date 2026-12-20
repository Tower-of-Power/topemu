// SPDX-License-Identifier: MPL-2.0
//! Linked ELF32, little-endian, `EM_MOS`. NES SDK addresses use bits 31..24
//! for the address space (0 for CPU, 1 for CHR) and bits 23..16 for the CPU
//! bank. The flat PRG region ends at $FFFF. A banked PRG page is projected
//! from the load address (LMA) when a `PT_LOAD` describes it. The fixed tail
//! occupies the last bytes of PRG; its first window is above the last window
//! used by the switchable pages. Custom linker scripts can pass a different
//! page size. Confidence: documented encoding; fixed-tail convention is
//! derived from the stock SDK layouts.
//!
//! The shared DWARF reader supplies subprograms, labels and source lines.
//! Scope-local expressions, imaginary registers and stack unwinding are
//! outside this importer.
//! - <https://llvm-mos.org/wiki/NES_overview#ELF_address_space>
//! - <https://llvm-mos.org/wiki/DWARF_specification#Core_MOS_processor_register_assignments>

use super::{MAX_SIDECAR_BYTES, NesLocation, NesSymbol, NesSymbolLayout, SourceLines, labels};
use crate::symbols::{
    EM_MOS, compressed_dwarf_section, discarded_dwarf_address, dwarf_symbols, message,
};
use alloc::{format, string::String, vec::Vec};
use elf::{ElfBytes, abi, endian::AnyEndian};

#[derive(Clone, Copy)]
struct Load {
    virtual_address: u32,
    physical_address: u32,
    len: u32,
}

struct Map {
    layout: NesSymbolLayout,
    loads: Vec<Load>,
    fixed_start: u32,
}

impl Map {
    fn new(elf: &ElfBytes<AnyEndian>, layout: NesSymbolLayout) -> Self {
        let loads: Vec<_> = elf.segments().map_or_else(Vec::new, |segments| {
            segments
                .iter()
                .filter(|segment| segment.p_type == abi::PT_LOAD && segment.p_filesz != 0)
                .filter_map(|segment| {
                    Some(Load {
                        virtual_address: u32::try_from(segment.p_vaddr).ok()?,
                        physical_address: u32::try_from(segment.p_paddr).ok()?,
                        len: u32::try_from(segment.p_filesz).ok()?,
                    })
                })
                .collect()
        });
        let fixed_start = loads
            .iter()
            .filter_map(|load| {
                let lma = load.physical_address;
                let bus = lma & 0xffff;
                ((0x1_0000..0x100_0000).contains(&lma) && bus >= 0x8000)
                    .then(|| (bus / layout.elf_bank_size + 1) * layout.elf_bank_size)
            })
            .max()
            .unwrap_or(0x8000);
        Self {
            layout,
            loads,
            fixed_start,
        }
    }

    fn location(&self, address: u32) -> Option<(NesLocation, u32)> {
        if address >> 24 != 0 {
            return None;
        }
        let bus = address & 0xffff;
        let cpu_remaining = 0x1_0000 - bus;
        if bus < 0x8000 || self.layout.prg_len == 0 {
            let pc = u16::try_from(bus).ok()?;
            return (address == bus).then_some((NesLocation::Cpu(pc), cpu_remaining));
        }
        let (lma, segment_remaining) = self
            .loads
            .iter()
            .find_map(|load| {
                let delta = address.checked_sub(load.virtual_address)?;
                let remaining = load
                    .len
                    .checked_sub(delta)
                    .filter(|&remaining| remaining != 0)?;
                Some((load.physical_address.checked_add(delta)?, remaining))
            })
            .unwrap_or((address, cpu_remaining));
        let offset = self.prg_offset(lma)?;
        let remaining = self.layout.prg_len.checked_sub(offset)?;
        (remaining != 0).then_some((
            NesLocation::PrgRom(offset),
            remaining.min(segment_remaining),
        ))
    }

    fn prg_offset(&self, lma: u32) -> Option<u32> {
        let bus = lma & 0xffff;
        if lma >> 24 != 0 || bus < 0x8000 {
            return None;
        }
        let bank = lma >> 16;
        if bank == 0 && bus >= self.fixed_start {
            // NROM-128 may link at either mirror of its 16 KiB region.
            if self.fixed_start == 0x8000 && self.layout.prg_len == 0x4000 {
                return Some(bus % 0x4000);
            }
            return self.layout.prg_len.checked_sub(0x1_0000 - bus);
        }
        let size = self.layout.elf_bank_size;
        bank.checked_mul(size)?.checked_add(bus % size)
    }
}

pub(super) struct Imported {
    pub entries: Vec<NesSymbol>,
    pub source: SourceLines,
    pub warnings: Vec<String>,
}

pub(super) fn parse(file: &str, data: &[u8], layout: NesSymbolLayout) -> Result<Imported, String> {
    if data.len() > MAX_SIDECAR_BYTES {
        return Err("ELF exceeds the debugger's size limit".into());
    }
    let elf = ElfBytes::<AnyEndian>::minimal_parse(data).map_err(message)?;
    if data.get(4..6) != Some(&[1, 1])
        || elf.ehdr.e_machine != EM_MOS
        || elf.ehdr.e_type != abi::ET_EXEC
    {
        return Err("expected a linked little-endian llvm-mos ELF32 executable".into());
    }
    if !matches!(layout.elf_bank_size, 0x2000 | 0x4000 | 0x8000) {
        return Err("invalid llvm-mos PRG page size".into());
    }
    let map = Map::new(&elf, layout);
    let mut entries = elf_entries(&elf, &map, file)?;
    let mut source = Ok(SourceLines::linear());
    let mut dwarf_entries = Vec::new();
    let dwarf = read_dwarf(&elf, &map, file, &mut source, &mut dwarf_entries);
    let (source, warnings) = match dwarf.and(source) {
        Ok(source) => {
            entries.extend(dwarf_entries);
            (source, Vec::new())
        }
        Err(error) => (
            SourceLines::linear(),
            alloc::vec![format!("{file}: DWARF not loaded: {error}")],
        ),
    };
    Ok(Imported {
        entries,
        source,
        warnings,
    })
}

fn elf_entries(elf: &ElfBytes<AnyEndian>, map: &Map, file: &str) -> Result<Vec<NesSymbol>, String> {
    let Some((table, names)) = elf.symbol_table().map_err(message)? else {
        return Ok(Vec::new());
    };
    let headers = elf.section_headers().ok_or("missing ELF section headers")?;
    let mut typed = Vec::new();
    let mut untyped = Vec::new();
    for index in 0..table.len() {
        let symbol = table.get(index).map_err(message)?;
        let kind = symbol.st_symtype();
        if symbol.st_shndx == abi::SHN_UNDEF
            || symbol.st_shndx >= abi::SHN_LORESERVE
            || !matches!(kind, abi::STT_FUNC | abi::STT_OBJECT | abi::STT_NOTYPE)
        {
            continue;
        }
        let section = headers.get(usize::from(symbol.st_shndx)).map_err(message)?;
        if section.sh_flags & u64::from(abi::SHF_ALLOC) == 0 {
            continue;
        }
        let name = names.get(symbol.st_name as usize).map_err(message)?;
        let into = if kind == abi::STT_NOTYPE {
            &mut untyped
        } else {
            &mut typed
        };
        add(into, map, file, symbol.st_value, name)?;
    }
    typed.extend(untyped);
    Ok(typed)
}

fn add(
    entries: &mut Vec<NesSymbol>,
    map: &Map,
    file: &str,
    address: u64,
    name: &str,
) -> Result<(), String> {
    if !name.is_empty()
        && !name.starts_with(".L")
        && let Some((location, _)) = u32::try_from(address)
            .ok()
            .and_then(|address| map.location(address))
    {
        labels::push(entries, NesSymbol::new(location, name, "", file, 1))?;
    }
    Ok(())
}

fn read_dwarf(
    elf: &ElfBytes<AnyEndian>,
    map: &Map,
    file: &str,
    lines: &mut Result<SourceLines, String>,
    entries: &mut Vec<NesSymbol>,
) -> Result<(), String> {
    if let Some(section) = compressed_dwarf_section(elf)? {
        return Err(format!("compressed section {section}"));
    }
    let zero_is_mapped = elf.section_headers().is_some_and(|headers| {
        headers.iter().any(|header| {
            header.sh_addr == 0
                && header.sh_size != 0
                && header.sh_flags & u64::from(abi::SHF_ALLOC) != 0
        })
    });
    dwarf_symbols(
        elf,
        Some(lines),
        |(pc, len)| {
            let (place, available) = map.location(pc)?;
            Some((place.source_coordinate()?, len.min(available)))
        },
        |address, name| {
            if discarded_dwarf_address(address, zero_is_mapped) {
                return Ok(());
            }
            add(entries, map, file, address, name)
        },
    )
}
