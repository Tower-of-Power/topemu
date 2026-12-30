// SPDX-License-Identifier: MPL-2.0
//! SH-2 supplement to the frozen graph of a 32X. The code windows and VBR are
//! those of the cut. Vector slots and handlers are read from frozen images,
//! never from a live peek. An observed opcode keeps the revision of its fetch.

use std::collections::BTreeSet;
use std::num::NonZeroU8;

use serde_json::{Value, json};
use top_host_api::{
    DebugError, MdProbeExt, MdSh2Map, MdSh2Window, Probe,
    evidence::{EvidencePlane, ProducerId},
};
use top_probe::{
    analyze::{MappingWindow, Seed, SeedFilter, SeedProvenance},
    md::{Mapped, sh2_roots},
};

use super::Prefix;
use crate::Result;

#[derive(PartialEq)]
pub(super) struct Capture([MdSh2Map; 2]);

pub(super) fn capture(probe: &dyn Probe) -> Result<Option<Capture>> {
    match probe.md_ext().map(MdProbeExt::md_sh2_maps) {
        Some(Ok(maps)) => Ok(Some(Capture(maps))),
        None | Some(Err(DebugError::Unsupported)) => Ok(None),
        Some(Err(error)) => Err(error.into()),
    }
}

/// A board has one retained image of each store at the cut. Its generation
/// counts installations on the CD board and is fixed on the cartridge board.
fn window(prefix: &Prefix, producer: ProducerId, w: &MdSh2Window) -> Option<MappingWindow> {
    let store = w.store;
    let mut images = prefix.images.iter().filter(|image| image.store == store);
    let image = images.next()?;
    let end = u64::from(w.offset) + u64::from(w.len);
    if images.next().is_some()
        || end > image.bytes.len() as u64
        || !prefix.planes.contains(&EvidencePlane { producer, store })
    {
        return None;
    }
    let start = u64::from(w.address);
    Some(MappingWindow {
        producer,
        store,
        generation: image.generation,
        mapping_revision: Some(prefix.mapping),
        logical_start: start,
        logical_end: start + u64::from(w.len),
        physical_start: u64::from(w.offset),
        unit: NonZeroU8::MIN,
    })
}

impl Capture {
    pub(super) fn owns(&self, producer: ProducerId) -> bool {
        self.0.iter().any(|map| map.producer == producer)
    }

    /// Add the windows that no caller window overlaps, seed the selected
    /// roots and report them. A caller window without a revision describes the
    /// cut. One with another revision is history and replaces nothing.
    pub(super) fn prepare(
        &self,
        prefix: &Prefix,
        filter: Option<SeedFilter>,
        windows: &mut Vec<MappingWindow>,
        seeds: &mut Vec<Seed>,
    ) -> Value {
        for w in windows.iter_mut().filter(|w| self.owns(w.producer)) {
            w.mapping_revision.get_or_insert(prefix.mapping);
        }
        let mut cpus = Vec::new();
        let mut roots = Vec::new();
        for map in &self.0 {
            let producer = map.producer;
            let mut group: Vec<_> = windows
                .iter()
                .filter(|w| w.producer == producer && w.mapping_revision == Some(prefix.mapping))
                .copied()
                .collect();
            let given = group.len();
            for w in &map.windows {
                let Some(w) = window(prefix, producer, w) else {
                    continue;
                };
                let overlaps = |other: &MappingWindow| {
                    other.logical_start < w.logical_end && w.logical_start < other.logical_end
                };
                if !group[..given].iter().any(overlaps) {
                    group.push(w);
                }
            }
            windows.extend(&group[given..]);
            let lookup = |pc: u32| {
                let mut hits = group.iter().filter(|w| w.contains_logical(u64::from(pc)));
                let w = hits.next()?;
                if hits.next().is_some() {
                    return None;
                }
                let start = w.logical_to_physical(u64::from(pc))?;
                let span = usize::try_from(start).ok()?..usize::try_from(w.physical_end()?).ok()?;
                let bytes = prefix.image(w.store, w.generation)?.bytes.get(span)?;
                Some((w, start, bytes))
            };
            // Unused vectors commonly share one handler.
            let mut seeded = BTreeSet::new();
            let read = |pc: u32| {
                lookup(pc).map(|(w, offset, bytes)| Mapped {
                    store: w.store,
                    generation: w.generation,
                    offset,
                    bytes,
                })
            };
            for root in sh2_roots(map.vbr, read) {
                let Some((w, offset, _)) = lookup(root.entry) else {
                    continue;
                };
                if filter.is_some_and(|f| !f.matches_point(producer, w.store, w.generation, offset))
                {
                    continue;
                }
                if seeded.insert(root.entry) {
                    seeds.push(Seed {
                        producer,
                        store: w.store,
                        generation: w.generation,
                        offset,
                        logical: w.logical_alias(offset),
                        provenance: SeedProvenance::Board,
                    });
                }
                roots.push(json!({
                    "name": root.name,
                    "slot": root.slot,
                    "site": {
                        "producer": producer.0,
                        "pc": root.entry,
                        "store": w.store.0,
                        "generation": w.generation.to_string(),
                        "offset": offset.to_string(),
                    },
                    "evidence": "static_candidate",
                }));
            }
            cpus.push(json!({"producer": producer.0, "vbr": map.vbr}));
        }
        json!({"cpus": cpus, "roots": roots})
    }

    /// Give each entry point named only by its physical offset a mapping of
    /// the cut. Its cached and cache-through aliases would otherwise make it
    /// ambiguous. Caller windows come first, then cached addresses upwards.
    pub(super) fn qualify(&self, prefix: &Prefix, windows: &[MappingWindow], seeds: &mut [Seed]) {
        for seed in seeds {
            if seed.logical.is_some() || !self.owns(seed.producer) {
                continue;
            }
            let plane = (seed.producer, seed.store, seed.generation);
            seed.logical = windows
                .iter()
                .filter(|w| {
                    w.mapping_revision == Some(prefix.mapping)
                        && (w.producer, w.store, w.generation) == plane
                })
                .find_map(|w| w.logical_alias(seed.offset));
        }
    }
}
