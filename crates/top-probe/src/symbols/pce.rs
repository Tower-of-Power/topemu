// SPDX-License-Identifier: MPL-2.0
//! `HuC6280` sidecar symbols and source positions.
//!
//! Explicit MPR-bank labels use bank and offset; linked HuCard bytes use
//! headerless image offsets. The runtime projects a resolved address onto both
//! coordinates. Source rows retain exclusive ends and never alias unrelated
//! mapper windows that happen to use the same physical bus address.
//!
//! References:
//! - cc65 PC Engine runtime guide, <https://cc65.github.io/doc/pce.html>.
//! - ld65 users guide, <https://cc65.github.io/doc/ld65.html>.
//! - HuC/PCEAS symbol formats, pce-devel/huc@0230c17291c1e68508843949581afdec3d825912:
//!   src/mkit/as/symbol.c:737–948.
//! - WLA-DX symbols, <https://wla-dx.readthedocs.io/en/latest/symbols.html>.

/// Linear DRAM offsets, independent of the four address generators.
pub const ARCADE_RAM: &str = "Arcade Card RAM";
/// Offsets from the Arcade Card register aperture at physical $1FFA00.
pub const ARCADE_PORTS: &str = "Arcade Card ports";

/// Canonical byte key for PCE symbols, code/data coverage, and writer lookup.
/// Mirrored bus addresses share a key. Mapper windows share it only when their
/// backing bytes match.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct StorageAddress {
    pub store: top_core::MemId,
    pub offset: u32,
}

impl From<top_core::pce::StorageByte> for StorageAddress {
    fn from(byte: top_core::pce::StorageByte) -> Self {
        Self {
            store: byte.id,
            offset: byte.offset,
        }
    }
}

use alloc::{
    collections::BTreeMap,
    format,
    string::{String, ToString},
    vec::Vec,
};
use top_host_api::{PceBankAddress, PceCodeAddress, parse_pce_hex};

use super::{SourceLines, ld65};
use crate::snes_symbols::{SnesCpu, SnesImporter, wla};

const PAGE: u32 = 0x2000;
const MAX_ROM_BYTES: u32 = 0x100_0000;
pub const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_SYMBOLS: usize = 65_536;

/// Placement of a linked image. A cooked disc's debug offsets are useful
/// only for a payload whose load range is known to the host.
#[derive(Clone, Copy, Debug)]
pub enum ImageLayout {
    HuCard {
        len: u32,
    },
    CdPayload {
        file_offset: u32,
        len: u32,
        start: PceBankAddress,
    },
}

impl ImageLayout {
    /// The placement of the program a CD boot loads, read from the
    /// information block in sector 1 of the data track. Bytes 0 to 2 are the
    /// program's first sector (big-endian), byte 3 its sector count, bytes 4
    /// and 5 the load address and bytes 8 to 12 the banks of MPR2 to MPR6 as
    /// offsets from `$80` ([field descriptions][ipl], `testroms/pce`). Linked
    /// offsets count from the start of the data track.
    ///
    /// `None` without the system identifier, or for a load outside MPR2 to
    /// MPR6, whose bank the block does not state. Only the part whose banks
    /// are consecutive is placed.
    ///
    /// [ipl]: https://www.pcengine-fx.com/forums/index.php?topic=18154.50
    #[must_use]
    pub fn cd_boot(record: &[u8]) -> Option<Self> {
        if record.get(0x20..0x37)? != b"PC Engine CD-ROM SYSTEM" {
            return None;
        }
        let sector = u32::from_be_bytes([0, record[0], record[1], record[2]]);
        let load = u16::from_le_bytes([record[4], record[5]]);
        let page = usize::from(load >> 13);
        if !(2..=6).contains(&page) {
            return None;
        }
        let banks = &record[8..13];
        let start = PceBankAddress::new(0x80_u8.checked_add(banks[page - 2])?, load & 0x1fff)?;
        let mut contiguous = PAGE - u32::from(load & 0x1fff);
        for pair in banks[page - 2..].windows(2) {
            if pair[0].checked_add(1) != Some(pair[1]) {
                break;
            }
            contiguous += PAGE;
        }
        let len = (u32::from(record[3]) * 0x800).min(contiguous);
        (len != 0).then_some(Self::CdPayload {
            file_offset: sector.checked_mul(0x800)?,
            len,
            start,
        })
    }

    const fn rom_len(self) -> u32 {
        match self {
            Self::HuCard { len } => len,
            Self::CdPayload { .. } => 0,
        }
    }

    fn project(self, offset: u32) -> Option<(PceCodeAddress, u32)> {
        match self {
            Self::HuCard { len } if offset < len && offset < MAX_ROM_BYTES => {
                Some((PceCodeAddress::Rom(offset), len.min(MAX_ROM_BYTES) - offset))
            }
            Self::CdPayload {
                file_offset,
                len,
                start,
            } => {
                let relative = offset
                    .checked_sub(file_offset)
                    .filter(|&offset| offset < len)?;
                let physical =
                    PceBankAddress::from_physical(start.physical().checked_add(relative)?)?;
                Some((
                    PceCodeAddress::Physical(physical),
                    (len - relative).min(0x20_0000 - physical.physical()),
                ))
            }
            Self::HuCard { .. } => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Symbol {
    pub address: PceCodeAddress,
    pub name: String,
    pub origin: String,
    priority: usize,
}

#[derive(Clone, Debug)]
pub struct PceSymbols {
    entries: Vec<Symbol>,
    names: BTreeMap<String, Option<PceCodeAddress>>,
    addresses: BTreeMap<u32, usize>,
    source: SourceLines,
}

impl Default for PceSymbols {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            names: BTreeMap::new(),
            addresses: BTreeMap::new(),
            source: SourceLines::linear_from_zero(),
        }
    }
}

impl PceSymbols {
    /// Import sidecars in priority order, preserving input order within a format.
    /// The caller supplies the linked image's placement.
    #[must_use]
    pub fn import(mut files: Vec<(&str, &str)>, layout: ImageLayout) -> (Self, Vec<String>) {
        files.sort_by_key(|(_, text)| Format::detect(text));
        let mut result = Self::default();
        let mut diagnostics = Vec::new();
        for (priority, (origin, text)) in files.into_iter().enumerate() {
            if let Err(message) = result.add(origin, text, layout, priority, &mut diagnostics) {
                diagnostics.push(format!("{origin}: {message}"));
            }
        }
        (result, diagnostics)
    }

    fn add(
        &mut self,
        origin: &str,
        text: &str,
        layout: ImageLayout,
        priority: usize,
        diagnostics: &mut Vec<String>,
    ) -> Result<(), String> {
        if text.len() > MAX_BYTES {
            return Err("symbol file exceeds the debugger's size limit".into());
        }
        let mut source = SourceLines::linear_from_zero();
        let labels = match Format::detect(text) {
            Format::TopEmu => parse_labels(text, map_label)?,
            Format::PceasLegacy => {
                parse_labels(text, |bank, addr| pceas_label(bank, addr, layout.rom_len()))?
            }
            Format::PceasDebug => pceas_debug(text, layout.rom_len(), &mut source)?,
            Format::Cc65 => cc65(text, layout, &mut source)?,
            Format::Wla => wla(origin, text, layout, &mut source, diagnostics)?,
            Format::Unknown => return Err("unrecognized PC Engine symbol format".into()),
        };
        if self.entries.len() + labels.len() > MAX_SYMBOLS {
            return Err("too many PC Engine symbols".into());
        }
        source.subtract_coverage(&self.source)?;
        self.source.append(source)?;
        let mut imported = BTreeMap::new();
        for (name, address) in labels {
            if self.names.contains_key(&name) {
                continue;
            }
            imported
                .entry(name.clone())
                .and_modify(|prior| {
                    if *prior != Some(address) {
                        *prior = None;
                    }
                })
                .or_insert(Some(address));
            self.addresses
                .entry(address.pc())
                .or_insert(self.entries.len());
            self.entries.push(Symbol {
                address,
                name,
                origin: origin.into(),
                priority,
            });
        }
        self.names.append(&mut imported);
        Ok(())
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && !self.source.has_data()
    }

    #[must_use]
    pub fn entries(&self) -> &[Symbol] {
        &self.entries
    }

    #[must_use]
    pub fn named(&self, name: &str) -> Option<PceCodeAddress> {
        self.names.get(name).copied().flatten()
    }

    #[must_use]
    pub fn resolve(&self, address: PceCodeAddress) -> Option<(&str, u32)> {
        self.resolve_candidates(core::iter::once(address))
    }

    /// The nearest name in any applicable coordinate, breaking ties by import order.
    pub fn resolve_candidates(
        &self,
        addresses: impl IntoIterator<Item = PceCodeAddress>,
    ) -> Option<(&str, u32)> {
        addresses
            .into_iter()
            .filter_map(|address| {
                let pc = address.pc();
                let (&start, &index) = self.addresses.range((pc & !(PAGE - 1))..=pc).next_back()?;
                Some((pc - start, self.entries[index].priority, index))
            })
            .min()
            .map(|(distance, _, index)| (self.entries[index].name.as_str(), distance))
    }

    #[must_use]
    pub const fn source(&self) -> &SourceLines {
        &self.source
    }

    pub fn load_sources(&mut self, mut read: impl FnMut(&str, usize) -> Result<String, String>) {
        self.source.load_text(|path, _, limit| read(path, limit));
    }
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Format {
    TopEmu,
    Cc65,
    PceasLegacy,
    PceasDebug,
    Wla,
    Unknown,
}

impl Format {
    fn detect(text: &str) -> Self {
        let text = text.trim_start_matches('\u{feff}');
        let first = rows(text).next().map_or("", |(_, row)| row);
        if first
            .split_whitespace()
            .next()
            .is_some_and(|tag| tag.eq_ignore_ascii_case("huc6280"))
        {
            Self::TopEmu
        } else if ld65::is_debug_info(text) {
            Self::Cc65
        } else if first.split_whitespace().eq(["Bank", "Addr", "Label"]) {
            Self::PceasLegacy
        } else if text.lines().any(|row| {
            let row = row.trim();
            matches!(row, "[source-files]" | "[bank-to-source]")
                || row.eq_ignore_ascii_case("; Generated by PCEAS")
        }) {
            Self::PceasDebug
        } else if wla::is_wla_sym(text) {
            Self::Wla
        } else {
            Self::Unknown
        }
    }
}

type Labels = Vec<(String, PceCodeAddress)>;

fn rows(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .enumerate()
        .filter_map(|(line, row)| {
            let row = row.split(['#', ';']).next().unwrap_or_default().trim();
            (!row.is_empty()).then_some((line + 1, row))
        })
}

fn parse_labels(
    text: &str,
    parse: impl Fn(&str, &str) -> Result<Option<PceCodeAddress>, &'static str>,
) -> Result<Labels, String> {
    let mut labels = Vec::new();
    let mut global = "";
    for (line, row) in rows(text) {
        let mut fields = row.split_whitespace();
        let (Some(first), Some(second), Some(name), None) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            return Err(format!("invalid label at line {line}"));
        };
        if matches!(
            (first, second, name),
            ("Bank", "Addr", "Label") | ("----", "----", "-----")
        ) {
            continue;
        }
        let Some(address) =
            parse(first, second).map_err(|error| format!("{error} at line {line}"))?
        else {
            continue;
        };
        if labels.len() == MAX_SYMBOLS {
            return Err("too many PC Engine symbols".into());
        }
        let name = if name.starts_with('.') && !global.is_empty() {
            format!("{global}{name}")
        } else {
            global = name;
            name.into()
        };
        labels.push((name, address));
    }
    Ok(labels)
}

fn hex16(text: &str) -> Option<u16> {
    u16::try_from(parse_pce_hex(text)?).ok()
}

fn banked(bank: u8, address: u16) -> PceCodeAddress {
    PceCodeAddress::Physical(PceBankAddress::new(bank, address & 0x1fff).expect("13-bit offset"))
}

fn map_label(tag: &str, address: &str) -> Result<Option<PceCodeAddress>, &'static str> {
    let parse = || {
        if !tag.eq_ignore_ascii_case("huc6280") {
            return None;
        }
        let (bank, address) = address.split_once(':')?;
        Some(banked(u8::try_from(hex16(bank)?).ok()?, hex16(address)?))
    };
    parse().map(Some).ok_or("invalid HuC6280 map entry")
}

fn pceas_label(
    bank: &str,
    address: &str,
    rom_len: u32,
) -> Result<Option<PceCodeAddress>, &'static str> {
    let value = parse_pce_hex(address).ok_or("invalid PCEAS address")?;
    let Ok(address) = u16::try_from(value) else {
        return Ok(None);
    };
    if bank == "-" || bank.eq_ignore_ascii_case("f0") {
        return Ok(Some(PceCodeAddress::Logical(address)));
    }
    if let Some((overlay, bank)) = bank.split_once(':') {
        let overlay = u32::from(hex16(overlay).ok_or("invalid PCEAS overlay")?);
        let bank = u32::from(hex16(bank).ok_or("invalid PCEAS bank")?);
        if !(1..=4).contains(&overlay) || !(0x40..=0x7f).contains(&bank) {
            return Err("invalid PCEAS bank or overlay");
        }
        return Ok(Some(PceCodeAddress::Rom(
            (bank + overlay * 0x40) * PAGE + u32::from(address & 0x1fff),
        )));
    }
    let bank = hex16(bank)
        .and_then(|bank| u8::try_from(bank).ok())
        .ok_or("invalid PCEAS bank")?;
    Ok(Some(pceas_bank(bank, address, rom_len)))
}

fn pceas_bank(bank: u8, address: u16, rom_len: u32) -> PceCodeAddress {
    if rom_len == 0x28_0000 && (0x40..0x80).contains(&bank) {
        PceCodeAddress::Rom(u32::from(bank) * PAGE + u32::from(address & 0x1fff))
    } else {
        banked(bank, address)
    }
}

fn cc65(text: &str, layout: ImageLayout, source: &mut SourceLines) -> Result<Labels, String> {
    let parsed = ld65::parse(text.trim_start_matches('\u{feff}'))?;
    let rom_len = layout.rom_len();
    // The target's documented .bin -> .pce recipe moves the last page to
    // the front. Recognize the stock linker configuration by its vectors.
    let stock =
        matches!(rom_len, 0x2000 | 0x4000 | 0x8000) && parsed.pce_vectors == Some(rom_len - 10);
    let rotate = stock && rom_len > PAGE;
    let project = |raw: u32| {
        if rotate && raw >= rom_len {
            return None;
        }
        let raw = if rotate { (raw + PAGE) % rom_len } else { raw };
        layout.project(raw)
    };
    for row in parsed.rows {
        if let Some(start) = row.location.1 {
            let advance =
                |start, len: u32| project(start).map(|(at, available)| (at, len.min(available)));
            // A span crossing the rotated page boundary has two output ranges.
            let first = if rotate {
                row.len.min(
                    (rom_len - PAGE)
                        .checked_sub(start)
                        .filter(|&n| n > 0)
                        .unwrap_or(row.len),
                )
            } else {
                row.len
            };
            for (start, len) in [
                (start, first),
                (start.saturating_add(first), row.len - first),
            ] {
                if len != 0
                    && let Some((at, len)) = advance(start, len)
                {
                    source.add_listing_row(&row.file, row.line, at.pc(), len)?;
                }
            }
        }
    }
    Ok(parsed
        .symbols
        .into_iter()
        .filter_map(|(name, (pc, image))| {
            let address = match image {
                // cc65 maps its initialized DATA to WRAM at runtime.
                Some(_) if (0x2000..0x4000).contains(&pc) && stock => PceCodeAddress::Logical(pc),
                Some(raw) => project(raw)?.0,
                None => PceCodeAddress::Logical(pc),
            };
            Some((name, address))
        })
        .collect())
}

fn wla(
    origin: &str,
    text: &str,
    layout: ImageLayout,
    source: &mut SourceLines,
    diagnostics: &mut Vec<String>,
) -> Result<Labels, String> {
    let parsed = wla::parse(origin, text, SnesCpu::Scpu, SnesImporter::WlaDx)
        .map_err(|error| error.to_string())?;
    diagnostics.extend(parsed.diagnostics.iter().map(ToString::to_string));
    let rom_len = layout.rom_len();
    for row in parsed.source_rows {
        let (address, len) = if let Some(raw) = row.rom_offset {
            let Some((address, available)) = layout.project(raw) else {
                continue;
            };
            (address, row.len.min(available))
        } else {
            (wla_address(row.address, rom_len), row.len)
        };
        let available = match address {
            PceCodeAddress::Rom(offset) => rom_len - offset,
            PceCodeAddress::Physical(at) => 0x20_0000 - at.physical(),
            PceCodeAddress::Logical(pc) => 0x1_0000 - u32::from(pc),
        };
        source.add_listing_row(&row.file, row.line, address.pc(), len.min(available))?;
    }
    Ok(parsed
        .symbols
        .into_iter()
        .map(|symbol| (symbol.name, wla_address(symbol.address, rom_len)))
        .collect())
}

fn wla_address(address: u32, rom_len: u32) -> PceCodeAddress {
    let [_, bank, hi, lo] = address.to_be_bytes();
    let pc = u16::from_be_bytes([hi, lo]);
    let offset = u32::from(bank) * PAGE + u32::from(pc & 0x1fff);
    if offset < rom_len {
        PceCodeAddress::Rom(offset)
    } else {
        banked(bank, pc)
    }
}

fn pceas_debug(text: &str, rom_len: u32, source: &mut SourceLines) -> Result<Labels, String> {
    let mut section = "";
    let mut files = BTreeMap::new();
    let mut labels = Vec::new();
    for (index, row) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let row = row.trim();
        if row.is_empty() || row.starts_with(';') {
            continue;
        }
        let number = index + 1;
        if row.starts_with('[') {
            section = row;
            continue;
        }
        let failure = || format!("invalid PCEAS {section} record at line {number}");
        match section {
            "[source-files]" => {
                let (id, name) = row.split_once(char::is_whitespace).ok_or_else(failure)?;
                let id = hex16(id).ok_or_else(failure)?;
                let name = name
                    .trim()
                    .strip_prefix('"')
                    .and_then(|name| name.rsplit_once('"').map(|(name, _)| name))
                    .filter(|name| !name.is_empty())
                    .ok_or_else(failure)?;
                files.insert(id, name);
            }
            "[symbols]" | "[bank-to-source]" => {
                let mut fields = row.split_whitespace();
                let coordinate = fields
                    .next()
                    .and_then(|address| pceas_debug_address(address, rom_len))
                    .ok_or_else(failure)?;
                let flags = fields
                    .next()
                    .and_then(|field| u32::from_str_radix(field, 16).ok())
                    .ok_or_else(failure)?;
                let location = fields
                    .next()
                    .and_then(|field| field.split_once(':'))
                    .ok_or_else(failure)?;
                if section == "[symbols]" {
                    let name = fields.next().ok_or_else(failure)?;
                    if labels.len() == MAX_SYMBOLS {
                        return Err("too many PC Engine symbols".into());
                    }
                    labels.push((name.into(), coordinate));
                } else {
                    let (file, row) = location;
                    let file = hex16(file)
                        .and_then(|file| files.get(&file))
                        .ok_or_else(failure)?;
                    let (line, _) = row.split_once(':').ok_or_else(failure)?;
                    let line = u32::from_str_radix(line, 16)
                        .ok()
                        .filter(|&line| line != 0)
                        .ok_or_else(failure)?;
                    let len = flags & 0x3fff_ffff;
                    if len != 0 {
                        let len = match coordinate {
                            PceCodeAddress::Rom(offset) => len.min(rom_len.saturating_sub(offset)),
                            PceCodeAddress::Physical(at) => len.min(0x20_0000 - at.physical()),
                            PceCodeAddress::Logical(_) => 0,
                        };
                        if len != 0 {
                            source.add_listing_row(file, line, coordinate.pc(), len)?;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(labels)
}

fn pceas_debug_address(address: &str, rom_len: u32) -> Option<PceCodeAddress> {
    let (bank, pc) = address.split_once(':')?;
    let bank = hex16(bank)?;
    let pc = hex16(pc)?;
    if let Ok(bank) = u8::try_from(bank) {
        Some(pceas_bank(bank, pc, rom_len))
    } else if (0x100..0x200).contains(&bank) {
        Some(PceCodeAddress::Rom(
            u32::from(bank - 0x80) * PAGE + u32::from(pc & 0x1fff),
        ))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    const CC65: &str = concat!(
        "version\tmajor=2,minor=0\n",
        "file\tid=0,name=\"main.c\"\n",
        "file\tid=1,name=\"entry.s\"\n",
        "seg\tid=0,name=\"CODE\",start=0x4000,size=0x4,ooffs=0\n",
        "seg\tid=1,name=\"BANK1\",start=0x4000,size=0x4,ooffs=8192\n",
        "span\tid=0,seg=0,start=0,size=2\n",
        "span\tid=1,seg=0,start=2,size=2\n",
        "span\tid=2,seg=1,start=0,size=2\n",
        "line\tfile=1,line=2,type=0,span=0+1\n",
        "line\tfile=0,line=3,type=1,span=0+2\n",
        "sym\tid=0,name=\"entry\",val=0x4000,seg=0,type=lab\n",
    );

    #[test]
    fn imports_precedence_and_banked_cc65_lines() {
        let map = "huc6280 01:4000 entry\n";
        let sym = "Bank Addr Label\n---- ---- -----\n00 E004 reset\n00 E005 .idle\n- 2200 mailbox\nF0 10000 wide\nF0 0012 legacy\n";
        let wla = "[labels]\n00:4004 wla_entry\n";
        let (symbols, diagnostics) = PceSymbols::import(
            vec![
                ("demo.dbg", CC65),
                ("bad.sym", "invalid"),
                ("demo.sym", sym),
                ("demo.map", map),
                ("demo.pce.sym", wla),
            ],
            ImageLayout::HuCard { len: 0x4000 },
        );
        assert_eq!(diagnostics.len(), 1);
        assert!(diagnostics[0].contains("bad.sym"));
        assert_eq!(symbols.named("entry"), Some(banked(1, 0x4000)));
        assert_eq!(symbols.named("reset.idle"), Some(banked(0, 0xe005)));
        assert_eq!(
            symbols.named("mailbox"),
            Some(PceCodeAddress::Logical(0x2200))
        );
        assert_eq!(symbols.named("wla_entry"), Some(PceCodeAddress::Rom(4)));
        assert_eq!(symbols.named("legacy"), Some(PceCodeAddress::Logical(0x12)));
        assert_eq!(symbols.named("wide"), None);
        let table = symbols.source();
        let pc = |offset| PceCodeAddress::Rom(offset).pc();
        assert_eq!(table.line_for(pc(0)), Some(("main.c", 3)));
        assert_eq!(table.line_for(pc(2)), Some(("entry.s", 2)));
        assert_eq!(table.line_for(pc(PAGE)), Some(("main.c", 3)));
        assert_eq!(table.pcs_for("main.c", 3), [pc(0), pc(PAGE)]);
        assert_eq!(table.line_for(pc(PAGE + 2)), None);
    }

    #[test]
    fn a_boot_record_places_its_program() {
        let mut record = [0; 0x40];
        record[..6].copy_from_slice(&[0, 0, 2, 16, 0x00, 0x40]);
        record[8..13].copy_from_slice(&[0, 1, 2, 9, 4]);
        record[0x20..0x37].copy_from_slice(b"PC Engine CD-ROM SYSTEM");
        let Some(ImageLayout::CdPayload {
            file_offset,
            len,
            start,
        }) = ImageLayout::cd_boot(&record)
        else {
            panic!("placement")
        };
        // Banks $80 to $82 are consecutive, so three pages are placed.
        assert_eq!(
            (file_offset, len, start.physical()),
            (4096, 0x6000, 0x10_0000)
        );
        record[5] = 0x20;
        assert!(ImageLayout::cd_boot(&record).is_none());
    }

    #[test]
    fn projects_cd_payload_and_stock_cc65_rotation() {
        let debug = concat!(
            "version\tmajor=2,minor=0\n",
            "file\tid=0,name=\"entry.s\"\n",
            "seg\tid=0,name=\"CODE\",start=0x4000,size=0x2,ooffs=4096\n",
            "seg\tid=1,name=\"VECTORS\",start=0xfff6,size=10,ooffs=16374\n",
            "span\tid=0,seg=0,start=0,size=2\n",
            "line\tfile=0,line=5,type=0,span=0\n",
        );
        let (cd, errors) = PceSymbols::import(
            vec![("cd.dbg", debug)],
            ImageLayout::CdPayload {
                file_offset: 4096,
                len: 2048,
                start: PceBankAddress::new(0x80, 0).unwrap(),
            },
        );
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(
            cd.source().line_for(banked(0x80, 0x4000).pc()),
            Some(("entry.s", 5))
        );
        let (rom, errors) = PceSymbols::import(
            vec![("demo.dbg", debug)],
            ImageLayout::HuCard { len: 0x4000 },
        );
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(
            rom.source().line_for(PceCodeAddress::Rom(0x3000).pc()),
            Some(("entry.s", 5))
        );
    }

    #[test]
    fn imports_pceas_debug_and_wla_source_tables() {
        let pceas = concat!(
            "; Generated by PCEAS\n[information]\nversion 1\n",
            "[source-files]\n0002 \"entry point.asm\"\n",
            "[symbols]\n100:8000 80000000 0002:00000009:01 start\n",
            "[bank-to-source]\n100:8000 80000002 0002:00000009:01\n",
        );
        let wla = concat!(
            "[information]\nversion 2\n",
            "[symbols]\n00:400C wla_import\n",
            "[source files]\n0001 AAAAAAAA kernel.s\n",
            "[addr-to-line mapping]\n00:400C 0001:00000008\n",
        );
        let (symbols, errors) = PceSymbols::import(
            vec![("legacy.sym", wla), ("modern.sym", pceas)],
            ImageLayout::HuCard { len: 0x28_0000 },
        );
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(symbols.named("start"), Some(PceCodeAddress::Rom(0x10_0000)));
        assert_eq!(symbols.named("wla_import"), Some(PceCodeAddress::Rom(0x0c)));
        assert_eq!(
            symbols
                .source()
                .line_for(PceCodeAddress::Rom(0x10_0001).pc()),
            Some(("entry point.asm", 9))
        );
        assert_eq!(
            symbols.source().line_for(PceCodeAddress::Rom(0x0c).pc()),
            Some(("kernel.s", 8))
        );
    }
    #[test]
    fn wla_v2_rom_span_can_cross_a_cpu_page() {
        let wla = concat!(
            "[information]\nversion 2\n",
            "[source files v2]\n0001:0001 AAAAAAAA kernel.s\n",
            "[addr-to-line mapping v2]\n",
            "00001FFE 00:1FFE 5FFE 0001:0001:00000009\n",
            "00002001 00:2001 6001 0001:0001:0000000A\n",
        );
        let (symbols, errors) =
            PceSymbols::import(vec![("demo.sym", wla)], ImageLayout::HuCard { len: 0x4000 });
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(
            symbols.source().line_for(PceCodeAddress::Rom(0x2000).pc()),
            Some(("kernel.s", 9)),
        );
    }

    #[test]
    fn pceas_debug_labels_load_without_source_rows() {
        let pceas = concat!(
            "; Generated by PCEAS\n[information]\nversion 1\n",
            "[symbols]\n00:E000 80000000 0001:00000009:01 start\n",
        );
        let (symbols, errors) = PceSymbols::import(
            vec![("demo.sym", pceas)],
            ImageLayout::HuCard { len: 0x2000 },
        );
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(symbols.named("start"), Some(banked(0, 0xe000)));
        assert!(!symbols.source().has_data());
    }
}

/// Qualify a recorded opcode's MPR bank with its SF2 backing chunk when
/// the card window is banked. The low byte stays the physical MPR bank.
/// The high byte is zero for the default backing, or one plus the
/// normalized 512 KiB chunk index for another backing. Mirrored latch
/// values that select the same bytes therefore share a qualification.
#[must_use]
pub fn qualified_bank(
    physical: u32,
    sf2_rom: Option<top_core::MemId>,
    storage: Option<top_core::pce::StorageByte>,
) -> u16 {
    let bank = top_core::pce::PceBankAddress::from_physical(physical)
        .map_or(0, |address| u16::from(address.bank()));
    if (0x40..=0x7f).contains(&bank)
        && let Some(byte) = storage
        && Some(byte.id) == sf2_rom
        && byte.offset != physical
        && let Ok(chunk) = u16::try_from(byte.offset / 0x8_0000)
    {
        return bank | ((chunk + 1) << 8);
    }
    bank
}

#[cfg(test)]
mod coverage_bank_tests {
    use super::*;
    use top_core::{MemId, pce::StorageByte};

    #[test]
    fn sf2_backing_chunks_qualify_the_same_mpr_bank_separately() {
        let store = MemId {
            path: *b"CARD",
            key: 0,
        };
        let byte = |offset| {
            Some(StorageByte {
                id: store,
                offset,
                lane: 0,
            })
        };
        assert_eq!(qualified_bank(0x8_0123, Some(store), byte(0x8_0123)), 0x40);
        assert_eq!(
            qualified_bank(0x8_0123, Some(store), byte(0x00_0123)),
            0x140
        );
        assert_eq!(
            qualified_bank(0x8_0123, Some(store), byte(0x10_0123)),
            0x340
        );
        assert_eq!(qualified_bank(0x8_0123, None, byte(0x10_0123)), 0x40);
    }
}
