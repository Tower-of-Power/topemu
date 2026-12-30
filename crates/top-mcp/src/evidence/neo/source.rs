// SPDX-License-Identifier: MPL-2.0
//! Physical reassembly units. Cartridge pins already contain normalized P
//! (big-endian after the loader's word swap) and M1 bytes. A CD installation
//! is one contiguous unit, even if only part of it survives at the cut.
//! Never change the origin to a CPU address or concatenate logical mirrors.

use std::collections::{BTreeMap, BTreeSet};

use top_host_api::{
    CdlFlags,
    evidence::{ProducerId, StoreId},
};
use top_probe::{
    layout::{AttachedComment, AttachedLabel, SourceLayout, SpanKind, SpanSpec, StoreIdentity},
    listing::{self, Cpu},
    neogeo::{self, Bases, Board},
    symbols::Provenance,
};

use super::{Capture, MAIN, SOUND};
use crate::{
    Result, ToolError,
    evidence::{
        EXECUTED, Filter, Prefix, Projection, complete_layout, invalid_filter, select_layout_image,
    },
    layout::{self, ByteClaim},
};

struct Unit<'a> {
    identity: StoreIdentity,
    bytes: &'a [u8],
    base: u64,
    producer: ProducerId,
    tag: &'static str,
    labels: &'a [(u64, String)],
}

impl Capture {
    pub(in crate::evidence) fn layout<'a>(
        &self,
        prefix: &'a Prefix,
        projection: &Projection,
        filter: &Filter,
    ) -> Result<(SourceLayout, &'a [u8])> {
        let unit = if self.board == Board::Cd {
            if !prefix
                .overlays
                .keys()
                .any(|&(store, _)| filter.store.is_none_or(|id| id == store))
            {
                return complete_layout(prefix, projection, filter, None);
            }
            Unit::overlay(prefix, filter)?
        } else {
            let (store, image) = select_layout_image(prefix, filter)?;
            // Each slot owns 16 stores, starting at $100 (neogeo/evidence.rs).
            let (producer, tag) = match store.id.0.checked_sub(0x100).map(|n| n & 15) {
                Some(0) => (MAIN, "P"),
                Some(1) => (SOUND, "M1"),
                _ => return complete_layout(prefix, projection, filter, None),
            };
            let identity = StoreIdentity {
                store: store.id,
                name: store.name.into(),
                generation: image.generation,
                byte_len: store.byte_len,
            };
            Unit {
                identity,
                bytes: &image.bytes,
                base: 0,
                producer,
                tag,
                labels: &image.labels,
            }
        };
        let bytes = unit.bytes;
        let built = unit.build(self, prefix, projection, filter.producer)?;
        Ok((built, bytes))
    }
}

impl<'a> Unit<'a> {
    fn overlay(prefix: &'a Prefix, filter: &Filter) -> Result<Self> {
        let key = filter.store.zip(filter.generation).ok_or_else(|| {
            ToolError::new("Select a single NGCD RAM installation by store and generation.")
        })?;
        let image = prefix.overlays.get(&key).ok_or_else(invalid_filter)?;
        let scope = image.scope.ok_or_else(|| {
            ToolError::new("Only Program RAM and Z80 RAM have executable NGCD layouts.")
        })?;
        let producer = scope.plane().producer;
        let tag = match (key.0, producer) {
            (StoreId(2), MAIN) => "PRG",
            (StoreId(8), SOUND) => "Z80RAM",
            _ => return Err(invalid_filter()),
        };
        let base = image.span.start;
        if filter.producer.is_some_and(|id| id != producer)
            || scope.plane().store != key.0
            || scope.occurrence() != image.generation.occurrence
            || scope.unit().get() != 1
            || scope.physical_start() != base
            || scope.logical() != (base..image.span.end)
        {
            return Err(invalid_filter());
        }
        let store = prefix
            .stores
            .iter()
            .find(|s| s.id == key.0)
            .ok_or_else(invalid_filter)?;
        let identity = StoreIdentity {
            store: key.0,
            name: store.name.into(),
            generation: key.1,
            byte_len: image.span.end - base,
        };
        Ok(Self {
            identity,
            bytes: &image.bytes,
            base,
            producer,
            tag,
            labels: &[],
        })
    }
}

#[derive(Default)]
struct Placement {
    cuts: BTreeSet<u64>,
    labels: BTreeSet<AttachedLabel>,
    // Repeated fetch revisions at the same PC agree. Overlapping opcodes,
    // aliases and writes to previously executed bytes cannot prove code.
    executed: BTreeMap<u64, Option<(u64, bool)>>,
}

impl Placement {
    fn record(&mut self, claim: ByteClaim) {
        let opcode = claim.flags.intersects(CdlFlags::CODE);
        if opcode {
            self.cuts.insert(claim.start);
        }
        if claim
            .flags
            .intersects(CdlFlags::MODIFIED_CODE | CdlFlags::DATA_READ)
            || claim.flags.contains(EXECUTED)
        {
            self.executed.insert(claim.start, None);
        } else if claim.flags.intersects(EXECUTED) {
            let next = claim
                .logical
                .and_then(|(_, pc, lane)| (lane == 0).then_some((pc, opcode)));
            let prior = self.executed.entry(claim.start).or_insert(next);
            if *prior != next {
                *prior = None;
            }
        }
    }

    fn instruction(&self, span: &SpanSpec, cpu: Cpu, bytes: &[u8]) -> Option<u32> {
        let &(pc, true) = self.executed.get(&span.start)?.as_ref()? else {
            return None;
        };
        let pc = u32::try_from(pc).ok()?;
        if span.producer.is_none()
            || bytes.len() > 16
            || (cpu == Cpu::M68k && pc & 1 != 0)
            || listing::decode(cpu, pc, bytes)?.bytes.len() != bytes.len()
        {
            return None;
        }
        for at in span.start + 1..span.end {
            let logical = u64::from(pc) + (at - span.start);
            if self.executed.get(&at) != Some(&Some((logical, false))) {
                return None;
            }
        }
        Some(pc)
    }

    fn split(&self, spans: Vec<SpanSpec>) -> Vec<SpanSpec> {
        let mut result = Vec::new();
        for mut span in spans {
            for &cut in self.cuts.range(span.start + 1..span.end) {
                let mut left = span.clone();
                left.end = cut;
                result.push(left);
                span.start = cut;
                span.logical_start = None;
            }
            result.push(span);
        }
        result
    }
}

impl Unit<'_> {
    fn label(&self, offset: u64, pc: u64, name: String, provenance: Provenance) -> AttachedLabel {
        AttachedLabel {
            offset,
            name,
            provenance,
            producer: Some(self.producer),
            logical_address: Some(pc),
            origin: None,
        }
    }

    // Give board entry points the same names as frozen analysis without
    // using a candidate as evidence of execution.
    fn roots(&self, capture: &Capture, prefix: &Prefix, placement: &mut Placement) -> Result<()> {
        let cpu = super::cpu(self.producer).ok_or_else(invalid_filter)?;
        let lookup = |pc| capture.lookup(prefix, self.producer, pc);
        for root in neogeo::analysis::roots(capture.board, cpu, |pc| {
            lookup(pc).map(|(_, _, bytes)| bytes)
        }) {
            let Some((window, offset, _)) = lookup(root.pc) else {
                continue;
            };
            if window.store == self.identity.store && window.generation == self.identity.generation
            {
                placement.labels.insert(self.label(
                    offset,
                    u64::from(root.pc),
                    root.name.into(),
                    Provenance::Inferred,
                ));
            }
        }
        Ok(())
    }

    fn windows(&self, capture: &Capture, placement: &mut Placement) {
        let tag = self.tag;
        let generation = self.identity.generation;
        if capture.board == Board::Cd {
            placement.labels.insert(self.label(
                0,
                self.base,
                format!("{tag}_G{generation}_{:06X}", self.base),
                Provenance::Observed,
            ));
            return;
        }
        for mapping in &capture.cartridge {
            let scope = mapping.scope;
            if scope.plane().store != self.identity.store
                || scope.occurrence().ordinal != generation
            {
                continue;
            }
            let start = scope.physical_start();
            let logical = scope.logical();
            placement
                .cuts
                .extend([start, start + logical.end - logical.start]);
            let window = mapping
                .bank
                .map_or_else(|| "FIXED".into(), |bank| format!("BANK_{bank:X}"));
            let name = format!("{tag}_{window}_{:06X}", logical.start);
            placement
                .labels
                .insert(self.label(start, logical.start, name, Provenance::Observed));
        }
    }

    fn spans(
        &self,
        board: Board,
        placement: &Placement,
        partition: Vec<SpanSpec>,
    ) -> Result<Vec<SpanSpec>> {
        let mut spans = placement.split(partition);
        let cpu = super::cpu(self.producer).ok_or_else(invalid_filter)?;
        for span in &mut spans {
            if board == Board::Cd {
                span.logical_start = Some(self.base + span.start);
            }
            if span.kind == SpanKind::Code {
                let start = usize::try_from(span.start).map_err(|_| invalid_filter())?;
                let end = usize::try_from(span.end).map_err(|_| invalid_filter())?;
                let bytes = self.bytes.get(start..end).ok_or_else(invalid_filter)?;
                if let Some(pc) = placement.instruction(span, cpu, bytes) {
                    span.logical_start = Some(u64::from(pc));
                    annotate(board, cpu, pc, bytes, span);
                } else {
                    span.kind = SpanKind::RawFallback;
                }
            }
        }
        Ok(spans)
    }

    fn build(
        self,
        capture: &Capture,
        prefix: &Prefix,
        projection: &Projection,
        selected: Option<ProducerId>,
    ) -> Result<SourceLayout> {
        let mut placement = Placement::default();
        self.windows(capture, &mut placement);
        self.roots(capture, prefix, &mut placement)?;
        let store = self.identity.store;
        let generation = self.identity.generation;
        let claims = projection
            .claims
            .iter()
            .filter(|(at, ..)| at.store == store && at.generation == generation)
            .filter_map(|&(at, flags, ..)| {
                let Some(start) = at.start.checked_sub(self.base) else {
                    return Some(Err(invalid_filter()));
                };
                let claim = ByteClaim {
                    producer: at.producer,
                    start,
                    logical: at.logical,
                    flags,
                };
                // A CPU filter must not hide a modifying write from DMA.
                placement.record(claim);
                selected
                    .is_none_or(|id| claim.producer == id)
                    .then_some(Ok(claim))
            });
        let partition = layout::partition(self.identity.byte_len, claims)?;
        let mut spans = self.spans(capture.board, &placement, partition)?;
        let key = |offset| (store, generation, offset);
        for (&(_, _, offset), (pc, name)) in prefix
            .qualified
            .range(key(self.base)..key(self.base + self.identity.byte_len))
        {
            placement.labels.insert(self.label(
                offset - self.base,
                *pc,
                name.clone(),
                Provenance::User,
            ));
        }
        placement.labels.extend(
            layout::flat_labels(self.labels)
                .filter(|label| !prefix.qualified.contains_key(&key(label.offset))),
        );
        layout::attach_labels(
            &mut spans,
            placement.labels.into_iter().collect(),
            |offset| (capture.board == Board::Cd).then_some(self.base + offset),
        )?;
        let layout = SourceLayout::new(self.identity, self.bytes, spans)
            .map_err(|error| ToolError(error.to_string()))?;
        if prefix
            .overlays
            .get(&(store, generation))
            .and_then(|image| image.generation.digest)
            .is_some_and(|digest| digest.0 != layout.digests().sha256)
        {
            return Err(ToolError::new("NGCD installation digest mismatch."));
        }
        Ok(layout)
    }
}

fn annotate(board: Board, cpu: Cpu, pc: u32, bytes: &[u8], span: &mut SpanSpec) {
    for reference in neogeo::references(board, cpu, Some(pc), bytes, Bases::default()) {
        if let Some(name) = reference.builtin {
            span.comments.push(AttachedComment {
                offset: span.start,
                text: format!("{name} (${:X})", reference.address),
                provenance: Provenance::Inferred,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_probe::vasm::{Dialect, Source};

    #[test]
    fn only_a_complete_unambiguous_instruction_can_become_a_mnemonic() {
        let bytes = [0x4e, 0x75].repeat(5);
        let unit = Unit {
            identity: StoreIdentity {
                store: StoreId(256),
                name: "Program ROM".into(),
                generation: 1,
                byte_len: 10,
            },
            bytes: &bytes,
            base: 0,
            producer: MAIN,
            tag: "P",
            labels: &[],
        };
        let mut placement = Placement::default();
        for start in 0..10 {
            placement.record(ByteClaim {
                producer: MAIN,
                start,
                logical: Some((1, 0x20_0000 + start, 0)),
                flags: if start & 1 == 0 {
                    CdlFlags::CODE
                } else {
                    CdlFlags::OPERAND
                },
            });
        }
        // Split one encoding at a window edge. The next three have an
        // alias, a modified operand and a competing opcode, respectively.
        placement.cuts.insert(3);
        for (start, flags) in [
            (4, CdlFlags::CODE),
            (7, CdlFlags::MODIFIED_CODE),
            (9, CdlFlags::CODE),
        ] {
            placement.record(ByteClaim {
                producer: MAIN,
                start,
                logical: Some((2, start, 0)),
                flags,
            });
        }
        let mut code = SpanSpec::new(0, 10, SpanKind::Code, Provenance::Observed);
        code.producer = Some(MAIN);
        let spans = unit.spans(Board::Aes, &placement, vec![code]).unwrap();
        let layout = SourceLayout::new(unit.identity, &bytes, spans).unwrap();
        let source = Source::new(&layout, &bytes, Dialect::M68kMot).unwrap();
        let text: String = source.rows_from(0).map(|row| row.source).collect();
        assert_eq!(
            text,
            "    org 0\n    rts\n    dc.b $4E\n    dc.b $75\n    dc.b $4E,$75\n    dc.b $4E,$75\n    dc.b $4E\n    dc.b $75\n"
        );
    }
}
