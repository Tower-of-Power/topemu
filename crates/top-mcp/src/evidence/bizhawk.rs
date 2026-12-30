// SPDX-License-Identifier: MPL-2.0
//! `BizHawk` CDL revision 2, GEN subtype (single-source, pinned below).
//!
//! `BinaryWriter` strings carry a seven-bit encoded UTF-8 byte length. All
//! strings here are shorter than 128 bytes. The magic and space-padded
//! 15-byte subtype precede a little-endian i32 block count. Each block is a
//! name, i32 byte count and one OR mask per byte. The consumer checks the
//! entire domain set and all lengths, even when only one CPU is selected.
//!
//! 01 marks 68000 execution (no operand bit), 04 its data. 08 and 10
//! distinguish a Z80 instruction's first and remaining bytes, 20 its data.
//! 40 is a DMA source. Keep 02 and 80 clear. Project reads only, since
//! the wire has no write role. Never infer a CPU from the destination.
//! Parallel SRAM uses decoded address minus aperture start, with length
//! covering all touched 8 KiB pages. A mirrored chip loses the alias.
//!
//! References, BizHawk@c6987c8e432adf1112abcd1bc7f81f3aa1793536:
//! - `src/BizHawk.Emulation.Common/Base Implementations/CodeDataLog.cs:73-94,142-154,180-194`
//! - `src/BizHawk.Emulation.Cores/Consoles/Sega/gpgx64/GPGX.ICodeDataLogger.cs:15-28,38-56`
//! - `src/BizHawk.Emulation.Cores/Consoles/Sega/gpgx64/LibGPGX.cs:174-188`
//! - `waterbox/gpgx/cinterface/cinterface.c:282-287,468-508,586-599,729-769`

use super::{Filter, Frozen, Location, MAX_FILE, Overlays, Prefix, Projection, check_access};
use crate::{
    Result, ToolError,
    cdl_mesen::{Losses, Projected},
};
use serde_json::json;
use std::{num::NonZeroU8, sync::OnceLock};
use top_host_api::{
    CdlFlags, DebugError, DmaKind, MdProbeExt, MdSaveWindow, Probe,
    evidence::{
        EvidenceBacking, EvidencePlane, ProducerDescriptor, ProducerId, ProducerKind,
        StoreDescriptor, StoreId,
    },
};

const MAIN: ProducerId = ProducerId(1);
const SOUND: ProducerId = ProducerId(2);
const DMA: ProducerId = ProducerId(3);
const CART: StoreId = StoreId(2);
const WORK: StoreId = StoreId(3);
const ZRAM: StoreId = StoreId(4);
const SAVE: StoreId = StoreId(8);

const RAM_STORES: [StoreDescriptor; 2] = [
    StoreDescriptor {
        id: WORK,
        name: "Work RAM",
        byte_len: 65536,
    },
    StoreDescriptor {
        id: ZRAM,
        name: "Sound RAM",
        byte_len: 8192,
    },
];

#[derive(PartialEq)]
pub(super) struct Profile {
    save: Option<MdSaveWindow>,
    native: Option<Native>,
}

#[derive(PartialEq)]
struct Native {
    pages: Vec<(ProducerId, StoreId, u64, Vec<CdlFlags>)>,
    dma: Vec<(StoreId, u64)>,
    losses: super::Losses,
}

impl Profile {
    pub(super) fn from_md(md: &dyn MdProbeExt) -> Self {
        Self {
            save: md.md_save_window(),
            native: None,
        }
    }

    fn sram(&self, bytes: u64) -> Result<(&'static str, u64, usize)> {
        let save = self
            .save
            .ok_or_else(|| ToolError::new("Missing GEN SRAM wiring."))?;
        let width = save
            .end_inclusive
            .checked_sub(save.start)
            .ok_or_else(invalid)?;
        if !matches!(save.stride, 1 | 2)
            || (save.stride == 2 && width & 1 != 0)
            || u64::from(width / u32::from(save.stride)) + 1 != bytes
        {
            return Err(ToolError::new(
                "GEN cannot uniquely place mirrored or partial SRAM.",
            ));
        }
        let pages = save.end_inclusive / 8192 - save.start / 8192 + 1;
        Ok(("SRAM", u64::from(pages) * 8192, usize::from(save.stride)))
    }
}

impl Prefix {
    // This adapter can lend flags, but cannot supply pinned bytes to the
    // disassembler or a generation to a lossless evidence export.
    pub(super) fn native_md(&self) -> bool {
        self.gen_profile
            .as_ref()
            .is_some_and(|p| p.native.is_some())
    }
}

fn retain_dma(
    history: top_host_api::MdDmaProvenance,
    since: u64,
    losses: &mut super::Losses,
    dma: &mut Vec<(StoreId, u64)>,
) {
    let c = history.counters;
    for (reason, count) in [
        ("dma_evicted", c.evicted),
        ("dma_dropped", c.dropped),
        ("dma_gaps", c.gaps),
    ] {
        if count != 0 {
            losses.insert((reason, "record"), count);
        }
    }
    for row in history.records {
        if row.kind != DmaKind::Bus
            || row.transfer.at.edge < since
            || row.bus_time.is_some_and(|t| t.edge < since)
        {
            continue;
        }
        if let Some(source) = row.transfer.source {
            dma.push((source.span.store, source.span.start));
        } else {
            *losses.entry(("dma_unmapped", "byte")).or_default() += 1;
        }
    }
}

/// Standalone MD retains cartridge pages and RAM flags separately. Copy
/// both before cdl.stop drops them. DMA provenance is independently opt-in.
pub(super) fn native(probe: &dyn Probe) -> Result<Option<Frozen>> {
    let Some(md) = probe.md_ext() else {
        return Ok(None);
    };
    let cut = match md.md_cdl_cut() {
        Ok(cut) => cut,
        Err(DebugError::Unsupported) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    check_access(&cut.access)?;
    let mut stores = cut.cartridge.stores().to_vec();
    stores.extend(RAM_STORES);
    stores.sort_by_key(|s| s.id);
    let mut producers = cut.cartridge.producers().to_vec();
    let mut planes = cut.cartridge.planes().to_vec();
    for producer in [MAIN, SOUND] {
        planes.extend([WORK, ZRAM].map(|store| EvidencePlane { producer, store }));
    }
    let mut losses = super::Losses::new();
    if cut.cartridge_discontinuities != 0 {
        losses.insert(
            ("cartridge_discontinuity", "event"),
            cut.cartridge_discontinuities,
        );
    }
    let unmapped = cut
        .cartridge
        .records()
        .iter()
        .filter(|r| r.backing == EvidenceBacking::Unknown)
        .count();
    if unmapped > 0 {
        losses.insert(("unmapped", "fragment"), unmapped as u64);
    }
    let mut dma = Vec::new();
    match md.md_dma_provenance() {
        Ok(history) => {
            producers.push(ProducerDescriptor {
                id: DMA,
                name: "VDP DMA",
                kind: ProducerKind::Dma,
                source: None,
                space: producers.first().ok_or_else(invalid)?.space,
                unit: NonZeroU8::MIN,
            });
            planes.extend(
                stores
                    .iter()
                    .filter(|s| s.id != ZRAM)
                    .map(|s| EvidencePlane {
                        producer: DMA,
                        store: s.id,
                    }),
            );
            retain_dma(history, cut.since, &mut losses, &mut dma);
        }
        Err(DebugError::Unsupported | DebugError::Unavailable) => {
            losses.insert(("dma_unavailable", "plane"), 1);
        }
        Err(error) => return Err(error.into()),
    }
    planes.sort_unstable();
    let pages = cut
        .planes
        .into_iter()
        .map(|p| (p.producer, p.store, p.start, p.flags.to_vec()))
        .collect();
    let native = Native { pages, dma, losses };
    Ok(Some(Frozen {
        access: cut.access,
        projection: OnceLock::new(),
        analysis: None,
        data: Prefix {
            neo: None,
            omitted_labels: 0,
            md: None,
            gen_profile: Some(Profile {
                save: md.md_save_window(),
                native: Some(native),
            }),
            cut: cut.cut,
            mapping: 0,
            symbols: 0,
            producers,
            stores,
            planes,
            dropped: cut.cartridge.dropped,
            records: vec![],
            origins: vec![],
            images: vec![],
            overlays: Overlays::new(),
            qualified: std::collections::BTreeMap::new(),
            edges: vec![],
            edge_evictions: 0,
            edge_losses: 0,
            unavailable_edges: 0,
            fetched: top_host_api::Ym2610ReadCoverage::default(),
        },
    }))
}

struct Block {
    store: StoreId,
    offset: usize,
    len: usize,
    stride: usize,
    physical_len: u64,
}

fn invalid() -> ToolError {
    ToolError::new("Invalid or oversized BizHawk GEN domain or byte offset.")
}

fn string(file: &mut Vec<u8>, text: &str) {
    file.push(u8::try_from(text.len()).expect("fixed short GEN name"));
    file.extend_from_slice(text.as_bytes());
}

struct Writer {
    file: Vec<u8>,
    blocks: Vec<Block>,
    losses: Losses,
    layout: Vec<serde_json::Value>,
}

impl Writer {
    fn new(prefix: &Prefix, profile: &Profile, filter: &Filter) -> Result<Self> {
        let mut file = Vec::new();
        string(&mut file, "BIZHAWK-CDL-2");
        string(&mut file, "GEN            ");
        let count = file.len();
        file.extend_from_slice(&0_i32.to_le_bytes());
        let mut losses = Losses::default();
        let mut blocks = Vec::new();
        let mut layout = Vec::new();
        for store in &prefix.stores {
            let id = store.id;
            let (name, len, stride) = match id {
                CART => ("MD CART", store.byte_len, 1),
                WORK if store.byte_len == 65536 => ("68K RAM", 65536, 1),
                ZRAM if store.byte_len == 8192 => ("Z80 RAM", 8192, 1),
                SAVE => profile.sram(store.byte_len)?,
                WORK | ZRAM => return Err(invalid()),
                _ => {
                    if filter.store == Some(id) {
                        return Err(ToolError::new("The selected store has no GEN domain."));
                    }
                    if filter.store.is_none() {
                        losses.add("unsupported_store", "store", 1);
                    }
                    continue;
                }
            };
            let size = i32::try_from(len).map_err(|_| invalid())?;
            string(&mut file, name);
            file.extend_from_slice(&size.to_le_bytes());
            let offset = file.len();
            let len = usize::try_from(len).map_err(|_| invalid())?;
            let end = offset
                .checked_add(len)
                .filter(|&n| n <= MAX_FILE)
                .ok_or_else(invalid)?;
            if len == 0 {
                return Err(invalid());
            }
            file.resize(end, 0);
            blocks.push(Block {
                store: id,
                offset,
                len,
                stride,
                physical_len: store.byte_len,
            });
            let generations: Vec<_> = prefix
                .images
                .iter()
                .filter(|i| i.store == id && filter.generation.is_none_or(|g| g == i.generation))
                .map(|i| i.generation.to_string())
                .collect();
            losses.add(
                "generation",
                "image",
                generations.len().saturating_sub(1) as u64,
            );
            layout.push(json!({"store":id.0,"name":name,"offset":offset.to_string(),
                "byte_len":len.to_string(),"stride":stride,"generations":generations}));
        }
        if ![CART, WORK, ZRAM]
            .iter()
            .all(|id| blocks.iter().any(|b| b.store == *id))
        {
            return Err(ToolError::new(
                "GEN requires MD CART, 64 KiB 68K RAM and 8 KiB Z80 RAM.",
            ));
        }
        file[count..count + 4].copy_from_slice(
            &i32::try_from(blocks.len())
                .map_err(|_| invalid())?
                .to_le_bytes(),
        );
        Ok(Self {
            file,
            blocks,
            losses,
            layout,
        })
    }

    fn mark(&mut self, at: Location, kind: ProducerKind, flags: CdlFlags) -> Result<()> {
        let Some(block) = self.blocks.iter().find(|b| b.store == at.store) else {
            self.losses.add("unsupported_store", "claim", 1);
            return Ok(());
        };
        if at.start >= block.physical_len {
            return Err(invalid());
        }
        let index = usize::try_from(at.start)
            .ok()
            .and_then(|n| n.checked_mul(block.stride))
            .filter(|&n| n < block.len)
            .ok_or_else(invalid)?;
        let (code, operand, read) = match (at.producer, kind) {
            (MAIN, ProducerKind::Cpu { isa: "m68000" }) => (1, 1, 4),
            (SOUND, ProducerKind::Cpu { isa: "z80" }) => (8, 16, 32),
            (DMA, ProducerKind::Dma) => (0, 0, 64),
            _ => {
                self.losses.add("unsupported_producer", "claim", 1);
                return Ok(());
            }
        };
        let has = |flag| flags.intersects(flag);
        let mut mark = 0;
        if has(CdlFlags::CODE) {
            mark |= code;
        }
        if has(CdlFlags::OPERAND) {
            mark |= operand;
        }
        if has(CdlFlags::DATA_READ) {
            mark |= read;
        }
        for (detail, lost) in [
            ("operand", operand == 1 && has(CdlFlags::OPERAND)),
            ("write", has(CdlFlags::DATA_WRITE)),
            ("modified_code", has(CdlFlags::MODIFIED_CODE)),
            ("unmarked", mark == 0),
        ] {
            self.losses.add(detail, "claim", u64::from(lost));
        }
        self.file[block.offset + index] |= mark;
        Ok(())
    }

    fn finish(self) -> Projected {
        let (mut code, mut data, mut both) = (0_u64, 0_u64, 0_u64);
        for b in &self.blocks {
            for mark in &self.file[b.offset..b.offset + b.len] {
                let executed = mark & 0x19 != 0;
                let read = mark & 0x64 != 0;
                code += u64::from(executed);
                data += u64::from(read);
                both += u64::from(executed && read);
            }
        }
        let report = json!({"schema":"topemu.cdl-bizhawk/1","format":"BIZHAWK-CDL-2","subtype":"GEN",
            "file_bytes":self.file.len().to_string(),"layout":self.layout,"losses":self.losses.json(),
            "totals":{"code_bytes":code.to_string(),"data_bytes":data.to_string(),"code_and_data_bytes":both.to_string()}});
        Projected {
            file: self.file,
            report,
        }
    }
}

pub(super) fn project(
    prefix: &Prefix,
    projection: &Projection,
    filter: &Filter,
) -> Result<Projected> {
    let profile = prefix
        .gen_profile
        .as_ref()
        .ok_or_else(|| ToolError::new("GEN requires MD family evidence."))?;
    let mut writer = Writer::new(prefix, profile, filter)?;
    let kind = |id| {
        prefix
            .producers
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.kind)
            .ok_or_else(invalid)
    };
    for &(at, flags, _, observations) in &projection.claims {
        if filter.includes(&at) {
            writer
                .losses
                .add("logical", "claim", u64::from(at.logical.is_some()));
            writer
                .losses
                .add("observations", "observation", observations);
            writer.mark(at, kind(at.producer)?, flags)?;
        }
    }
    if let Some(native) = &profile.native {
        let mut add = |producer, store, start, flags| {
            let at = Location {
                producer,
                store,
                start,
                generation: 0,
                logical: None,
            };
            if filter.includes(&at) {
                writer.mark(at, kind(producer)?, flags)?;
            }
            Ok::<_, ToolError>(())
        };
        for (producer, store, start, bytes) in &native.pages {
            for (i, &flags) in bytes.iter().enumerate() {
                if !flags.is_empty() {
                    add(
                        *producer,
                        *store,
                        start.checked_add(i as u64).ok_or_else(invalid)?,
                        flags,
                    )?;
                }
            }
        }
        for &(store, start) in &native.dma {
            add(DMA, store, start, CdlFlags::DATA_READ)?;
        }
    } else {
        writer.losses.add("dma_unavailable", "plane", 1);
    }
    Ok(writer.finish())
}

pub(super) fn capture_losses(prefix: &Prefix) -> super::Losses {
    prefix
        .gen_profile
        .as_ref()
        .and_then(|p| p.native.as_ref())
        .map(|n| n.losses.clone())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prefix() -> Prefix {
        Prefix {
            neo: None,
            omitted_labels: 0,
            md: None,
            gen_profile: Some(Profile {
                save: None,
                native: None,
            }),
            cut: top_host_api::Time::md(0),
            mapping: 0,
            symbols: 0,
            producers: vec![],
            planes: vec![],
            records: vec![],
            dropped: 0,
            origins: vec![],
            images: vec![],
            overlays: Overlays::new(),
            qualified: std::collections::BTreeMap::new(),
            edges: vec![],
            edge_evictions: 0,
            edge_losses: 0,
            unavailable_edges: 0,
            fetched: top_host_api::Ym2610ReadCoverage::default(),
            stores: [(CART, 2), (WORK, 65536), (ZRAM, 8192)]
                .map(|(id, byte_len)| StoreDescriptor {
                    id,
                    name: "test",
                    byte_len,
                })
                .to_vec(),
        }
    }

    #[test]
    fn bizhawk_gen_unites_producers_without_spilling_into_the_next_domain() {
        let p = prefix();
        let mut writer =
            Writer::new(&p, p.gen_profile.as_ref().unwrap(), &Filter::default()).unwrap();
        let at = Location {
            producer: MAIN,
            store: CART,
            start: 1,
            generation: 1,
            logical: None,
        };
        let main = ProducerKind::Cpu { isa: "m68000" };
        let roles = CdlFlags::CODE | CdlFlags::OPERAND | CdlFlags::DATA_READ;
        writer.mark(at, main, roles).unwrap();
        writer
            .mark(
                Location {
                    producer: SOUND,
                    ..at
                },
                ProducerKind::Cpu { isa: "z80" },
                roles,
            )
            .unwrap();
        writer
            .mark(
                Location {
                    producer: DMA,
                    ..at
                },
                ProducerKind::Dma,
                CdlFlags::DATA_READ,
            )
            .unwrap();
        writer
            .mark(
                Location { start: 0, ..at },
                main,
                CdlFlags::DATA_WRITE | CdlFlags::MODIFIED_CODE,
            )
            .unwrap();
        assert!(
            writer
                .mark(Location { start: 2, ..at }, main, roles)
                .is_err()
        );
        let index = writer.blocks[0].offset;
        let result = writer.finish();
        assert_eq!(&result.file[index..index + 2], &[0, 0x7d]);
        assert_eq!(result.report["totals"]["code_and_data_bytes"], "1");
        assert!(
            result.report["losses"]
                .as_array()
                .unwrap()
                .iter()
                .any(|l| l["detail"] == "modified_code")
        );
    }

    #[test]
    fn bizhawk_gen_rejects_bad_geometry_before_writing() {
        let mut p = prefix();
        let init = |p: &Prefix| Writer::new(p, p.gen_profile.as_ref().unwrap(), &Filter::default());
        p.stores[0].byte_len = u64::MAX;
        assert!(init(&p).is_err());
        p.stores[0].byte_len = 2;
        p.stores.push(StoreDescriptor {
            id: SAVE,
            name: "save",
            byte_len: 2,
        });
        assert!(init(&p).is_err());
        p.gen_profile.as_mut().unwrap().save = Some(MdSaveWindow {
            start: 1,
            end_inclusive: 7,
            stride: 2,
        });
        assert!(init(&p).is_err());
        let profile = p.gen_profile.as_mut().unwrap();
        profile.save = Some(MdSaveWindow {
            start: 1,
            end_inclusive: 4,
            stride: 2,
        });
        assert!(profile.sram(2).is_err());
        profile.save = Some(MdSaveWindow {
            start: 8191,
            end_inclusive: 8192,
            stride: 1,
        });
        assert_eq!(profile.sram(2).unwrap(), ("SRAM", 16384, 1));
        p.stores.truncate(2);
        assert!(init(&p).is_err());
    }
}
