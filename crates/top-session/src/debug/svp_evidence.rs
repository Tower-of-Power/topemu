// SPDX-License-Identifier: MPL-2.0
//! Freeze the retained SVP journal. Derive IRAM occurrences from committed
//! writes and consumed words only, so a discovery pass cannot allocate one.

use super::{
    md_evidence::{Log, SOUND, Writes},
    overlays::{OverlayExtent, OverlayOrigin},
    svp::DSP,
};
use alloc::{collections::BTreeMap, sync::Arc, vec::Vec};
use top_core::observe::svp::{DRAM, IRAM, IROM, PROGRAM, RAM0, RAM1};
use top_host_api::{
    DebugError, MdEdgeCut, MdSvp,
    evidence::{
        ContinuitySegment, EvidenceBacking, EvidenceImage, EvidenceKey, EvidenceKind,
        EvidenceOrigin, EvidenceRecord, EvidenceView, PhysicalSpan, StoreId,
    },
};

fn image(store: StoreId, generation: u64, bytes: &[u8]) -> EvidenceImage {
    EvidenceImage {
        store,
        generation,
        writable: !matches!(store, PROGRAM | IROM),
        bytes: Arc::from(bytes),
        labels: Arc::from([]),
    }
}

impl Log {
    pub(crate) fn freeze_svp(
        &self,
        chip: &MdSvp<'_>,
        access: &Arc<()>,
        symbols: &top_probe::symbols::Symbols,
    ) -> Result<MdEdgeCut<'_>, DebugError> {
        let view = self.view()?;
        let Pins {
            mut images,
            origins,
        } = pins(&self.sparse, view, &self.initial_iram, chip, self.writes())?;
        if let Some(cart) = images.iter_mut().find(|image| image.store == PROGRAM) {
            cart.labels = super::md_edges::cartridge_labels(view.records(), symbols);
        }
        Ok(MdEdgeCut {
            expansion_revision: None,
            view,
            cut: chip.cut,
            origins,
            images,
            access: Arc::downgrade(access),
            edges: Vec::new(),
            evicted: 0,
            lost: 0,
            unavailable: 0,
        })
    }
}

pub(crate) struct Pins {
    pub images: Vec<EvidenceImage>,
    pub origins: Vec<EvidenceOrigin>,
}

pub(crate) fn cartridge(store: StoreId) -> bool {
    matches!(store, PROGRAM | IRAM | IROM | RAM0 | RAM1 | DRAM)
}

/// Leave expansion records in their original positions for the CD adapter.
pub(crate) fn pins(
    sparse: &crate::SparseCdl<'_>,
    view: EvidenceView<'_>,
    initial_iram: &[u8],
    chip: &MdSvp<'_>,
    writes: Writes<'_>,
) -> Result<Pins, DebugError> {
    let mut images = Vec::new();
    let mut initial = if initial_iram.is_empty() {
        chip.iram.to_vec()
    } else {
        initial_iram.to_vec()
    };
    // Cartridge boot installs interrupt stubs without modelling bus
    // cycles (HACK-0010). Before the first recorded write to a word,
    // its first read is authoritative for the initial installation.
    let mut seen = [false; 1024];
    for row in view.records().iter().filter(|row| iram(row)) {
        let EvidenceBacking::Physical(span) = row.backing else {
            continue;
        };
        let start = usize::try_from(span.start).map_err(|_| DebugError::InvalidTarget)?;
        if !core::mem::replace(&mut seen[start / 2], true)
            && !matches!(row.kind, EvidenceKind::Cycle {kind, ..} if kind.is_write())
        {
            initial[start..start + 2].copy_from_slice(&row.data.to_le_bytes()[..2]);
        }
    }
    for store in view.stores() {
        let bytes = match store.id {
            PROGRAM => chip.cart,
            IRAM => &initial,
            IROM => chip.irom.ok_or(DebugError::Unavailable)?,
            RAM0 => &chip.data[..512],
            RAM1 => &chip.data[512..],
            DRAM => chip.dram,
            _ => continue,
        };
        images.push(image(store.id, generation(store.id), bytes));
    }

    let mut origins = origins(sparse, view, &initial, &mut images)?;
    validate_ram(view.records(), &mut origins, &images, writes);
    images.sort_unstable_by_key(|i| (i.store, i.generation));
    Ok(Pins { images, origins })
}

// Data RAM has a single pinned image at the cut. Reject earlier
// installations even when an excluded writer restored identical bytes.
fn validate_ram(
    rows: &[EvidenceRecord],
    origins: &mut [EvidenceOrigin],
    images: &[EvidenceImage],
    writes: Writes<'_>,
) {
    let order = |event: EvidenceKey| {
        let rank = if event.producer == DSP.id {
            256
        } else {
            u16::from(writes.ranks[usize::from(event.producer == SOUND)])
        };
        (event.at.edge, rank, event.ordinal)
    };
    let ram = |row: &EvidenceRecord| match row.backing {
        EvidenceBacking::Physical(span) if matches!(span.store, RAM0 | RAM1 | DRAM) => Some(span),
        _ => None,
    };
    let mut latest = BTreeMap::new();
    for row in rows.iter().chain(writes.excluded) {
        let Some(span) = ram(row) else { continue };
        if matches!(row.kind, EvidenceKind::Cycle {kind, ..} if kind.is_write()) {
            for at in span.start..span.end {
                let key = order(row.part.event);
                let last = latest.entry((span.store, at)).or_insert(key);
                *last = (*last).max(key);
            }
        }
    }
    for (row, origin) in rows.iter().zip(origins) {
        let Some(span) = ram(row) else { continue };
        let sample = match row.kind {
            EvidenceKind::Instruction { fetch: Some(fetch) } => fetch.event,
            _ => row.part.event,
        };
        let bytes = row.data.to_le_bytes();
        let image = images
            .iter()
            .find(|image| image.store == span.store)
            .expect("SVP RAM");
        let current = (span.start..span.end).zip(bytes).all(|(at, byte)| {
            let valid = latest.get(&(span.store, at)).is_none_or(|&write| {
                if matches!(row.kind, EvidenceKind::Cycle {kind, ..} if kind.is_write()) {
                    write == order(sample)
                } else if sample.producer == DSP.id {
                    write < order(sample)
                } else {
                    // Host reads sample before writes at a shared tick.
                    write.0 < sample.at.edge
                }
            });
            valid && image.bytes[usize::try_from(at).expect("SVP offset")] == byte
        });
        if !current || writes.lost & (1 << span.store.0) != 0 {
            origin.generation = None;
        }
    }
}

fn origins(
    sparse: &crate::SparseCdl<'_>,
    view: EvidenceView<'_>,
    initial: &[u8],
    images: &mut Vec<EvidenceImage>,
) -> Result<Vec<EvidenceOrigin>, DebugError> {
    // Recreate the sparse overlay in bounded chunks. A full export image
    // is materialized only for a sealed execution, never for every store.
    let mut history = sparse.overlays(ContinuitySegment(0));
    let mut load = history.begin()?;
    load.complete_load(
        None,
        &[OverlayExtent {
            span: PhysicalSpan {
                store: IRAM,
                start: 0,
                end: initial.len() as u64,
            },
            bytes: Some(initial),
        }],
    )?;
    load.retain()?;
    let mut live = initial.to_vec();
    let base_images = images.len();
    let mut installed = alloc::vec![Some(1); initial.len()/2];
    let mut origins: Vec<EvidenceOrigin> = Vec::with_capacity(view.records().len());
    for rows in view.records().chunks(128) {
        if rows.iter().any(iram) && !history.lost_continuity() {
            let mut pass = history.begin()?;
            for row in rows.iter().filter(|row| iram(row)) {
                pass.record_current(row)?;
            }
            // A failed seal withdraws bindings. Leave their origins unknown.
            let _ = pass.retain();
        }
        for row in rows {
            let mut origin = EvidenceOrigin {
                generation: None,
                mapping_revision: None,
            };
            if let EvidenceBacking::Physical(span) = row.backing {
                if !cartridge(span.store) {
                    origins.push(origin);
                    continue;
                }
                let unit = if row.part.event.producer == DSP.id {
                    2
                } else {
                    1
                };
                let mut logical = row.logical * unit + u64::from(row.part.byte);
                if unit == 2 && matches!(row.kind, EvidenceKind::Instruction { .. }) {
                    logical &= 0x1_ffff;
                }
                origin.mapping_revision = Some(MdEdgeCut::translation(logical, span.start));
                origin.generation = Some(generation(span.store));
                if span.store == IRAM {
                    let start =
                        usize::try_from(span.start).map_err(|_| DebugError::InvalidTarget)?;
                    origin.generation = installed[start / 2].filter(|_| !history.lost_continuity());
                    match row.kind {
                        EvidenceKind::Cycle { kind, .. } if kind.is_write() => {
                            let bytes = row.data.to_le_bytes();
                            // The write targets the previous installation. Reads
                            // after a change have no image until execution seals it.
                            if live[start..start + 2] != bytes[..2] {
                                live[start..start + 2].copy_from_slice(&bytes[..2]);
                                installed[start / 2] = None;
                            }
                        }
                        EvidenceKind::Instruction { .. } if !history.lost_continuity() => {
                            if let Some(sealed) = history
                                .images()
                                .iter()
                                .find(|i| i.origin == OverlayOrigin::Execution(row.part.event))
                            {
                                let id = sealed.generation.occurrence.ordinal;
                                installed[start / 2] = Some(id);
                                origin.generation = Some(id);
                                // A granted fetch and its consumption are adjacent,
                                // even across a history pass boundary.
                                if let Some(fetch) = origins.last_mut() {
                                    fetch.generation = Some(id);
                                }
                                // Keep the most recent bounded set of full pins. References
                                // to evicted images remain in the journal as explicit loss.
                                if images.len() == base_images + 96 {
                                    images.remove(base_images);
                                }
                                images.push(image(IRAM, id, &live));
                            }
                        }
                        EvidenceKind::Cycle { .. } | EvidenceKind::Instruction { .. } => {}
                    }
                }
            }
            origins.push(origin);
        }
    }
    Ok(origins)
}

fn generation(store: StoreId) -> u64 {
    if store == IRAM { 1 } else { u64::from(store.0) }
}

fn iram(row: &EvidenceRecord) -> bool {
    matches!(row.backing, EvidenceBacking::Physical(span) if span.store == IRAM)
}
