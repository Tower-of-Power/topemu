// SPDX-License-Identifier: MPL-2.0
//! Neo Geo supplement to the frozen physical graph. The selected cartridge
//! map is valid at the cut only. Each consumed opcode keeps its own fetch
//! revision. CD RAM always uses the original installation, never a live peek.

mod source;

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use top_host_api::{
    DebugError, NeoGeoProducerPc, NeoGeoVideoPage, NeoGeoVideoQuery, Probe,
    evidence::{
        CycleKind, CycleStatus, EvidenceBacking, EvidenceKind, EvidenceRecord, InstructionMapping,
        ProducerId, Size, StoreId,
    },
};
use top_probe::{
    analyze::{
        AnalysisResult, Evidence, MappingWindow, RegionKind, Seed, SeedFilter, SeedProvenance,
    },
    flow::Width,
    listing::Cpu,
    neogeo::{
        Board,
        analysis::{self, Access},
    },
};

use super::Prefix;
use crate::Result;

// Both native dictionaries assign these IDs to the two CPUs.
const MAIN: ProducerId = ProducerId(0);
const SOUND: ProducerId = ProducerId(1);
const LIMIT: usize = 256;

fn cpu(producer: ProducerId) -> Option<Cpu> {
    match producer {
        MAIN => Some(Cpu::M68k),
        SOUND => Some(Cpu::Z80),
        _ => None,
    }
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct Site {
    producer: ProducerId,
    pc: Option<u64>,
    physical: Option<(StoreId, u64, u64)>,
}

impl Site {
    fn sampled(producer: ProducerId, origin: Option<NeoGeoProducerPc>) -> Self {
        let pc = origin.map(|p| u64::from(p.pc));
        let physical = origin.and_then(|p| {
            let scope = p.mapping?.scope;
            let at = scope.at(pc?)?;
            Some((
                scope.plane().store,
                scope.occurrence().ordinal,
                at.physical_offset(),
            ))
        });
        Self {
            producer,
            pc,
            physical,
        }
    }

    fn selected(self, filter: Option<SeedFilter>) -> bool {
        filter.is_none_or(|f| match self.physical {
            Some((store, generation, offset)) => {
                f.matches_point(self.producer, store, generation, offset)
            }
            None => {
                f.producer.is_none_or(|id| id == self.producer)
                    && f.store.is_none()
                    && f.generation.is_none()
                    && f.window.is_none()
            }
        })
    }

    fn json(self) -> Value {
        let mut site = json!({"producer":self.producer.0, "pc":self.pc});
        if let Some((store, generation, offset)) = self.physical {
            site["store"] = store.0.into();
            site["generation"] = generation.to_string().into();
            site["offset"] = offset.to_string().into();
        }
        site
    }
}

#[derive(PartialEq)]
pub(super) struct Capture {
    board: Board,
    rom: Vec<MappingWindow>,
    sampled: BTreeSet<MappingWindow>,
    // Selector identity is independent of the physical base on mirrored ROMs.
    cartridge: BTreeSet<InstructionMapping>,
    cycles: Vec<(u64, Site, Access)>,
    video: Option<NeoGeoVideoPage>,
}

fn cycle(board: Board, row: &EvidenceRecord) -> Vec<Access> {
    let EvidenceKind::Cycle {
        kind,
        status: CycleStatus::Ok,
        ..
    } = row.kind
    else {
        return Vec::new();
    };
    if row.backing == EvidenceBacking::IgnoredWrite {
        return Vec::new();
    }
    let cpu = match (row.part.event.producer, kind) {
        (MAIN, CycleKind::Read | CycleKind::RmwRead | CycleKind::Write | CycleKind::RmwWrite) => {
            Cpu::M68k
        }
        (SOUND, CycleKind::IoRead | CycleKind::IoWrite) => Cpu::Z80,
        _ => return Vec::new(),
    };
    let Ok(address) = u32::try_from(row.logical + u64::from(row.part.byte)) else {
        return Vec::new();
    };
    let bytes = row.data.to_le_bytes();
    let (width, value) = match row.size {
        Size::Byte => (Width::Byte, u32::from(bytes[0])),
        Size::Word => (
            Width::Word,
            u32::from(u16::from_be_bytes([bytes[0], bytes[1]])),
        ),
        Size::Long => (Width::Long, u32::from_be_bytes(bytes)),
    };
    let payload = if cpu == Cpu::Z80 && (8..=11).contains(&(address & 255)) && !kind.is_write() {
        // This read selects by address. The returned data is unrelated.
        None
    } else {
        Some(value)
    };
    analysis::accesses(board, cpu, address, width, kind.is_write(), payload)
}

// Filters can change between analyses of the same cut. Retain the whole
// bounded writer ring so a later filter can select a site on any page.
fn capture_video(
    neo: &dyn top_host_api::NeoGeoProbeExt,
    prefix: &Prefix,
) -> Result<Option<NeoGeoVideoPage>> {
    let mut query = NeoGeoVideoQuery {
        region: None,
        bank: None,
        indices: 0..0x8800,
        offset: 0,
        limit: LIMIT,
    };
    let mut history = match neo.lspc_writes(&query) {
        Ok(page) if page.cut == prefix.cut => page,
        Ok(_) | Err(DebugError::Unsupported | DebugError::Unavailable) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    while history.writes.len() < history.matched {
        query.offset = history.writes.len();
        let page = neo.lspc_writes(&query)?;
        if page.cut != history.cut
            || page.from != history.from
            || page.dropped != history.dropped
            || page.matched != history.matched
            || page.writes.is_empty()
        {
            return Ok(None);
        }
        history.writes.extend(page.writes);
    }
    Ok(Some(history))
}

pub(super) fn capture(probe: &dyn Probe, prefix: &Prefix) -> Result<Option<Capture>> {
    let Some(neo) = probe.neogeo_ext() else {
        return Ok(None);
    };
    let board = crate::neo_annotations::board(probe)?;
    let mut rom = Vec::new();
    let mut cartridge = BTreeSet::new();
    if board != Board::Cd {
        for mapping in neo.neogeo_rom_windows()? {
            let window = MappingWindow::from_scope(mapping.scope, Some(prefix.mapping));
            if prefix.image(window.store, window.generation).is_some() {
                rom.push(window);
                cartridge.insert(mapping);
            }
        }
    }
    let mut sampled = BTreeSet::new();
    let mut cycles = Vec::new();
    for (index, row) in prefix.records.iter().enumerate() {
        let producer = row.part.event.producer;
        if row.part.byte == 0 && matches!(row.kind, EvidenceKind::Instruction { .. }) {
            let origin = prefix.origins[index];
            if let (Some(mapping), Some(revision), EvidenceBacking::Physical(span)) = (
                neo.neogeo_cdl_pc(index)?.and_then(|p| p.mapping),
                origin.mapping_revision,
                row.backing,
            ) {
                let w = MappingWindow::from_scope(mapping.scope, Some(revision));
                if w.producer == producer
                    && w.store == span.store
                    && Some(w.generation) == origin.generation
                    && w.logical_to_physical(row.logical) == Some(span.start)
                    && prefix.writable(span, w.generation).is_some()
                {
                    sampled.insert(w);
                    if board != Board::Cd {
                        cartridge.insert(mapping);
                    }
                }
            }
        }
        for access in cycle(board, row) {
            cycles.push((
                row.part.event.at.edge,
                Site::sampled(producer, neo.neogeo_cdl_pc(index)?),
                access,
            ));
        }
    }
    let video = capture_video(neo, prefix)?;
    Ok(Some(Capture {
        board,
        rom,
        sampled,
        cartridge,
        cycles,
        video,
    }))
}

impl Capture {
    fn lookup<'a>(
        &self,
        prefix: &'a Prefix,
        producer: ProducerId,
        pc: u32,
    ) -> Option<(MappingWindow, u64, &'a [u8])> {
        let mut matches = self
            .rom
            .iter()
            .filter(|w| w.producer == producer && w.contains_logical(u64::from(pc)));
        let w = *matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        let offset = w.logical_to_physical(u64::from(pc))?;
        let image = prefix.image(w.store, w.generation)?;
        let bytes = image
            .bytes
            .get(usize::try_from(offset).ok()?..usize::try_from(w.physical_end()?).ok()?)?;
        Some((w, offset, bytes))
    }

    pub(super) fn prepare(
        &self,
        prefix: &Prefix,
        filter: Option<SeedFilter>,
        windows: &mut Vec<MappingWindow>,
        seeds: &mut Vec<Seed>,
    ) -> Vec<Value> {
        let mut roots = Vec::new();
        windows.extend(self.sampled.iter().chain(&self.rom).copied());
        for (producer, cpu) in [(MAIN, Cpu::M68k), (SOUND, Cpu::Z80)] {
            let lookup = |pc| self.lookup(prefix, producer, pc);
            for root in analysis::roots(self.board, cpu, |pc| lookup(pc).map(|(_, _, bytes)| bytes))
            {
                let Some((w, offset, _)) = lookup(root.pc) else {
                    continue;
                };
                let site = Site {
                    producer,
                    pc: Some(u64::from(root.pc)),
                    physical: Some((w.store, w.generation, offset)),
                };
                if !site.selected(filter) {
                    continue;
                }
                seeds.push(Seed {
                    producer,
                    store: w.store,
                    generation: w.generation,
                    offset,
                    logical: w.logical_alias(offset),
                    provenance: SeedProvenance::Board,
                });
                roots.push(json!({"name":root.name,"source":root.source,"site":site.json(),"evidence":"static_candidate"}));
            }
        }
        let mut seen = BTreeSet::new();
        // Opcode claims already seed the worklist. Report each distinct RAM
        // entry without promoting a DMA destination or a prefetch to code.
        for (row, origin) in prefix.records.iter().zip(&prefix.origins) {
            if row.part.byte != 0
                || !matches!(row.kind, EvidenceKind::Instruction { fetch: Some(_) })
            {
                continue;
            }
            let (EvidenceBacking::Physical(span), Some(generation)) =
                (row.backing, origin.generation)
            else {
                continue;
            };
            let Some(scope) = prefix
                .overlays
                .get(&(span.store, generation))
                .and_then(|o| o.scope)
            else {
                continue;
            };
            let producer = row.part.event.producer;
            let site = Site {
                producer,
                pc: Some(row.logical),
                physical: Some((span.store, generation, span.start)),
            };
            if scope.plane().producer == producer
                && scope
                    .at(row.logical)
                    .is_some_and(|p| p.physical_offset() == span.start)
                && site.selected(filter)
                && seen.insert(site)
            {
                let name = if producer == MAIN {
                    "PROGRAM_RAM"
                } else {
                    "Z80_RAM"
                };
                roots.push(json!({"name":name,"site":site.json(),"evidence":"observed"}));
            }
        }
        roots
    }
}

fn direction(bits: u8) -> &'static str {
    match bits {
        1 => "read",
        2 => "write",
        _ => "read/write",
    }
}

fn evidence(observed: bool) -> &'static str {
    if observed {
        "observed"
    } else {
        "static_candidate"
    }
}

#[derive(Default)]
struct Register {
    directions: u8,
    sites: BTreeMap<(Site, u32, bool), u8>,
}

#[derive(Default)]
struct Census {
    registers: BTreeMap<(ProducerId, &'static str), Register>,
    links: BTreeSet<(Site, &'static str, Access, bool)>,
}

impl Census {
    fn record(&mut self, site: Site, access: Access, observed: bool) {
        let reg = self
            .registers
            .entry((site.producer, access.register))
            .or_default();
        let flag = if access.write { 2 } else { 1 };
        reg.directions |= flag;
        *reg.sites
            .entry((site, access.address, observed))
            .or_default() |= flag;
        if !access.write {
            if site.producer == SOUND && (8..=11).contains(&access.address) {
                self.links.insert((site, "m1_bank", access, observed));
            }
            return;
        }
        let asset = match access.register {
            "REG_SOUND" => "sound_command",
            "REG_VRAMADDR" => "vram_address",
            "REG_VRAMRW" => "vram",
            "PALETTE_RAM" => "palette",
            "YM2610_A0" | "YM2610_A1" | "YM2610_D0" | "YM2610_D1" => "ym2610",
            _ => return,
        };
        self.links.insert((site, asset, access, observed));
    }

    fn mmio(&self, omitted: &mut usize) -> Vec<Value> {
        let mut left = LIMIT;
        self.registers
            .iter()
            .map(|(&(producer, name), reg)| {
                let sites: Vec<_> = reg
                    .sites
                    .iter()
                    .take(left)
                    .map(|(&(site, address, observed), &bits)| {
                        let mut row = site.json();
                        row["address"] = address.into();
                        row["direction"] = direction(bits).into();
                        row["evidence"] = evidence(observed).into();
                        row
                    })
                    .collect();
                left -= sites.len();
                *omitted += reg.sites.len() - sites.len();
                json!({"producer":producer.0, "register":name,"direction":direction(reg.directions),
                "site_count":reg.sites.len(),"sites":sites})
            })
            .collect()
    }
}

fn vram(index: u16) -> &'static str {
    match index {
        0..=0x6fff | 0x8000..=0x85ff => "sprite",
        0x7000..=0x74ff => "fix",
        _ => "vram",
    }
}

impl Capture {
    fn assets(&self, prefix: &Prefix, filter: Option<SeedFilter>) -> (Vec<Value>, usize) {
        let mut matched = 0;
        let mut assets = Vec::new();
        if let Some(video) = &self.video {
            let mut strobes = BTreeMap::new();
            if self.board == Board::Cd {
                for &(edge, site, access) in &self.cycles {
                    if site.producer == MAIN
                        && access.write
                        && matches!(access.register, "PALETTE_RAM" | "REG_VRAMRW")
                    {
                        strobes.insert((edge, site.pc, access.register), site.physical);
                    }
                }
            }
            for write in &video.writes {
                let mut site = Site::sampled(MAIN, write.producer);
                if self.board == Board::Cd {
                    // The video tracker has a separate continuity counter,
                    // not the installation ordinal. Require the exact CPU
                    // strobe before attaching a CDL generation to its PC.
                    let register = if write.bank.is_some() {
                        "PALETTE_RAM"
                    } else {
                        "REG_VRAMRW"
                    };
                    site.physical = if write.dma_beat.is_some() {
                        None
                    } else {
                        strobes
                            .get(&(write.at.edge, site.pc, register))
                            .copied()
                            .flatten()
                    };
                }
                if !site.selected(filter) {
                    continue;
                }
                matched += 1;
                if matched > LIMIT {
                    continue;
                }
                let asset = if write.bank.is_some() {
                    "palette"
                } else {
                    vram(write.index)
                };
                assets.push(
                    json!({"asset":asset,"evidence":"observed","site":site.json(),
                    "index":write.index,"bank":write.bank,"lanes":write.lanes,"value":write.value,
                    "dma_beat":write.dma_beat,"edge":write.at.edge.to_string()}),
                );
            }
        }
        for (&(store, generation), image) in &prefix.overlays {
            let Some(writer) = image.writer else { continue };
            if filter.is_some_and(|f| {
                !f.matches_point(image.event.producer, store, generation, image.span.start)
            }) {
                continue;
            }
            let name = prefix.stores.iter().find(|s| s.id == store).map(|s| s.name);
            assets.push(json!({"asset":"cd_overlay","evidence":"observed","writer":writer.as_str(),
                "pc":image.pc,"store":store.0,"name":name,"request_label":image.label,
                "generation":generation.to_string(),
                "start":image.span.start.to_string(),"end":image.span.end.to_string(),
                "edge":image.event.at.edge.to_string(),
                "source":image.source.map(|s| json!({"store":s.store.0,"start":s.start.to_string(),"end":s.end.to_string()}))}));
        }
        (assets, matched)
    }

    fn census(
        &self,
        prefix: &Prefix,
        result: &AnalysisResult,
        filter: Option<SeedFilter>,
    ) -> Census {
        let mut census = Census::default();
        for &(_, site, access) in &self.cycles {
            if site.selected(filter) {
                census.record(site, access, true);
            }
        }
        let mut decoded = BTreeSet::new();
        for region in &result.regions {
            if region.kind != RegionKind::Code {
                continue;
            }
            let at = &region.location;
            let (Some(cpu), Some(alias)) = (cpu(at.producer), at.logical) else {
                continue;
            };
            let site = Site {
                producer: at.producer,
                pc: Some(alias.index),
                physical: Some((at.store, at.generation, at.start)),
            };
            if !site.selected(filter) || decoded.contains(&(site, at.end)) {
                continue;
            }
            let (base, bytes) = if let Some(image) = prefix.image(at.store, at.generation) {
                (0, image.bytes.as_ref())
            } else if let Some(piece) = prefix.overlays.get(&(at.store, at.generation)) {
                (piece.span.start, piece.bytes.as_slice())
            } else {
                continue;
            };
            let (Ok(start), Ok(end), Ok(pc)) = (
                usize::try_from(at.start - base),
                usize::try_from(at.end - base),
                u32::try_from(alias.index),
            ) else {
                continue;
            };
            let Some(bytes) = bytes.get(start..end) else {
                continue;
            };
            // Raw observed runs can start on an extension byte. Only the
            // analyzer's complete instruction regions have mnemonic text.
            if region.evidence == Evidence::Observed
                && top_probe::listing::decode(cpu, pc, bytes)
                    .is_none_or(|row| Some(&row.instruction) != region.text.as_ref())
            {
                continue;
            }
            decoded.insert((site, at.end));
            for access in analysis::decoded(self.board, cpu, pc, bytes) {
                census.record(site, access, false);
            }
        }
        census
    }

    pub(super) fn summary(
        &self,
        prefix: &Prefix,
        result: &AnalysisResult,
        filter: Option<SeedFilter>,
        mut roots: Vec<Value>,
    ) -> Value {
        let census = self.census(prefix, result, filter);
        let (mut assets, matched) = self.assets(prefix, filter);
        let mut omitted = roots.len().saturating_sub(LIMIT);
        roots.truncate(LIMIT);
        let mmio = census.mmio(&mut omitted);
        omitted += (assets.len() + census.links.len()).saturating_sub(LIMIT);
        assets.truncate(LIMIT);
        for &(site, asset, access, observed) in census.links.iter().take(LIMIT - assets.len()) {
            assets.push(
                json!({"asset":asset,"evidence":evidence(observed),"site":site.json(),
                "register":access.register,"address":access.address,"value":access.value}),
            );
        }
        let video = self.video.as_ref().map(|v| {
            omitted += matched.saturating_sub(LIMIT);
            json!({"from":v.from.edge.to_string(),"dropped":v.dropped.to_string(),"matched":matched})
        });
        let board = match self.board {
            Board::Aes => "aes",
            Board::Mvs => "mvs",
            Board::Cd => "cd",
        };
        json!({"board":board,"roots":roots,"mmio":mmio,"asset_links":assets,"video":video,
            "omitted":omitted,"truncated":omitted != 0})
    }
}
