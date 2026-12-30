// SPDX-License-Identifier: MPL-2.0
//! Opt-in physical RAM history (ADR-0086 §§2–5). The pass is an append-only
//! journal. Only retention changes pages, allocates IDs, hashes or evicts.
//! A sealed extent pins an immutable reference to each covered page. The
//! first later edit copies only that page, even for an overlapping load.
//! No lookup has a path back to the machine.

use super::{evidence::SparseCdl, writers::committed_write};
use alloc::{borrow::Cow, sync::Arc, vec::Vec};
use sha2::{Digest, Sha256};
use top_core::Rewind;
use top_host_api::{
    DebugError,
    evidence::{
        ContentDigest, ContinuitySegment, EvidenceBacking, EvidenceKey, EvidenceKind,
        EvidencePlane, EvidenceRecord, EvidenceView, ImageGeneration, MAX_BYTES, MAX_STORES,
        MAX_VIEW_BYTES, OccurrenceId, PhysicalSpan, ProducerDescriptor, StoreDescriptor, StoreId,
    },
};

const PAGE: usize = 256;
const LIVE: usize = 96;
const FROZEN: usize = 128;
const IMAGES: usize = 96;
const RANGES: usize = 256;
const CHANGES: usize = 256;
const LOAD_BYTES: usize = LIVE * PAGE;

type Bytes = Arc<[u8; PAGE]>;

/// Load evidence may not identify a source. Execution alone proves no transfer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OverlayOrigin {
    Load(Option<EvidenceKey>),
    Execution(EvidenceKey),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OverlayImage {
    pub generation: ImageGeneration,
    pub origin: OverlayOrigin,
}

/// A surviving piece of a sealed installation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OverlayRange {
    pub span: PhysicalSpan,
    pub occurrence: OccurrenceId,
}

/// Physical bytes in increasing address order. None is an explicit hole,
/// including for an evicted occurrence. Never fill it from a newer image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OverlayExtent<'a> {
    pub span: PhysicalSpan,
    pub bytes: Option<&'a [u8]>,
}

struct LivePage {
    key: (StoreId, u64),
    bytes: Bytes,
    known: [u64; PAGE / 64],
}

struct FrozenPage {
    occurrence: OccurrenceId,
    span: PhysicalSpan,
    bytes: Option<Bytes>,
}

#[derive(Clone, Copy)]
enum Change {
    Store(PhysicalSpan, [u8; 4]),
    Execute(PhysicalSpan, [u8; 4], EvidenceKey),
    Load(Option<EvidenceKey>, usize),
}

#[derive(Clone, Copy)]
struct StagedExtent {
    span: PhysicalSpan,
    source: Option<usize>,
}

/// Construct with [`SparseCdl::overlays`]. Keep only one per composition.
/// Static dictionaries stay borrowed. A dictionary sized from a mounted
/// image is copied on attach so history can outlive the sparse log.
pub struct OverlayHistory<'a> {
    producers: &'a [ProducerDescriptor],
    stores: Cow<'a, [StoreDescriptor]>,
    planes: Cow<'a, [EvidencePlane]>,
    writable: Cow<'a, [StoreId]>,
    segment: ContinuitySegment,
    ordinal: u64,
    lost: bool,
    evicted: u64,
    live: Vec<LivePage>,
    ranges: Vec<OverlayRange>,
    images: Vec<OverlayImage>,
    frozen: Vec<FrozenPage>,
}

/// Stage one call in semantic application order. Dropping the pass discards
/// everything. Include its mark in the composition's observer at S and T.
pub struct OverlayPass<'h, 'a> {
    history: &'h mut OverlayHistory<'a>,
    changes: Vec<Change>,
    extents: Vec<StagedExtent>,
    bytes: Vec<u8>,
    gap: bool,
}

impl Rewind for OverlayPass<'_, '_> {
    type Mark = (usize, usize, usize, bool);

    fn mark(&mut self) -> Self::Mark {
        (
            self.changes.len(),
            self.extents.len(),
            self.bytes.len(),
            self.gap,
        )
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.changes.truncate(mark.0);
        self.extents.truncate(mark.1);
        self.bytes.truncate(mark.2);
        self.gap = mark.3;
    }
}

const _: () = assert!(
    MAX_VIEW_BYTES + SparseCdl::MAX_PAYLOAD_BYTES + OverlayHistory::MAX_PAYLOAD_BYTES <= MAX_BYTES
);

impl<'a> OverlayHistory<'a> {
    pub(crate) const MAX_IMAGES: usize = IMAGES;
    pub(crate) const MAX_RANGES: usize = RANGES;

    /// Worst case including both Arc counters, every reference charged as a
    /// separate allocation, pass storage, two rollback marks and hash state.
    pub const MAX_PAYLOAD_BYTES: usize = size_of::<Self>()
        + MAX_STORES * (size_of::<StoreDescriptor>() + size_of::<StoreId>())
        + top_host_api::evidence::MAX_PLANES * size_of::<EvidencePlane>()
        + LIVE * size_of::<LivePage>()
        + FROZEN * size_of::<FrozenPage>()
        + (LIVE + FROZEN) * (PAGE + 2 * size_of::<usize>())
        + IMAGES * size_of::<OverlayImage>()
        + RANGES * size_of::<OverlayRange>()
        + size_of::<OverlayPass<'_, '_>>()
        + 2 * size_of::<<OverlayPass<'_, '_> as Rewind>::Mark>()
        + CHANGES * (size_of::<Change>() + size_of::<StagedExtent>())
        + LOAD_BYTES
        + size_of::<Sha256>()
        + size_of::<[bool; IMAGES]>()
        + size_of::<[PhysicalSpan; 4]>();

    pub(super) fn new(
        segment: ContinuitySegment,
        producers: &'a [ProducerDescriptor],
        stores: Cow<'a, [StoreDescriptor]>,
        planes: Cow<'a, [EvidencePlane]>,
        writable: Cow<'a, [StoreId]>,
    ) -> Self {
        Self {
            producers,
            stores,
            planes,
            writable,
            segment,
            ordinal: 0,
            lost: false,
            evicted: 0,
            live: Vec::with_capacity(LIVE),
            ranges: Vec::with_capacity(RANGES),
            images: Vec::with_capacity(IMAGES),
            frozen: Vec::with_capacity(FROZEN),
        }
    }

    // The transfer recorder may restart during uninterrupted observation.
    // Keep ordinals monotonic and leave old bindings and frozen bytes intact.
    pub(crate) fn advance_segment(&mut self, segment: ContinuitySegment) -> Result<(), DebugError> {
        if segment <= self.segment {
            return Err(DebugError::InvalidTarget);
        }
        self.segment = segment;
        Ok(())
    }

    // A one-number interchange selector must remain unambiguous across
    // segments in the same workspace. Never lower the allocation floor.
    pub(crate) fn advance_ordinal(&mut self, past: u64) {
        self.ordinal = self.ordinal.max(past);
    }

    /// Start a new user timeline, including after an observation gap.
    ///
    /// # Errors
    /// The workspace must issue strictly increasing segments.
    pub fn reset(&mut self, segment: ContinuitySegment) -> Result<(), DebugError> {
        self.advance_segment(segment)?;
        self.ordinal = 0;
        self.evicted = 0;
        self.lost = false;
        self.live.clear();
        self.ranges.clear();
        self.images.clear();
        self.frozen.clear();
        Ok(())
    }

    /// # Errors
    /// A broken segment cannot accept further evidence before reset.
    pub fn begin(&mut self) -> Result<OverlayPass<'_, 'a>, DebugError> {
        if self.lost {
            return Err(DebugError::Unavailable);
        }
        Ok(OverlayPass {
            history: self,
            changes: Vec::with_capacity(CHANGES),
            extents: Vec::with_capacity(CHANGES),
            bytes: Vec::with_capacity(LOAD_BYTES),
            gap: false,
        })
    }

    /// Only known, sealed bytes. Dirty and unobserved holes are unqualified.
    #[must_use]
    pub fn ranges(&self) -> &[OverlayRange] {
        &self.ranges
    }

    #[must_use]
    pub fn images(&self) -> &[OverlayImage] {
        &self.images
    }

    #[must_use]
    pub const fn evicted(&self) -> u64 {
        self.evicted
    }

    /// True if an update could not be represented. Historical reads remain
    /// valid, but every current binding was invalidated.
    #[must_use]
    pub const fn lost_continuity(&self) -> bool {
        self.lost
    }

    /// Enumerate the original image, including superseded and unknown pieces.
    pub fn extents(&self, id: OccurrenceId) -> impl Iterator<Item = OverlayExtent<'_>> {
        self.frozen
            .iter()
            .filter(move |p| p.occurrence == id)
            .map(|p| OverlayExtent {
                span: p.span,
                bytes: p.bytes.as_ref().map(|bytes| &bytes[lanes(p.span)]),
            })
    }

    /// Cover the entire request, yielding explicit missing ranges between
    /// pieces and for unknown, evicted or previous-segment occurrences.
    ///
    /// # Errors
    /// Reject empty or out-of-store requests and non-RAM targets.
    pub fn read(
        &self,
        id: OccurrenceId,
        span: PhysicalSpan,
    ) -> Result<impl Iterator<Item = OverlayExtent<'_>>, DebugError> {
        self.validate(span)?;
        let mut next = span.start;
        let mut chunks = self
            .extents(id)
            .filter(move |p| {
                p.span.store == span.store && p.span.end > span.start && p.span.start < span.end
            })
            .peekable();
        Ok(core::iter::from_fn(move || {
            if next == span.end {
                return None;
            }
            let start = next;
            let bytes = match chunks.peek() {
                Some(p) if p.span.start <= start => {
                    let piece = chunks.next()?;
                    next = span.end.min(piece.span.end);
                    piece.bytes.map(|bytes| {
                        let offset = lane(start) - lane(piece.span.start);
                        &bytes[offset..offset + width(start, next)]
                    })
                }
                other => {
                    next = other.map_or(span.end, |p| p.span.start);
                    None
                }
            };
            Some(OverlayExtent {
                span: PhysicalSpan {
                    start,
                    end: next,
                    ..span
                },
                bytes,
            })
        }))
    }

    fn validate(&self, span: PhysicalSpan) -> Result<(), DebugError> {
        let index = self
            .stores
            .binary_search_by_key(&span.store, |s| s.id)
            .map_err(|_| DebugError::InvalidTarget)?;
        if span.start >= span.end
            || span.end > self.stores[index].byte_len
            || self.writable.binary_search(&span.store).is_err()
        {
            return Err(DebugError::InvalidTarget);
        }
        Ok(())
    }
}

fn lane(offset: u64) -> usize {
    usize::try_from(offset % PAGE as u64).expect("page offset")
}

fn width(start: u64, end: u64) -> usize {
    usize::try_from(end - start).expect("bounded byte extent")
}

fn lanes(span: PhysicalSpan) -> core::ops::Range<usize> {
    let start = lane(span.start);
    start..start + width(span.start, span.end)
}

fn pages(mut span: PhysicalSpan) -> impl Iterator<Item = PhysicalSpan> {
    core::iter::from_fn(move || {
        if span.start == span.end {
            return None;
        }
        let start = span.start;
        span.start = span.end.min((start | (PAGE as u64 - 1)).saturating_add(1));
        Some(PhysicalSpan {
            start,
            end: span.start,
            ..span
        })
    })
}

impl OverlayPass<'_, '_> {
    /// Mark an upstream loss that could have hidden a replacement. A
    /// withdrawn discovery also withdraws this flag.
    pub const fn gap(&mut self) {
        self.gap = true;
    }

    /// Supply committed cycles and consumed instruction fragments in order.
    /// For an instruction the family must prove the original fetch still
    /// belongs to the current installation. Omit stale or unqualified queued
    /// executions, even if the fetched bytes happen to match again.
    ///
    /// # Errors
    /// Malformed evidence is rejected. An unknown write or exhausted journal
    /// breaks continuity if retained.
    pub fn record_current(&mut self, row: &EvidenceRecord) -> Result<(), DebugError> {
        let h = &self.history;
        EvidenceView::new(
            h.producers,
            &h.stores,
            &h.planes,
            core::slice::from_ref(row),
            0,
        )?;
        let write = committed_write(row);
        if write == Some(EvidenceBacking::Unknown) {
            self.gap();
            return Err(DebugError::Unavailable);
        }
        let EvidenceBacking::Physical(span) = row.backing else {
            return Ok(());
        };
        if h.writable.binary_search(&span.store).is_err() {
            return Ok(());
        }
        let bytes = row.data.to_le_bytes();
        let change = if write.is_some() {
            Change::Store(span, bytes)
        } else if matches!(row.kind, EvidenceKind::Instruction { .. }) {
            Change::Execute(span, bytes, row.part.event)
        } else {
            return Ok(());
        };
        // Repeated clean execution, same-value stores and RAM clears outside
        // covered images must not spend any of the change budget.
        let needed = (span.start..span.end).zip(bytes).any(|(offset, value)| {
            let bound = self.bound_byte(span.store, offset);
            if write.is_some() {
                bound.is_some_and(|prior| prior != value)
            } else {
                bound != Some(value)
            }
        });
        if needed {
            self.reserve(1, 0)?;
            self.changes.push(change);
        }
        Ok(())
    }

    // Project one lane through the bounded journal in application order.
    // This leaves no provisional index to restore at S or T. Mismatching
    // executions still reach retain(), which invalidates the segment.
    fn bound_byte(&self, store: StoreId, offset: u64) -> Option<u8> {
        let key = (store, offset / PAGE as u64);
        let live = &self.history.live;
        let mut bound = live
            .binary_search_by_key(&key, |p| p.key)
            .ok()
            .and_then(|i| {
                let page = &live[i];
                let index = lane(offset);
                page.known(index).then_some(page.bytes[index])
            });
        let covers =
            |span: PhysicalSpan| span.store == store && (span.start..span.end).contains(&offset);
        let mut extents = self.extents.iter();
        for &change in &self.changes {
            match change {
                Change::Store(span, bytes) if covers(span) => {
                    bound = bound.filter(|&old| old == bytes[width(span.start, offset)]);
                }
                Change::Execute(span, bytes, _) if covers(span) => {
                    bound = Some(bytes[width(span.start, offset)]);
                }
                Change::Load(_, count) => {
                    for piece in extents.by_ref().take(count) {
                        if covers(piece.span) {
                            bound = piece
                                .source
                                .map(|pos| self.bytes[pos + width(piece.span.start, offset)]);
                        }
                    }
                }
                _ => {}
            }
        }
        bound
    }

    /// One proven completed installation, including an identical reload.
    /// Supply its event-time bytes in physical order within one store.
    /// Missing bytes explicitly replace old coverage and prevent a digest.
    ///
    /// # Errors
    /// Reject malformed extents or an unadvertised source. Exhaustion marks
    /// a gap without staging any part of this installation.
    pub fn complete_load(
        &mut self,
        origin: Option<EvidenceKey>,
        extents: &[OverlayExtent<'_>],
    ) -> Result<(), DebugError> {
        let first = extents.first().ok_or(DebugError::InvalidTarget)?;
        let store = first.span.store;
        if origin.is_some_and(|key| {
            self.history
                .planes
                .binary_search(&EvidencePlane {
                    producer: key.producer,
                    store,
                })
                .is_err()
        }) {
            return Err(DebugError::InvalidTarget);
        }
        let mut end = 0;
        let mut total = 0usize;
        for piece in extents {
            let span = piece.span;
            self.history.validate(span)?;
            if span.store != store || span.start < end {
                return Err(DebugError::InvalidTarget);
            }
            if let Some(bytes) = piece.bytes {
                if bytes.len() as u64 != span.end - span.start {
                    return Err(DebugError::InvalidTarget);
                }
                total = total.saturating_add(bytes.len());
            }
            end = span.end;
        }
        self.reserve(extents.len().saturating_add(1), total)?;
        self.changes.push(Change::Load(origin, extents.len()));
        for piece in extents {
            let offset = piece.bytes.map(|bytes| {
                let start = self.bytes.len();
                self.bytes.extend_from_slice(bytes);
                start
            });
            self.extents.push(StagedExtent {
                span: piece.span,
                source: offset,
            });
        }
        Ok(())
    }

    fn reserve(&mut self, changes: usize, bytes: usize) -> Result<(), DebugError> {
        if self.gap
            || changes > CHANGES - self.changes.len() - self.extents.len()
            || bytes > LOAD_BYTES - self.bytes.len()
        {
            self.gap();
            return Err(DebugError::QueueFull);
        }
        Ok(())
    }

    /// Publish the settled exclusive prefix once. A failed update invalidates
    /// current lookup, preserving previously sealed history for explicit reads.
    ///
    /// # Errors
    /// Returns Unavailable on a gap, inconsistent sample or budget exhaustion.
    pub fn retain(self) -> Result<(), DebugError> {
        let mut rest = self.extents.as_slice();
        let h = self.history;
        for change in self.changes {
            let result = match change {
                Change::Store(span, bytes) => h.store(span, bytes),
                Change::Execute(span, bytes, key) => h.execute(span, bytes, key),
                Change::Load(origin, count) => {
                    let (pieces, after) = rest.split_at(count);
                    rest = after;
                    h.install(origin, pieces, &self.bytes)
                }
            };
            if result.is_none() {
                return h.invalidate();
            }
        }
        if self.gap {
            return h.invalidate();
        }
        Ok(())
    }
}

impl OverlayHistory<'_> {
    fn invalidate(&mut self) -> Result<(), DebugError> {
        self.lost = true;
        self.ranges.clear();
        self.live.clear();
        Err(DebugError::Unavailable)
    }

    fn page(&mut self, store: StoreId, offset: u64) -> Option<&mut LivePage> {
        let key = (store, offset / PAGE as u64);
        let index = match self.live.binary_search_by_key(&key, |p| p.key) {
            Ok(i) => i,
            Err(i) => {
                if self.live.len() == LIVE {
                    return None;
                }
                self.live.insert(
                    i,
                    LivePage {
                        key,
                        bytes: Arc::new([0; PAGE]),
                        known: [0; PAGE / 64],
                    },
                );
                i
            }
        };
        self.live.get_mut(index)
    }

    fn store(&mut self, span: PhysicalSpan, bytes: [u8; 4]) -> Option<()> {
        // Only sealed lanes have a current binding to lose. The next load
        // or proven execution supplies the new bytes even after reclamation.
        for (offset, value) in (span.start..span.end).zip(bytes) {
            let key = (span.store, offset / PAGE as u64);
            let Ok(index) = self.live.binary_search_by_key(&key, |p| p.key) else {
                continue;
            };
            let page = &mut self.live[index];
            let i = lane(offset);
            if !page.known(i) || page.bytes[i] == value {
                continue;
            }
            page.known[i / 64] &= !(1 << (i % 64));
            if page.known.iter().all(|&bits| bits == 0) {
                self.live.remove(index);
            }
            self.unbind(PhysicalSpan {
                start: offset,
                end: offset + 1,
                ..span
            })?;
        }
        Some(())
    }

    // Only the dirty or previously unknown lanes of this execution qualify.
    // A clean operand next to an edit retains its original occurrence.
    fn execute(&mut self, span: PhysicalSpan, bytes: [u8; 4], key: EvidenceKey) -> Option<()> {
        let mut pieces = [span; 4];
        let mut count: usize = 0;
        for (offset, value) in (span.start..span.end).zip(bytes) {
            let page = self.page(span.store, offset)?;
            let i = lane(offset);
            if page.known(i) && page.bytes[i] != value {
                return None;
            }
            if !page.known(i) {
                page.put(i, value);
            }
            if self
                .ranges
                .iter()
                .any(|r| r.span.store == span.store && (r.span.start..r.span.end).contains(&offset))
            {
                continue;
            }
            if count > 0 && pieces[count - 1].end == offset {
                pieces[count - 1].end += 1;
                continue;
            }
            pieces[count] = PhysicalSpan {
                start: offset,
                end: offset + 1,
                ..span
            };
            count += 1;
        }
        if count == 0 {
            return Some(());
        }
        self.seal(
            OverlayOrigin::Execution(key),
            pieces[..count].iter().map(|&s| (s, true)),
        )
    }

    fn install(
        &mut self,
        origin: Option<EvidenceKey>,
        pieces: &[StagedExtent],
        bytes: &[u8],
    ) -> Option<()> {
        // Reclaim holes first, including those above newly covered pages.
        // Holes can span an arbitrarily large physical address space.
        for &StagedExtent { span, source } in pieces {
            self.unbind(span)?;
            if source.is_none() {
                for page in &mut self.live {
                    if page.key.0 == span.store {
                        let base = page.key.1 * PAGE as u64;
                        for i in 0..PAGE {
                            if (span.start..span.end).contains(&(base + i as u64)) {
                                page.known[i / 64] &= !(1 << (i % 64));
                            }
                        }
                    }
                }
                self.live.retain(|p| p.known.iter().any(|&bits| bits != 0));
            }
        }
        for piece in pieces {
            if let Some(mut pos) = piece.source {
                for part in pages(piece.span) {
                    let page = self.page(part.store, part.start)?;
                    for i in lanes(part) {
                        page.put(i, bytes[pos]);
                        pos += 1;
                    }
                }
            }
        }
        self.seal(
            OverlayOrigin::Load(origin),
            pieces.iter().map(|p| (p.span, p.source.is_some())),
        )
    }

    fn unbind(&mut self, span: PhysicalSpan) -> Option<()> {
        let mut i = self
            .ranges
            .partition_point(|r| (r.span.store, r.span.end) <= (span.store, span.start));
        while let Some(&old) = self.ranges.get(i) {
            if old.span.store != span.store || old.span.start >= span.end {
                break;
            }
            if old.span.start < span.start {
                self.ranges[i].span.end = span.start;
                i += 1;
                if old.span.end > span.end {
                    if self.ranges.len() == RANGES {
                        return None;
                    }
                    self.ranges.insert(
                        i,
                        OverlayRange {
                            span: PhysicalSpan {
                                start: span.end,
                                ..old.span
                            },
                            ..old
                        },
                    );
                }
            } else if old.span.end > span.end {
                self.ranges[i].span.start = span.end;
                break;
            } else {
                self.ranges.remove(i);
            }
        }
        Some(())
    }
}

impl LivePage {
    fn known(&self, i: usize) -> bool {
        self.known[i / 64] & (1 << (i % 64)) != 0
    }

    fn put(&mut self, i: usize, value: u8) {
        if self.bytes[i] != value {
            Arc::make_mut(&mut self.bytes)[i] = value;
        }
        self.known[i / 64] |= 1 << (i % 64);
    }
}

impl OverlayHistory<'_> {
    // All changes to the working set above remain private to retain(). Check
    // the whole installation, including split survivors, before publishing any
    // reference or ID. A still-bound occurrence pins its entire original image.
    fn seal(
        &mut self,
        origin: OverlayOrigin,
        pieces: impl Iterator<Item = (PhysicalSpan, bool)> + Clone,
    ) -> Option<()> {
        let ordinal = self.ordinal.checked_add(1)?;
        let occurrence = OccurrenceId {
            segment: self.segment,
            ordinal,
        };
        let mut chunks = 0;
        let mut bindings = 0;
        for (span, known) in pieces.clone() {
            if known {
                chunks += pages(span).count();
                bindings += 1;
            } else {
                chunks += 1;
            }
        }
        if bindings > RANGES - self.ranges.len() || chunks > FROZEN {
            return None;
        }
        self.make_room(chunks)?;
        let mut hash = Some(Sha256::new());
        for (span, known) in pieces {
            if !known {
                hash = None;
                self.frozen.push(FrozenPage {
                    occurrence,
                    span,
                    bytes: None,
                });
                continue;
            }
            for part in pages(span) {
                let key = (part.store, part.start / PAGE as u64);
                let index = self
                    .live
                    .binary_search_by_key(&key, |p| p.key)
                    .expect("installed page");
                let bytes = &self.live[index].bytes;
                if let Some(hash) = &mut hash {
                    hash.update(&bytes[lanes(part)]);
                }
                self.frozen.push(FrozenPage {
                    occurrence,
                    span: part,
                    bytes: Some(Arc::clone(bytes)),
                });
            }
            let at = self
                .ranges
                .partition_point(|r| (r.span.store, r.span.start) < (span.store, span.start));
            self.ranges.insert(at, OverlayRange { span, occurrence });
        }
        self.ordinal = ordinal;
        self.images.push(OverlayImage {
            generation: ImageGeneration {
                occurrence,
                digest: hash.map(|h| ContentDigest(h.finalize().into())),
            },
            origin,
        });
        Some(())
    }

    fn make_room(&mut self, chunks: usize) -> Option<()> {
        if self.images.len() < IMAGES && self.frozen.len() + chunks <= FROZEN {
            return Some(());
        }
        // Plan whole-image eviction first. A failed reservation must not
        // discard even an unpinned historical image.
        let mut remaining = self.frozen.len() + chunks;
        let mut victims = [false; IMAGES];
        for (i, image) in self.images.iter().enumerate() {
            let id = image.generation.occurrence;
            if self.ranges.iter().any(|r| r.occurrence == id) {
                continue;
            }
            victims[i] = true;
            remaining -= self.frozen.iter().filter(|p| p.occurrence == id).count();
            if remaining <= FROZEN {
                for j in (0..=i).rev().filter(|&j| victims[j]) {
                    let old = self.images.remove(j).generation.occurrence;
                    self.frozen.retain(|p| p.occurrence != old);
                    self.evicted = self.evicted.saturating_add(1);
                }
                return Some(());
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use core::num::NonZeroU8;
    use top_host_api::{
        AddressSpace, Time,
        evidence::{
            CycleKind, CycleRole, CycleStatus, EvidencePart, ProducerId, ProducerKind, Size,
        },
    };

    const RAM: StoreId = StoreId(9);
    const CPU: ProducerId = ProducerId(7);
    const DMA: ProducerId = ProducerId(22);
    const PRODUCERS: [ProducerDescriptor; 2] = [
        ProducerDescriptor {
            id: CPU,
            name: "test",
            kind: ProducerKind::Cpu { isa: "test16" },
            source: None,
            space: AddressSpace(0),
            unit: NonZeroU8::MIN,
        },
        ProducerDescriptor {
            id: DMA,
            name: "copy",
            kind: ProducerKind::Dma,
            source: None,
            space: AddressSpace(1),
            unit: NonZeroU8::new(2).unwrap(),
        },
    ];
    const STORES: [StoreDescriptor; 1] = [StoreDescriptor {
        id: RAM,
        name: "work",
        byte_len: u64::MAX,
    }];
    const PLANES: [EvidencePlane; 2] = [
        EvidencePlane {
            producer: CPU,
            store: RAM,
        },
        EvidencePlane {
            producer: DMA,
            store: RAM,
        },
    ];

    fn history() -> OverlayHistory<'static> {
        SparseCdl::new(&PRODUCERS, &STORES, &PLANES, &[RAM])
            .unwrap()
            .overlays(ContinuitySegment(7))
    }

    fn span(start: u64, end: u64) -> PhysicalSpan {
        PhysicalSpan {
            store: RAM,
            start,
            end,
        }
    }

    fn extent(start: u64, bytes: &[u8]) -> OverlayExtent<'_> {
        OverlayExtent {
            span: span(start, start + bytes.len() as u64),
            bytes: Some(bytes),
        }
    }

    fn load(h: &mut OverlayHistory<'_>, start: u64, bytes: &[u8]) -> OccurrenceId {
        let mut pass = h.begin().unwrap();
        pass.complete_load(None, &[extent(start, bytes)]).unwrap();
        pass.retain().unwrap();
        h.images().last().unwrap().generation.occurrence
    }

    fn key(producer: ProducerId, edge: u64) -> EvidenceKey {
        EvidenceKey {
            producer,
            at: Time::md(edge),
            ordinal: 0,
        }
    }

    fn store(edge: u64, offset: u64, value: u8) -> EvidenceRecord {
        EvidenceRecord {
            part: EvidencePart {
                event: key(DMA, edge),
                byte: 0,
            },
            logical: 0x8000,
            kind: EvidenceKind::Cycle {
                kind: CycleKind::Write,
                status: CycleStatus::Ok,
                role: CycleRole::Data,
            },
            backing: EvidenceBacking::Physical(span(offset, offset + 1)),
            size: Size::Byte,
            data: u32::from(value),
        }
    }

    fn execute(edge: u64, offset: u64, value: u8) -> EvidenceRecord {
        EvidenceRecord {
            part: EvidencePart {
                event: key(CPU, edge),
                byte: 0,
            },
            kind: EvidenceKind::Instruction {
                fetch: Some(EvidencePart {
                    event: key(CPU, edge - 1),
                    byte: 0,
                }),
            },
            ..store(edge, offset, value)
        }
    }

    fn retain(h: &mut OverlayHistory<'_>, rows: &[EvidenceRecord]) {
        let mut pass = h.begin().unwrap();
        for row in rows {
            pass.record_current(row).unwrap();
        }
        pass.retain().unwrap();
    }

    #[test]
    fn overlay_keeps_runtime_store_bounds_after_sparse_log_is_dropped() {
        let stores = vec![StoreDescriptor {
            byte_len: 4,
            ..STORES[0]
        }];
        let mut h = SparseCdl::with_stores(&PRODUCERS, Cow::Owned(stores), &PLANES, &[RAM])
            .unwrap()
            .overlays(ContinuitySegment(7));
        let id = load(&mut h, 3, &[0x42]);
        assert_eq!(h.extents(id).next(), Some(extent(3, &[0x42])));
        let mut pass = h.begin().unwrap();
        assert_eq!(
            pass.record_current(&store(1, 4, 0x43)),
            Err(DebugError::InvalidTarget)
        );
    }

    #[test]
    fn aba_and_identical_reload_keep_occurrences_and_immutable_digests() {
        let mut h = history();
        let a = load(&mut h, 255, b"abc");
        let b = load(&mut h, 255, b"xyz");
        let again = load(&mut h, 255, b"abc");
        let identical = load(&mut h, 255, b"abc");
        assert_eq!([a, b, again, identical].map(|id| id.ordinal), [1, 2, 3, 4]);
        let digest = Some(ContentDigest(Sha256::digest(b"abc").into()));
        let images = h.images();
        assert_eq!(images[0].generation.digest, digest);
        assert_ne!(images[1].generation.digest, digest);
        assert_eq!(images[2].generation.digest, digest);
        assert_eq!(images[3].generation.digest, digest);
        assert_eq!(images[3].origin, OverlayOrigin::Load(None));
        assert_eq!(
            h.extents(a).collect::<Vec<_>>(),
            [extent(255, b"a"), extent(256, b"bc")]
        );
        assert_eq!(
            h.read(b, span(256, 257)).unwrap().next(),
            Some(extent(256, b"y"))
        );
        assert!(Arc::ptr_eq(
            h.frozen[4].bytes.as_ref().unwrap(),
            h.frozen[6].bytes.as_ref().unwrap()
        ));
    }

    #[test]
    fn partial_load_splits_neighbors_and_copies_only_the_changed_page() {
        let mut h = history();
        let old = load(&mut h, 254, b"abcdef");
        let new = load(&mut h, 256, b"XY");
        assert_eq!(
            h.ranges(),
            [
                OverlayRange {
                    span: span(254, 256),
                    occurrence: old
                },
                OverlayRange {
                    span: span(256, 258),
                    occurrence: new
                },
                OverlayRange {
                    span: span(258, 260),
                    occurrence: old
                },
            ]
        );
        assert_eq!(
            h.extents(old).collect::<Vec<_>>(),
            [extent(254, b"ab"), extent(256, b"cdef")]
        );
        assert!(Arc::ptr_eq(
            &h.live[0].bytes,
            h.frozen[0].bytes.as_ref().unwrap()
        ));
        assert!(!Arc::ptr_eq(
            &h.live[1].bytes,
            h.frozen[1].bytes.as_ref().unwrap()
        ));
        assert_eq!(
            h.read(new, span(254, 260)).unwrap().collect::<Vec<_>>(),
            [
                OverlayExtent {
                    span: span(254, 256),
                    bytes: None
                },
                extent(256, b"XY"),
                OverlayExtent {
                    span: span(258, 260),
                    bytes: None
                },
            ]
        );
    }

    #[test]
    fn alias_and_same_value_do_not_seal_but_an_edit_seals_on_execution_once() {
        let mut h = history();
        let old = load(&mut h, 10, &[1, 2, 3]);
        let alias = EvidenceRecord {
            logical: 0x1000,
            ..execute(4, 11, 2)
        };
        retain(&mut h, &[store(1, 11, 2), execute(3, 11, 2), alias]);
        assert_eq!(
            h.ranges(),
            [OverlayRange {
                span: span(10, 13),
                occurrence: old
            }]
        );
        retain(&mut h, &[store(5, 11, 4), store(6, 11, 4)]);
        assert_eq!(h.images().len(), 1);
        assert_eq!(h.ranges().len(), 2);
        assert_eq!(h.extents(old).next(), Some(extent(10, &[1, 2, 3])));
        let word = EvidenceRecord {
            backing: EvidenceBacking::Physical(span(10, 12)),
            size: Size::Word,
            data: 0x0401,
            ..execute(8, 10, 1)
        };
        retain(&mut h, &[word, execute(10, 11, 4)]);
        assert_eq!(h.images().len(), 2);
        assert_eq!(h.images()[1].origin, OverlayOrigin::Execution(key(CPU, 8)));
        assert_eq!(h.ranges()[0].occurrence, old);
        assert_eq!(h.ranges()[2].occurrence, old);
        assert_eq!(
            h.extents(h.ranges()[1].occurrence).next(),
            Some(extent(11, &[4]))
        );
    }

    #[test]
    fn old_data_becomes_code_only_on_consumption_at_a_sparse_high_address() {
        let mut h = history();
        let at = u64::MAX - 1;
        let fetch = EvidenceRecord {
            part: EvidencePart {
                event: key(CPU, 2),
                byte: 0,
            },
            kind: EvidenceKind::Cycle {
                kind: CycleKind::Fetch,
                role: CycleRole::Opcode,
                status: CycleStatus::Ok,
            },
            ..store(2, at, 99)
        };
        retain(&mut h, &[store(1, at, 99), fetch]);
        assert!(h.images().is_empty());
        retain(&mut h, &[execute(3, at, 99)]);
        assert_eq!(h.live.len(), 1);
        assert_eq!(
            h.extents(h.ranges()[0].occurrence).next(),
            Some(extent(at, &[99]))
        );
    }

    #[test]
    fn multi_range_load_with_missing_bytes_cannot_inherit_a_digest_or_stale_data() {
        let mut h = history();
        let old = load(&mut h, 0, b"abcdef");
        let gap = OverlayExtent {
            span: span(1, 5),
            bytes: None,
        };
        let mut pass = h.begin().unwrap();
        assert_eq!(
            pass.complete_load(None, &[extent(1, b"a"), extent(1, b"b")]),
            Err(DebugError::InvalidTarget)
        );
        pass.complete_load(Some(key(DMA, 9)), &[extent(0, b"A"), gap, extent(5, b"F")])
            .unwrap();
        pass.retain().unwrap();
        let new = h.images()[1];
        assert_eq!(new.generation.digest, None);
        assert_eq!(new.origin, OverlayOrigin::Load(Some(key(DMA, 9))));
        assert_eq!(
            h.read(new.generation.occurrence, gap.span).unwrap().next(),
            Some(gap)
        );
        assert_eq!(h.extents(old).next(), Some(extent(0, b"abcdef")));
        assert_eq!(h.ranges().len(), 2);
        retain(&mut h, &[execute(11, 1, 7)]);
        assert_eq!(h.images().len(), 3);
    }

    #[test]
    fn eviction_skips_pinned_images_and_reports_exact_holes_without_recycling_ids() {
        let mut h = history();
        let pinned = load(&mut h, 0, b"first");
        let evicted = load(&mut h, 253, b"ab");
        for _ in 0..IMAGES - 1 {
            load(&mut h, 253, b"xy");
        }
        assert_eq!(h.evicted(), 1);
        assert_eq!(h.images().len(), IMAGES);
        assert_eq!(h.images()[0].generation.occurrence, pinned);
        assert_eq!(h.ranges()[1].occurrence.ordinal, IMAGES as u64 + 1);
        assert_eq!(
            h.read(evicted, span(253, 255)).unwrap().collect::<Vec<_>>(),
            [OverlayExtent {
                span: span(253, 255),
                bytes: None
            }]
        );
        assert!(!h.lost_continuity());
    }

    #[test]
    fn pinned_exhaustion_and_ordinal_exhaustion_break_continuity_atomically() {
        let mut h = history();
        for i in 0..IMAGES as u64 {
            load(&mut h, i, &[1]);
        }
        let mut pass = h.begin().unwrap();
        pass.complete_load(None, &[extent(500, b"x"), extent(600, b"y")])
            .unwrap();
        assert_eq!(pass.retain(), Err(DebugError::Unavailable));
        assert!(h.lost_continuity());
        assert_eq!(h.images().len(), IMAGES);
        assert!(h.ranges().is_empty());
        assert!(h.begin().is_err());
        h.reset(ContinuitySegment(8)).unwrap();
        h.ordinal = u64::MAX;
        let mut pass = h.begin().unwrap();
        pass.record_current(&execute(4, 6, 0)).unwrap();
        assert_eq!(pass.retain(), Err(DebugError::Unavailable));
        assert!(h.images().is_empty());
        assert!(h.lost_continuity());
    }

    #[test]
    fn unrelated_ram_clears_and_unbound_pages_do_not_consume_history() {
        let mut h = history();
        let initial = load(&mut h, 0, &[1]);
        let mut pass = h.begin().unwrap();
        for i in 1..=CHANGES * 2 {
            pass.record_current(&store(i as u64, (i * PAGE) as u64, 0))
                .unwrap();
        }
        assert!(pass.changes.is_empty());
        pass.retain().unwrap();
        assert_eq!(h.live.len(), 1);
        assert_eq!(h.ranges()[0].occurrence, initial);
        retain(&mut h, &[store(600, 0, 2)]);
        assert!(h.live.is_empty());
        assert_eq!(h.extents(initial).next(), Some(extent(0, &[1])));
        retain(&mut h, &[execute(602, 0, 2)]);
        assert_eq!(
            h.extents(h.ranges()[0].occurrence).next(),
            Some(extent(0, &[2]))
        );
    }

    #[test]
    fn clean_execution_loops_cost_no_changes_across_edits_loads_and_withdrawal() {
        let mut h = history();
        let old = load(&mut h, 255, &[1, 2]);
        let mut pass = h.begin().unwrap();
        let word = |edge, data| EvidenceRecord {
            backing: EvidenceBacking::Physical(span(255, 257)),
            size: Size::Word,
            data,
            ..execute(edge, 255, 1)
        };
        for i in 1..=CHANGES as u64 * 2 {
            pass.record_current(&word(i, 0x0201)).unwrap();
        }
        assert!(pass.changes.is_empty());
        pass.record_current(&store(600, 256, 3)).unwrap();
        let dirty = pass.mark();
        pass.complete_load(None, &[extent(255, &[5, 6])]).unwrap();
        pass.record_current(&word(602, 0x0605)).unwrap();
        assert_eq!(pass.changes.len(), 2);
        pass.rewind(&dirty);
        for i in 0..CHANGES as u64 * 2 {
            pass.record_current(&word(602 + i, 0x0301)).unwrap();
            pass.record_current(&store(602 + i, 256, 3)).unwrap();
        }
        assert_eq!(pass.changes.len(), 2);
        pass.retain().unwrap();
        assert_eq!(h.images().len(), 2);
        assert_eq!(h.ranges()[0].occurrence, old);
        assert_eq!(
            h.images()[1].origin,
            OverlayOrigin::Execution(key(CPU, 602))
        );
        let mut pass = h.begin().unwrap();
        pass.record_current(&word(1200, 0x0401)).unwrap();
        assert_eq!(pass.retain(), Err(DebugError::Unavailable));
        assert!(h.lost_continuity());
    }

    fn fill_journal(pass: &mut OverlayPass<'_, '_>) {
        let mut value = 1;
        for i in 0..CHANGES as u64 / 2 {
            pass.record_current(&execute(3 * i + 1, 0, value)).unwrap();
            value ^= 1;
            pass.record_current(&store(3 * i + 2, 0, value)).unwrap();
        }
        assert_eq!(pass.changes.len(), CHANGES);
    }

    #[test]
    fn invalid_load_at_journal_limit_preserves_the_accepted_prefix() {
        let mut h = history();
        let mut pass = h.begin().unwrap();
        fill_journal(&mut pass);
        let full = pass.mark();
        assert_eq!(
            pass.complete_load(None, &[extent(1, b"a"), extent(1, b"b")]),
            Err(DebugError::InvalidTarget)
        );
        assert_eq!(pass.mark(), full);
        pass.retain().unwrap();
        assert_eq!(h.ordinal, CHANGES as u64 / 2);
        assert!(!h.lost_continuity());
    }

    #[test]
    fn unknown_write_breaks_continuity_only_on_success() {
        let mut h = history();
        let first = load(&mut h, 0, &[1]);
        let unknown = EvidenceRecord {
            backing: EvidenceBacking::Unknown,
            ..store(1, 0, 2)
        };
        let mut pass = h.begin().unwrap();
        for status in [CycleStatus::BusError, CycleStatus::OpenBus] {
            pass.record_current(&EvidenceRecord {
                kind: EvidenceKind::Cycle {
                    kind: CycleKind::Write,
                    role: CycleRole::Data,
                    status,
                },
                ..unknown
            })
            .unwrap();
        }
        pass.retain().unwrap();
        assert_eq!(h.ranges()[0].occurrence, first);
        let mut pass = h.begin().unwrap();
        assert_eq!(pass.record_current(&unknown), Err(DebugError::Unavailable));
        assert_eq!(pass.retain(), Err(DebugError::Unavailable));
        assert!(h.lost_continuity());
        assert!(h.ranges().is_empty());
    }

    #[test]
    fn bounded_page_and_journal_loss_never_leave_stale_bindings() {
        let mut h = history();
        let initial = load(&mut h, 0, &[1]);
        let mut pass = h.begin().unwrap();
        for i in 1..=LIVE {
            pass.record_current(&execute(i as u64, (i * PAGE) as u64, 2))
                .unwrap();
        }
        assert_eq!(pass.retain(), Err(DebugError::Unavailable));
        assert!(h.ranges().is_empty());
        assert_eq!(h.extents(initial).next(), Some(extent(0, &[1])));
        h.reset(ContinuitySegment(8)).unwrap();
        let mut pass = h.begin().unwrap();
        fill_journal(&mut pass);
        assert_eq!(
            pass.record_current(&execute(500, 0, 1)),
            Err(DebugError::QueueFull)
        );
        assert_eq!(pass.retain(), Err(DebugError::Unavailable));
        assert!(h.lost_continuity());
        assert_eq!(h.ordinal, CHANGES as u64 / 2);
        let payload = OverlayHistory::MAX_PAYLOAD_BYTES;
        assert!(payload + SparseCdl::MAX_PAYLOAD_BYTES + MAX_VIEW_BYTES <= MAX_BYTES);
    }

    #[test]
    fn rollback_and_disposable_checks_publish_the_same_exclusive_prefix_as_split_calls() {
        let mut replay = history();
        let mut direct = history();
        let mut split = history();
        let rows = [
            store(1, 10, 1),
            execute(3, 10, 1),
            store(4, 10, 2),
            execute(6, 10, 2),
        ];
        retain(&mut direct, &rows);
        retain(&mut split, &rows[..3]);
        retain(&mut split, &rows[3..]);
        let mut pass = replay.begin().unwrap();
        let entry = pass.mark();
        pass.complete_load(None, &[extent(10, b"withdrawn")])
            .unwrap();
        pass.record_current(&rows[3]).unwrap();
        pass.rewind(&entry);
        for row in &rows[..3] {
            pass.record_current(row).unwrap();
        }
        let cut = pass.mark();
        pass.record_current(&rows[3]).unwrap();
        assert_eq!(
            pass.complete_load(None, &[extent(0, &vec![0; LOAD_BYTES + 1])]),
            Err(DebugError::QueueFull)
        );
        pass.rewind(&cut);
        pass.retain().unwrap();
        assert!(replay.ranges().is_empty());
        assert_eq!(replay.images().len(), 1);
        retain(&mut replay, &rows[3..]);
        for h in [&split, &replay] {
            assert_eq!(h.images(), direct.images());
            assert_eq!(h.ranges(), direct.ranges());
            assert_eq!(h.evicted(), direct.evicted());
            assert_eq!(h.lost_continuity(), direct.lost_continuity());
            for image in h.images() {
                let id = image.generation.occurrence;
                assert_eq!(
                    h.extents(id).collect::<Vec<_>>(),
                    direct.extents(id).collect::<Vec<_>>()
                );
            }
        }
        let old = replay.ranges()[0].occurrence;
        let mut discarded = replay.begin().unwrap();
        discarded.gap();
        drop(discarded);
        assert!(!replay.lost_continuity());
        assert!(replay.reset(old.segment).is_err());
        replay.reset(ContinuitySegment(8)).unwrap();
        let new = load(&mut replay, 10, &[2]);
        assert_eq!(new.ordinal, 1);
        assert_ne!(new.segment, old.segment);
        assert_eq!(
            replay
                .read(old, span(10, 11))
                .unwrap()
                .next()
                .unwrap()
                .bytes,
            None
        );
    }
}
