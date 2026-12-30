// SPDX-License-Identifier: MPL-2.0
//! Source units of the Mega Drive family (RE-MD-29): cartridge, sound,
//! Mega-CD, 32X and SVP storage.
//!
//! A unit is either one whole store at the cut or one RAM generation of
//! RE-MD-18. Offsets are physical, never a CPU address, so ROM banks and RAM
//! mirrors stay in one place. Every assembler profile renders these units.
//!
//! 1. An installation holds one observed bus beat. The whole RAM image at the
//!    cut therefore also takes the claims of each installation whose bytes
//!    are still live. Superseded bytes only appear in their own generation.
//! 2. A generation starts with the write that installs it. That write can
//!    only have modified the previous code, so it does not disqualify the
//!    code of the new one. In a whole image it still does.
//! 3. The upload and the checksum loop also touch code bytes. At an executed
//!    byte only the execution counts.
//! 4. A code span joins whole observed instructions at consecutive PCs.
//!    Code without this proof becomes a raw span. The proof covers the 68000,
//!    the Z80 and the SH-2. Code of the SSP1601 has no such decoder. It keeps
//!    its kind and its producer, as long as one CPU ran each byte at one
//!    address.
//! 5. A byte that two CPUs ran, or that one CPU ran at two addresses, stays
//!    raw for every instruction set, also with one CPU selected. The cached
//!    and cache-through views of SDRAM are two addresses. Split and cell
//!    views of Word RAM have no linear mapping, so their code also stays raw.

use std::collections::{BTreeMap, BTreeSet};

use top_host_api::{
    CdlFlags,
    evidence::{LocationScope, OverlayInstallation, ProducerId, ProducerKind, StoreId},
};
use top_probe::{
    analyze::Isa,
    layout::{
        AttachedComment, AttachedLabel, MAX_COMMENTS_PER_SPAN, MAX_LABEL_NAME_BYTES,
        MAX_LABELS_PER_SPAN, MAX_ORIGIN_BYTES, MAX_TOTAL_LABELS, SourceLayout, SpanKind, SpanSpec,
        StoreIdentity,
    },
    md::{self, Board, Processor},
    symbols::{Provenance, QualifiedLabel, QualifiedSymbols},
};
use top_session::{SH_MASTER, SUB_68K};

use super::{
    DATA, EXECUTED, Filter, Prefix, Projection, invalid_filter, placement::Placement,
    select_layout_image,
};
use crate::{
    Result, ToolError,
    layout::{self, ByteClaim, MAX_LABEL_JSON},
    md_annotations::processor,
};

/// Mirrors of a short image can give one byte any number of addresses.
const MAX_WINDOW_LABELS: usize = 64;
/// Imported names of one byte, one for each mapping. The longest names with
/// their origins still fit the label budget of a span.
const MAX_LABELS_PER_BYTE: usize = 32;
/// Vector and window names come on top of the imported ones.
const MAX_USER_LABELS: usize = MAX_TOTAL_LABELS - 1024;

const PROGRAM: &str = "Cartridge program";
/// Mega CD stores, with and without a 32X.
const BIOS: StoreId = StoreId(9);
const PRG: StoreId = StoreId(10);

struct Unit<'a> {
    prefix: &'a Prefix,
    identity: StoreIdentity,
    bytes: &'a [u8],
    base: u64,
    installation: Option<&'a OverlayInstallation>,
    board: Board,
}

pub(super) fn layout<'a>(
    prefix: &'a Prefix,
    projection: &Projection,
    filter: &Filter,
    scope: Option<LocationScope>,
    symbols: &QualifiedSymbols,
) -> Result<(SourceLayout, &'a [u8])> {
    let unit = Unit::select(prefix, filter)?;
    if scope.is_some_and(|window| {
        filter.producer != Some(window.plane().producer)
            || window.plane().store != unit.identity.store
    }) {
        return Err(invalid_filter());
    }
    let bytes = unit.bytes;
    let built = unit.build(projection, filter.producer, scope, symbols)?;
    Ok((built, bytes))
}

impl<'a> Unit<'a> {
    fn select(prefix: &'a Prefix, filter: &Filter) -> Result<Self> {
        let has = |source| prefix.producers.iter().any(|p| p.source == Some(source));
        let board = Board {
            cd: has(SUB_68K),
            mars: has(SH_MASTER),
        };
        let selected = filter
            .store
            .zip(filter.generation)
            .and_then(|key| prefix.overlays.get(&key).map(|image| (key, image)));
        if let Some(((store, generation), image)) = selected {
            let name = prefix
                .stores
                .iter()
                .find(|s| s.id == store)
                .ok_or_else(invalid_filter)?
                .name;
            return Ok(Self {
                prefix,
                identity: StoreIdentity {
                    store,
                    name: name.into(),
                    generation,
                    byte_len: image.span.end - image.span.start,
                },
                bytes: &image.bytes,
                base: image.span.start,
                installation: Some(image),
                board,
            });
        }
        let (store, image) = select_layout_image(prefix, filter)?;
        Ok(Self {
            prefix,
            identity: StoreIdentity {
                store: store.id,
                name: store.name.into(),
                generation: image.generation,
                byte_len: store.byte_len,
            },
            bytes: &image.bytes,
            base: 0,
            installation: None,
            board,
        })
    }

    /// Offset in the unit of a physical byte of its store.
    fn offset(&self, physical: u64) -> Option<u64> {
        physical
            .checked_sub(self.base)
            .filter(|&at| at < self.identity.byte_len)
    }

    fn slice(&self, start: u64, end: u64) -> Result<&'a [u8]> {
        usize::try_from(start)
            .ok()
            .zip(usize::try_from(end).ok())
            .and_then(|(start, end)| self.bytes.get(start..end))
            .ok_or_else(invalid_filter)
    }

    /// Is this byte of an installation still the one in the whole image?
    fn survives(&self, generation: u64, physical: u64) -> bool {
        let Some(piece) = self
            .prefix
            .overlays
            .get(&(self.identity.store, generation))
            .filter(|_| self.installation.is_none())
        else {
            return false;
        };
        let live = piece
            .active
            .iter()
            .any(|span| (span.start..span.end).contains(&physical));
        let byte = |bytes: &[u8], at: u64| bytes.get(usize::try_from(at).ok()?).copied();
        live && physical
            .checked_sub(piece.span.start)
            .and_then(|at| byte(&piece.bytes, at))
            .is_some_and(|value| byte(self.bytes, physical) == Some(value))
    }

    fn claims(&self, projection: &Projection) -> Vec<ByteClaim> {
        projection
            .claims
            .iter()
            .filter(|(at, ..)| at.store == self.identity.store)
            .filter_map(|&(at, flags, ..)| {
                let start = self.offset(at.start)?;
                let own = at.generation == self.identity.generation;
                if !own && !self.survives(at.generation, at.start) {
                    return None;
                }
                let flags = if own && self.installation.is_none() {
                    flags
                } else {
                    flags & EXECUTED.union(DATA)
                };
                Some(ByteClaim {
                    producer: at.producer,
                    start,
                    logical: at.logical,
                    flags,
                })
            })
            .collect()
    }

    fn build(
        self,
        projection: &Projection,
        selected: Option<ProducerId>,
        scope: Option<LocationScope>,
        symbols: &QualifiedSymbols,
    ) -> Result<SourceLayout> {
        let claims = self.claims(projection);
        let mut placement = Placement::default();
        for &claim in &claims {
            // Before the CPU filter, which must not hide a competing PC.
            placement.record(ByteClaim {
                flags: claim.flags & EXECUTED.union(CdlFlags::MODIFIED_CODE),
                ..claim
            });
        }
        self.generated(&claims, &mut placement.labels);
        let omitted = self.imported(&claims, scope, symbols, &mut placement.labels);

        let included = |claim: &&ByteClaim| selected.is_none_or(|id| id == claim.producer);
        let code: BTreeSet<_> = claims
            .iter()
            .filter(included)
            .filter(|claim| claim.flags.intersects(EXECUTED))
            .map(|claim| claim.start)
            .collect();
        let partition = layout::partition(
            self.identity.byte_len,
            claims
                .iter()
                .filter(included)
                .filter(|claim| claim.flags.intersects(EXECUTED) || !code.contains(&claim.start))
                .map(|&claim| Ok(claim)),
        )?;
        let mut spans = placement.split(partition);
        let labels = core::mem::take(&mut placement.labels);
        layout::attach_labels(&mut spans, labels.into_iter().collect(), |at| {
            placement.pc(at)
        })?;
        for span in &mut spans {
            self.classify(&placement, span)?;
        }
        if let Some(first) = spans.first_mut().filter(|_| omitted != 0) {
            first.comments.push(AttachedComment {
                offset: first.start,
                text: format!("{omitted} symbols omitted (limit or invalid name)"),
                provenance: Provenance::Inferred,
            });
        }
        let digest = self.installation.and_then(|image| image.generation.digest);
        let built = SourceLayout::new(self.identity, self.bytes, coalesce(spans))
            .map_err(|error| ToolError(error.to_string()))?;
        if digest.is_some_and(|digest| digest.0 != built.digests().sha256) {
            return Err(ToolError::new("RAM installation digest mismatch."));
        }
        Ok(built)
    }

    fn processor(&self, id: ProducerId) -> Option<Processor> {
        let producer = self.prefix.producers.iter().find(|p| p.id == id)?;
        processor(producer.source?).ok()
    }

    fn generated(&self, claims: &[ByteClaim], labels: &mut BTreeSet<AttachedLabel>) {
        if self.installation.is_some() {
            let tag: String = self
                .identity
                .name
                .chars()
                .map(|ch| match ch {
                    'a'..='z' | 'A'..='Z' | '0'..='9' => ch.to_ascii_uppercase(),
                    _ => '_',
                })
                .collect();
            let name = format!("{tag}_G{}_{:06X}", self.identity.generation, self.base);
            labels.insert(label(0, name, Provenance::Observed, None));
        }
        for (id, offset, pc) in windows(claims) {
            if let Some(cpu) = self.processor(id) {
                let name = format!("{}_PC_{pc:06X}", tag(cpu));
                labels.insert(label(offset, name, Provenance::Observed, Some((id, pc))));
            }
        }
        if let Some((id, cpu)) = self.vectors() {
            let executed: BTreeSet<_> = claims
                .iter()
                .filter(|claim| claim.start < 0x100 && claim.flags.intersects(EXECUTED))
                .map(|claim| claim.start)
                .collect();
            for at in (0..0x100u32).step_by(4) {
                if u64::from(at) + 4 > self.identity.byte_len {
                    break;
                }
                // Unused vectors can hold code. A vector name there would
                // be wrong, and would also cut an instruction in two.
                let bytes = u64::from(at)..u64::from(at) + 4;
                if executed.range(bytes).next().is_some() {
                    continue;
                }
                if let Some(name) = self.board.name(cpu, at) {
                    let place = Some((id, at.into()));
                    labels.insert(label(at.into(), name, Provenance::Inferred, place));
                }
            }
        }
    }

    /// The 68000 that finds its vector table at the start of this store.
    fn vectors(&self) -> Option<(ProducerId, Processor)> {
        let cartridge = self.prefix.stores.iter().any(|s| s.name == PROGRAM);
        let cpu = if self.installation.is_some() {
            return None;
        } else if self.identity.name == PROGRAM
            || (self.board.cd && !cartridge && self.identity.store == BIOS)
        {
            Processor::Main
        } else if self.board.cd && self.identity.store == PRG {
            Processor::Sub
        } else {
            return None;
        };
        self.prefix
            .producers
            .iter()
            .find(|p| self.processor(p.id) == Some(cpu))
            .map(|p| (p.id, cpu))
    }

    /// Imported names of this storage. A name must agree with the PCs its CPU
    /// ran there. In a whole image it can also name a byte that never ran.
    /// A generation has no such names, because it can predate the import.
    fn imported(
        &self,
        claims: &[ByteClaim],
        scope: Option<LocationScope>,
        symbols: &QualifiedSymbols,
        labels: &mut BTreeSet<AttachedLabel>,
    ) -> usize {
        let mut observed = BTreeMap::<_, BTreeSet<u64>>::new();
        // The address of a data access says nothing about where code ran.
        for claim in claims.iter().filter(|c| c.flags.intersects(EXECUTED)) {
            let pcs = observed.entry((claim.producer, claim.start)).or_default();
            if let Some((_, pc, 0)) = claim.logical {
                pcs.insert(pc);
            }
        }
        let mut used = BTreeMap::<u64, usize>::new();
        let (mut total, mut omitted) = (0, 0);
        for (at, symbol) in symbols.display_labels() {
            let window = at.scope();
            let plane = window.plane();
            if plane.store != self.identity.store || scope.is_some_and(|s| s != window) {
                continue;
            }
            let Some(offset) = self.offset(at.physical_offset()) else {
                continue;
            };
            let agrees = observed
                .get(&(plane.producer, offset))
                .map_or(self.installation.is_none(), |pcs| {
                    pcs.contains(&at.logical())
                });
            if !agrees {
                continue;
            }
            let count = used.entry(offset).or_default();
            if !printable(symbol) || *count == MAX_LABELS_PER_BYTE || total == MAX_USER_LABELS {
                omitted += 1;
                continue;
            }
            *count += 1;
            total += 1;
            labels.insert(AttachedLabel {
                offset,
                name: symbol.name.to_string(),
                provenance: symbol.provenance,
                producer: Some(plane.producer),
                logical_address: Some(at.logical()),
                origin: Some(symbol.origin.to_string()),
            });
        }
        omitted
    }

    fn classify(&self, placement: &Placement, span: &mut SpanSpec) -> Result<()> {
        if span.kind != SpanKind::Code {
            return Ok(());
        }
        let producer = span
            .producer
            .filter(|_| !placement.conflicts(span))
            .and_then(|id| self.prefix.producers.iter().find(|p| p.id == id));
        let Some(producer) = producer else {
            span.kind = SpanKind::RawFallback;
            span.logical_start = None;
            return Ok(());
        };
        let ProducerKind::Cpu { isa } = producer.kind else {
            return Ok(());
        };
        let Some(isa) = Isa::from_name(isa) else {
            return Ok(());
        };
        let bytes = self.slice(span.start, span.end)?;
        let Some(pc) = placement.instruction(span, isa, bytes) else {
            span.kind = SpanKind::RawFallback;
            span.logical_start = None;
            return Ok(());
        };
        span.logical_start = Some(pc.into());
        let Some(cpu) = self.processor(producer.id) else {
            return Ok(());
        };
        let mut seen = BTreeSet::new();
        for (address, width) in md::operands(cpu, pc, bytes) {
            if let Some(name) = self.board.access_name(cpu, address, width) {
                let text = format!("{name} (${address:X})");
                if seen.insert(text.clone()) {
                    span.comments.push(AttachedComment {
                        offset: span.start,
                        text,
                        provenance: Provenance::Inferred,
                    });
                }
            }
        }
        Ok(())
    }
}

/// The first instruction seen through each mapping, with its offset and PC.
fn windows(claims: &[ByteClaim]) -> Vec<(ProducerId, u64, u64)> {
    let mut windows = BTreeMap::new();
    for claim in claims {
        if let (true, Some((mapping, pc, 0))) =
            (claim.flags.intersects(CdlFlags::CODE), claim.logical)
        {
            let first = windows
                .entry((claim.producer, mapping))
                .or_insert((claim.start, pc));
            *first = (*first).min((claim.start, pc));
        }
    }
    windows
        .into_iter()
        .take(MAX_WINDOW_LABELS)
        .map(|((id, _), (offset, pc))| (id, offset, pc))
        .collect()
}

const fn tag(cpu: Processor) -> &'static str {
    match cpu {
        Processor::Main => "MAIN",
        Processor::Sound => "SOUND",
        Processor::Sub => "SUB",
        Processor::Master => "MASTER",
        Processor::Slave => "SLAVE",
        Processor::Svp => "SVP",
    }
}

fn label(
    offset: u64,
    name: String,
    provenance: Provenance,
    place: Option<(ProducerId, u64)>,
) -> AttachedLabel {
    AttachedLabel {
        offset,
        name,
        provenance,
        producer: place.map(|(id, _)| id),
        logical_address: place.map(|(_, pc)| pc),
        origin: None,
    }
}

fn printable(symbol: &QualifiedLabel) -> bool {
    [
        (&symbol.name, MAX_LABEL_NAME_BYTES),
        (&symbol.origin, MAX_ORIGIN_BYTES),
    ]
    .iter()
    .all(|(text, max)| (1..=*max).contains(&text.len()) && !text.chars().any(char::is_control))
}

/// Join the instructions of a run again, within the limits of one span.
fn coalesce(spans: Vec<SpanSpec>) -> Vec<SpanSpec> {
    let mut joined: Vec<SpanSpec> = Vec::new();
    let mut size = 0;
    let mut json = String::new();
    for mut span in spans {
        json.clear();
        for label in &span.labels {
            label.write_json(&mut json);
            json.push(',');
        }
        match joined.last_mut() {
            Some(last) if continues(last, &span) && size + json.len() <= MAX_LABEL_JSON => {
                last.end = span.end;
                last.labels.append(&mut span.labels);
                last.comments.append(&mut span.comments);
                size += json.len();
            }
            _ => {
                size = json.len();
                joined.push(span);
            }
        }
    }
    joined
}

fn continues(last: &SpanSpec, next: &SpanSpec) -> bool {
    let follows = next.logical_start.is_none_or(|pc| {
        last.logical_start
            .is_some_and(|start| start + (last.end - last.start) == pc)
    });
    follows
        && last.end == next.start
        && last.kind == next.kind
        && last.data_type == next.data_type
        && last.provenance == next.provenance
        && last.producer == next.producer
        && last.labels.len() + next.labels.len() <= MAX_LABELS_PER_SPAN
        && last.comments.len() + next.comments.len() <= MAX_COMMENTS_PER_SPAN
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(start: u64, end: u64, pc: Option<u64>) -> SpanSpec {
        let mut span = SpanSpec::new(start, end, SpanKind::Code, Provenance::Observed);
        span.producer = Some(ProducerId(1));
        span.logical_start = pc;
        span
    }

    #[test]
    fn mirrors_of_a_short_image_cannot_exhaust_the_labels() {
        let claim = |mapping: u64, start: u64| ByteClaim {
            producer: ProducerId(1),
            start,
            logical: Some((mapping, 2 * mapping + start, 0)),
            flags: CdlFlags::CODE,
        };
        let mut claims: Vec<_> = (0..1000).map(|mapping| claim(mapping, 0)).collect();
        let found = windows(&claims);
        assert_eq!(found.len(), MAX_WINDOW_LABELS);
        assert_eq!(found[1], (ProducerId(1), 0, 2));
        // Only the first instruction of a mapping has a label.
        claims.truncate(1);
        claims.push(claim(0, 4));
        assert_eq!(windows(&claims), [(ProducerId(1), 0, 0)]);
    }

    #[test]
    fn only_consecutive_instructions_join() {
        let mut other = code(10, 12, Some(0x20a));
        other.producer = Some(ProducerId(2));
        let spans = coalesce(vec![
            code(0, 2, Some(0x200)),
            code(2, 6, Some(0x202)),
            code(6, 8, Some(0x80_0000)),
            code(8, 10, None),
            other,
        ]);
        let ranges: Vec<_> = spans.iter().map(|s| (s.start, s.end)).collect();
        assert_eq!(ranges, [(0, 6), (6, 10), (10, 12)]);
    }

    #[test]
    fn joined_spans_respect_the_label_and_comment_limits() {
        let spans: Vec<_> = (0..600)
            .map(|i| {
                let mut span = code(2 * i, 2 * i + 2, Some(2 * i));
                let name = format!("Label{i}");
                span.labels.push(label(2 * i, name, Provenance::User, None));
                span
            })
            .collect();
        let sizes: Vec<_> = coalesce(spans).iter().map(|s| s.labels.len()).collect();
        assert_eq!(sizes, [256, 256, 88]);
        let spans: Vec<_> = (0..100)
            .map(|i| {
                let mut span = code(2 * i, 2 * i + 2, Some(2 * i));
                span.comments.push(AttachedComment {
                    offset: 2 * i,
                    text: "VDP".into(),
                    provenance: Provenance::Inferred,
                });
                span
            })
            .collect();
        let sizes: Vec<_> = coalesce(spans).iter().map(|s| s.comments.len()).collect();
        assert_eq!(sizes, [64, 36]);
    }
}
