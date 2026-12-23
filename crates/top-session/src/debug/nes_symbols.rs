// SPDX-License-Identifier: MPL-2.0
//! Sidecar discovery and passive symbol projections for an NES session.

use alloc::{format, string::String, sync::Arc, vec::Vec};
use top_core::nes::{NesDebugView, NesMemory};
use top_host_api::{DebugError, ListingLine, SourceView};
use top_probe::{
    mos6502::{Mode, Row, decode},
    symbols::nes::{MAX_SIDECAR_BYTES, NesLocation, NesSymbol, NesSymbolLayout, NesSymbols},
};

use super::{
    nes_cpu::{NesListingRow, instruction_bytes},
    source::excerpt_projected,
};

const FCEUX_PAGE: u32 = 0x4000;

#[derive(Clone, Copy)]
enum Sidecar {
    Mlb,
    Nl(Option<u32>),
    Dbg,
    Elf,
    Listing,
}

#[derive(Clone, Copy)]
enum PrgRam {
    Work,
    Save,
}

pub(crate) struct Symbols {
    pub table: NesSymbols,
    ram: Option<PrgRam>,
}

struct PrgWindow {
    cpu_start: u16,
    source_start: u32,
    len: u32,
}

impl PrgWindow {
    fn cpu_at(&self, source: u32) -> Option<u16> {
        let delta = source
            .checked_sub(self.source_start)
            .filter(|&delta| delta < self.len)?;
        self.cpu_start.checked_add(u16::try_from(delta).ok()?)
    }
}

fn prg_windows(view: NesDebugView<'_>) -> Vec<PrgWindow> {
    let mut windows: Vec<PrgWindow> = Vec::new();
    for pc in 0x4020..=u16::MAX {
        let Some((NesMemory::PrgRom, offset)) = view.cpu_storage(pc, false) else {
            continue;
        };
        let Some(source) = u32::try_from(offset)
            .ok()
            .and_then(|offset| NesLocation::PrgRom(offset).source_coordinate())
        else {
            continue;
        };
        if let Some(window) = windows.last_mut()
            && window.source_start.checked_add(window.len) == Some(source)
            && u32::from(window.cpu_start) + window.len == u32::from(pc)
        {
            window.len += 1;
        } else {
            windows.push(PrgWindow {
                cpu_start: pc,
                source_start: source,
                len: 1,
            });
        }
    }
    windows
}

impl Symbols {
    pub(crate) fn load(
        image_name: &str,
        header: &[u8],
        prg_len: u32,
        mut read: impl FnMut(&str, usize) -> Result<Option<Vec<u8>>, String>,
        source: impl FnMut(&str, Option<&str>, usize) -> Result<String, String>,
    ) -> (Self, Vec<String>) {
        let image_name = image_name.rsplit(['/', '\\']).next().unwrap_or(image_name);
        let stem = image_name
            .rsplit_once('.')
            .map_or(image_name, |(stem, _)| stem);
        let (layout, ram) = layout(header, prg_len);
        let mut table = NesSymbols::default();
        let mut messages = Vec::new();
        let mut load = |name: &str, format| match read(name, MAX_SIDECAR_BYTES) {
            Ok(Some(data)) => {
                match import(&mut table, layout, name, format, &data) {
                    Ok(warnings) => messages.extend(warnings),
                    Err(error) => messages.push(format!("{name}: {error}")),
                }
                true
            }
            Ok(None) => false,
            Err(error) => {
                messages.push(format!("{name}: {error}"));
                true
            }
        };
        load(&format!("{stem}.mlb"), Sidecar::Mlb);
        load(&format!("{image_name}.ram.nl"), Sidecar::Nl(None));
        for bank in 0..prg_len.div_ceil(FCEUX_PAGE) {
            let sidecar = Sidecar::Nl(Some(bank));
            let uppercase = format!("{image_name}.{bank:X}.nl");
            if !load(&uppercase, sidecar) && bank >= 10 {
                let lowercase = format!("{image_name}.{bank:x}.nl");
                if lowercase != uppercase {
                    load(&lowercase, sidecar);
                }
            }
        }
        load(&format!("{stem}.dbg"), Sidecar::Dbg);
        if !load(&format!("{stem}.elf"), Sidecar::Elf) {
            load(&format!("{image_name}.elf"), Sidecar::Elf);
        }
        load(&format!("{stem}.lst"), Sidecar::Listing);
        table.load_sources(source);
        (Self { table, ram }, messages)
    }

    fn mapped(&self, view: NesDebugView<'_>, pc: u16) -> Option<NesLocation> {
        let (memory, offset) = view.cpu_storage(pc, false)?;
        Some(match memory {
            NesMemory::Wram => NesLocation::InternalRam(u16::try_from(offset).ok()?),
            NesMemory::PrgRom => NesLocation::PrgRom(u32::try_from(offset).ok()?),
            NesMemory::PrgRam => {
                let offset = u32::try_from(offset).ok()?;
                match self.ram? {
                    PrgRam::Work => NesLocation::WorkRam(offset),
                    PrgRam::Save => NesLocation::SaveRam(offset),
                }
            }
            _ => return None,
        })
    }

    pub(crate) fn at(&self, view: NesDebugView<'_>, pc: u16) -> impl Iterator<Item = &NesSymbol> {
        self.mapped(view, pc)
            .into_iter()
            .flat_map(|location| self.table.at(location))
            .chain(self.table.at(NesLocation::Cpu(pc)))
    }

    /// The name at or below a CPU address, or below a byte of PRG ROM.
    pub(crate) fn name_at(
        &self,
        view: NesDebugView<'_>,
        pc: u16,
        rom: Option<u32>,
    ) -> Option<(String, u32)> {
        let label = if let Some(offset) = rom {
            let location = NesLocation::PrgRom(offset);
            display_label(self.table.at(location), Some(location), pc)
        } else {
            display_label(self.at(view, pc), self.mapped(view, pc), pc)
        };
        label.map(|(name, offset)| (String::from(&*name), offset))
    }

    /// The CPU address where a named location is mapped now.
    pub(crate) fn address_of(&self, view: NesDebugView<'_>, name: &str) -> Option<u16> {
        self.table
            .lookup(name)
            .find_map(|symbol| match symbol.location {
                NesLocation::Cpu(address) | NesLocation::InternalRam(address) => Some(address),
                location => (0x4020..=u16::MAX).find(|&pc| self.mapped(view, pc) == Some(location)),
            })
    }

    pub(crate) fn disassemble(&self, view: NesDebugView<'_>, pc: u16) -> Option<NesListingRow> {
        let bytes = instruction_bytes(view, pc);
        let row = decode(pc, &bytes)?;
        let mut listing = NesListingRow::from_decoded(&row, bytes)?;
        listing.label = display_label(self.at(view, pc), self.mapped(view, pc), pc);
        listing.comment = self.at(view, pc).find_map(|entry| entry.comment.clone());
        listing.operand_label = static_operand(&row).and_then(|address| {
            display_label(self.at(view, address), self.mapped(view, address), address)
        });
        Some(listing)
    }

    fn coordinate(&self, view: NesDebugView<'_>, pc: u16) -> u32 {
        if let Some(address) = self
            .mapped(view, pc)
            .and_then(NesLocation::source_coordinate)
            && self.table.source().line_for(address).is_some()
        {
            return address;
        }
        u32::from(pc)
    }

    pub(crate) fn source_view(
        &self,
        view: NesDebugView<'_>,
        pc: u16,
        interleaved: bool,
    ) -> Option<SourceView> {
        let current = self.coordinate(view, pc);
        let windows = if interleaved && self.table.source().line_for(current).is_some() {
            prg_windows(view)
        } else {
            Vec::new()
        };
        excerpt_projected(
            self.table.source(),
            Some(current),
            interleaved,
            false,
            |start, count| {
                let start_pc = u16::try_from(start).ok().or_else(|| {
                    windows
                        .iter()
                        .filter_map(|window| window.cpu_at(start))
                        .min_by_key(|candidate| candidate.abs_diff(pc))
                });
                start_pc.map_or_else(
                    || Ok(Vec::new()),
                    |start_pc| self.listing(view, start_pc, count),
                )
            },
            |row| Some(self.coordinate(view, u16::try_from(row.pc).ok()?)),
        )
    }

    fn listing(
        &self,
        view: NesDebugView<'_>,
        mut pc: u16,
        count: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        let mut listing = Vec::new();
        for _ in 0..count {
            let row = self.disassemble(view, pc).ok_or(DebugError::Unavailable)?;
            let next = pc.checked_add(u16::from(row.len));
            listing.push(row.into());
            let Some(next) = next else {
                break;
            };
            pc = next;
        }
        Ok(listing)
    }
}

fn display_label<'a>(
    mut bindings: impl Iterator<Item = &'a NesSymbol>,
    mapped: Option<NesLocation>,
    pc: u16,
) -> Option<(Arc<str>, u32)> {
    bindings.find_map(|entry| {
        let current = if matches!(entry.location, NesLocation::Cpu(_)) {
            NesLocation::Cpu(pc)
        } else {
            mapped?
        };
        Some((
            entry.name.clone()?,
            current.offset() - entry.location.offset(),
        ))
    })
}

fn layout(header: &[u8], prg_len: u32) -> (NesSymbolLayout, Option<PrgRam>) {
    let (trainer, mapper, ram) = if let Some(header) = header
        .get(..16)
        .filter(|header| header.starts_with(b"NES\x1a"))
    {
        let flags = header[6];
        let trainer = flags & 4 != 0;
        let mapper = (header[7] & 0xf0) | (flags >> 4);
        let ram = if header[7] & 0x0c == 0x08 {
            match header[10] {
                size if size & 0xf0 == 0 => Some(PrgRam::Work),
                size if size.trailing_zeros() >= 4 => Some(PrgRam::Save),
                _ => None,
            }
        } else if flags & 2 == 0 {
            Some(PrgRam::Work)
        } else {
            Some(PrgRam::Save)
        };
        (trainer, mapper, ram)
    } else {
        (false, 0, Some(PrgRam::Work))
    };
    (
        NesSymbolLayout {
            prg_len,
            prg_file_offset: 16 + if trainer { 512 } else { 0 },
            elf_bank_size: if mapper == 4 { 0x2000 } else { 0x4000 },
        },
        ram,
    )
}

fn import(
    table: &mut NesSymbols,
    layout: NesSymbolLayout,
    name: &str,
    format: Sidecar,
    data: &[u8],
) -> Result<Vec<String>, String> {
    if data.len() > MAX_SIDECAR_BYTES {
        return Err("sidecar exceeds the debugger's size limit".into());
    }
    let text = || core::str::from_utf8(data).map_err(|_| "expected UTF-8 text");
    match format {
        Sidecar::Elf => return table.add_elf(name, data, layout),
        Sidecar::Dbg => return table.add_dbg(name, text()?, layout),
        Sidecar::Listing => table.add_listing(name, text()?, layout)?,
        Sidecar::Mlb => table.add_mlb(name, text()?)?,
        Sidecar::Nl(bank) => table.add_nl(name, text()?, bank)?,
    }
    Ok(Vec::new())
}

fn static_operand(row: &Row<'_>) -> Option<u16> {
    if let Some(target) = row.target {
        return Some(target);
    }
    match (row.mode, row.bytes) {
        (
            Mode::ZeroPage
            | Mode::ZeroPageX
            | Mode::ZeroPageY
            | Mode::IndexedIndirect
            | Mode::IndirectIndexed,
            [_, base],
        ) => Some(u16::from(*base)),
        (Mode::Absolute | Mode::AbsoluteX | Mode::AbsoluteY | Mode::Indirect, [_, low, high]) => {
            Some(u16::from_le_bytes([*low, *high]))
        }
        _ => None,
    }
}
