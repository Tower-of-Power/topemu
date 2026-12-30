// SPDX-License-Identifier: MPL-2.0
//! Deterministic bounded control-flow worklist analyzer (RE-CORE-09).
//!
//! Operates strictly on frozen physical evidence (ADR-0084, ADR-0085, ADR-0086),
//! observed control-flow edges (RE-CORE-07), explicit user entry roots, and
//! structured static instruction facts (RE-CORE-08). Never reads a live bus or
//! advances machine state.
//!
//! ## Invariants
//! - **Provenance separation (ADR-0085 §5):** Observed code/data claims and
//!   observed control-flow edges are never overwritten or downgraded. Static
//!   discoveries from worklist traversal are tagged `Evidence::StaticReachable`
//!   except for table and callback candidates and explicit caller seeds.
//!   Only observed xrefs carry
//!   traversal `hits`.
//! - **Deterministic ordering (ADR-0085 §6):** All collections use `BTreeMap` /
//!   `BTreeSet`. The worklist pops the smallest canonical
//!   `(producer, store, generation, offset, mapping_revision, logical_pc, window)`
//!   key. Regions and xrefs are emitted in exact ADR-0085 canonical order.
//! - **Explicit bounds (ADR-0085 §8):** Hard caps bound decoded instructions,
//!   worklist depth, emitted regions, emitted xrefs, and per-instruction byte
//!   reads. Exhausting any cap sets `AnalysisStats::truncated` and records a
//!   `LossReason::Budget` entry.
//! - **Window boundaries (ADR-0086 §1):** Static decoding and target resolution
//!   never cross mapping-window boundaries or guess across unmapped/ambiguous
//!   banks; unresolved targets emit explicit losses.

mod m68k;
pub mod md_compression;
mod recovery;
mod sh2;
mod z80;

use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::String,
    vec::Vec,
};
use core::num::NonZeroU8;

use top_host_api::evidence::{
    EdgeKind, EvidenceImage, EvidencePlane, LocationScope, ObservedEdge, ProducerDescriptor,
    ProducerId, ProducerKind, StoreDescriptor, StoreId,
};

use crate::{
    flow::{AccessRole, ControlFlow, InstructionFacts, Target, Width},
    listing::{self, Cpu, Unresolved},
};

/// Default worklist instruction decode cap.
pub const DEFAULT_MAX_INSTRUCTIONS: usize = 4_096;
/// Hard upper bound on instructions decoded in one analysis pass.
pub const MAX_INSTRUCTIONS_CAP: usize = 65_536;
/// Default region count cap.
pub const DEFAULT_MAX_REGIONS: usize = 8_192;
/// Hard upper bound on regions emitted in one analysis pass.
pub const MAX_REGIONS_CAP: usize = 65_536;
/// Default xref count cap.
pub const DEFAULT_MAX_XREFS: usize = 16_384;
/// Hard upper bound on xrefs emitted in one analysis pass.
pub const MAX_XREFS_CAP: usize = 131_072;
/// Default pending worklist queue cap.
pub const DEFAULT_MAX_WORKLIST: usize = 8_192;
/// Hard upper bound on pending worklist entries.
pub const MAX_WORKLIST_CAP: usize = 65_536;
/// Default byte cap per instruction decode (covers all 68000 and normal Z80
/// encodings while preventing unbounded Z80 prefix-train scans on data).
pub const DEFAULT_MAX_INSTRUCTION_BYTES: usize = 16;
/// Hard upper bound on bytes read for one instruction decode.
pub const MAX_INSTRUCTION_BYTES_CAP: usize = 32;
/// Maximum contiguous raw observed bytes coalesced into a single region row
/// so display text always stays compact inside inline response budgets.
const MAX_COALESCED_RAW_BYTES: u64 = 16;

/// ISA decoders supported by the static worklist analyzer.
///
/// New ISAs plug in here as their `decode_facts` implementations land.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Isa {
    M68k,
    Z80,
    Sh2,
}

/// The first instruction of a byte window, for any [`Isa`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Decoded<'a> {
    pub bytes: &'a [u8],
    /// Listing text.
    pub instruction: String,
    /// An operand is a distance from the PC.
    pub relative: bool,
}

impl Isa {
    /// Resolve a producer's declared ISA string or debugger CPU name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        let lower = name.trim().to_ascii_lowercase();
        match lower.as_str() {
            "m68000" | "m68k" | "68000" | "mc68000" => Some(Self::M68k),
            "z80" | "zilog z80" => Some(Self::Z80),
            "sh2" | "sh-2" | "sh7604" => Some(Self::Sh2),
            _ => None,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::M68k => "m68000",
            Self::Z80 => "z80",
            Self::Sh2 => "sh2",
        }
    }

    /// Decoder of the shared row listing. The SH-2 has its own
    /// ([`listing::sh2`]), because a delay slot changes how a row reads.
    #[must_use]
    pub const fn listing_cpu(self) -> Option<Cpu> {
        match self {
            Self::M68k => Some(Cpu::M68k),
            Self::Z80 => Some(Cpu::Z80),
            Self::Sh2 => None,
        }
    }

    /// Minimum instruction start alignment in logical address units.
    #[must_use]
    pub const fn alignment(self) -> u64 {
        match self {
            Self::M68k | Self::Sh2 => 2,
            Self::Z80 => 1,
        }
    }

    #[must_use]
    pub const fn bus_mask(self) -> u32 {
        match self.listing_cpu() {
            Some(cpu) => cpu.mask(),
            None => u32::MAX,
        }
    }

    fn decode_facts(self, pc: u32, bytes: &[u8]) -> Result<InstructionFacts, Unresolved> {
        match self.listing_cpu() {
            Some(cpu) => listing::decode_facts(cpu, pc, bytes),
            None => sh2::facts(pc, bytes),
        }
    }

    /// Decode one instruction. `None` means that the window ends too early or
    /// that the listing has no text for it. An undefined SH-2 opcode reads as
    /// a `.word`.
    #[must_use]
    pub fn decode(self, pc: u32, bytes: &[u8]) -> Option<Decoded<'_>> {
        if let Some(cpu) = self.listing_cpu() {
            return listing::decode(cpu, pc, bytes).map(|row| Decoded {
                bytes: row.bytes,
                instruction: row.instruction,
                relative: row.relative_target.is_some(),
            });
        }
        let bytes = bytes.get(..2)?;
        let word = u16::from_be_bytes([bytes[0], bytes[1]]);
        Some(Decoded {
            bytes,
            instruction: listing::sh2::instruction(pc, word),
            relative: listing::sh2::pc_relative(word),
        })
    }
}

/// ADR-0085 §5 evidence classification.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Evidence {
    Observed,
    StaticReachable,
    TableCandidate,
    CallbackCandidate,
    User,
    Unknown,
}

impl Evidence {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Observed => "observed",
            Self::StaticReachable => "static_reachable",
            Self::TableCandidate => "table_candidate",
            Self::CallbackCandidate => "callback_candidate",
            Self::User => "user",
            Self::Unknown => "unknown",
        }
    }
}

impl Ord for Evidence {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl PartialOrd for Evidence {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// ADR-0085 region kind.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegionKind {
    Code,
    Data,
    Table,
    Unknown,
}

impl RegionKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Code => "code",
            Self::Data => "data",
            Self::Table => "table",
            Self::Unknown => "unknown",
        }
    }
}

impl Ord for RegionKind {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl PartialOrd for RegionKind {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// ADR-0085 directed xref kind.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum XrefKind {
    Branch,
    Call,
    Return,
    Fallthrough,
    Read,
    Write,
    Pointer,
    Callback,
}

impl XrefKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Branch => "branch",
            Self::Call => "call",
            Self::Return => "return",
            Self::Fallthrough => "fallthrough",
            Self::Read => "read",
            Self::Write => "write",
            Self::Pointer => "pointer",
            Self::Callback => "callback",
        }
    }

    #[must_use]
    pub const fn from_observed_edge(kind: EdgeKind) -> Self {
        match kind {
            EdgeKind::Call | EdgeKind::Interrupt | EdgeKind::Exception => Self::Call,
            EdgeKind::Jump | EdgeKind::Branch => Self::Branch,
            EdgeKind::Fallthrough => Self::Fallthrough,
            EdgeKind::Return | EdgeKind::ReturnMismatch => Self::Return,
        }
    }
}

impl Ord for XrefKind {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl PartialOrd for XrefKind {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// ADR-0085 §8 loss reason.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LossReason {
    Overflow,
    Unmapped,
    Unavailable,
    Unsupported,
    Ambiguous,
    Budget,
}

impl LossReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Overflow => "overflow",
            Self::Unmapped => "unmapped",
            Self::Unavailable => "unavailable",
            Self::Unsupported => "unsupported",
            Self::Ambiguous => "ambiguous",
            Self::Budget => "budget",
        }
    }
}

impl Ord for LossReason {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl PartialOrd for LossReason {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// ADR-0085 §8 loss unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LossUnit {
    Fragment,
    Byte,
    Range,
    Region,
    Xref,
    Symbol,
    Image,
    Plane,
}

impl LossUnit {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fragment => "fragment",
            Self::Byte => "byte",
            Self::Range => "range",
            Self::Region => "region",
            Self::Xref => "xref",
            Self::Symbol => "symbol",
            Self::Image => "image",
            Self::Plane => "plane",
        }
    }
}

impl Ord for LossUnit {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl PartialOrd for LossUnit {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Logical alias in ADR-0085 §6 sort order (`mapping_revision`, `index`, `lane`).
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct LogicalAlias {
    pub mapping_revision: u64,
    pub index: u64,
    pub lane: u8,
}

/// Contiguous linear mapping window within one frozen image (ADR-0086 §1).
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct MappingWindow {
    pub producer: ProducerId,
    pub store: StoreId,
    pub generation: u64,
    pub mapping_revision: Option<u64>,
    /// Inclusive logical start in producer address units.
    pub logical_start: u64,
    /// Exclusive logical end in producer address units.
    pub logical_end: u64,
    /// Physical byte offset in `(store, generation)` matching `logical_start`.
    pub physical_start: u64,
    /// Bytes per logical address unit.
    pub unit: NonZeroU8,
}

impl MappingWindow {
    /// Build a window from an ADR-0086 [`LocationScope`], using its occurrence
    /// ordinal as the image generation.
    #[must_use]
    pub const fn from_scope(scope: LocationScope, mapping_revision: Option<u64>) -> Self {
        Self::from_scope_with_generation(scope, scope.occurrence().ordinal, mapping_revision)
    }

    /// Build a window from an ADR-0086 [`LocationScope`] with an explicit
    /// snapshot generation key.
    #[must_use]
    pub const fn from_scope_with_generation(
        scope: LocationScope,
        generation: u64,
        mapping_revision: Option<u64>,
    ) -> Self {
        let logical = scope.logical();
        Self {
            producer: scope.plane().producer,
            store: scope.plane().store,
            generation,
            mapping_revision,
            logical_start: logical.start,
            logical_end: logical.end,
            physical_start: scope.physical_start(),
            unit: scope.unit(),
        }
    }

    /// Exclusive physical byte end of this window.
    #[must_use]
    pub fn physical_end(self) -> Option<u64> {
        let units = self.logical_end.checked_sub(self.logical_start)?;
        if units == 0 {
            return None;
        }
        let bytes = units.checked_mul(u64::from(self.unit.get()))?;
        self.physical_start.checked_add(bytes)
    }

    #[must_use]
    pub const fn contains_logical(self, logical: u64) -> bool {
        logical >= self.logical_start && logical < self.logical_end
    }

    #[must_use]
    pub fn logical_to_physical(self, logical: u64) -> Option<u64> {
        if !self.contains_logical(logical) {
            return None;
        }
        let delta = logical - self.logical_start;
        let bytes = delta.checked_mul(u64::from(self.unit.get()))?;
        self.physical_start.checked_add(bytes)
    }

    #[must_use]
    pub fn physical_to_logical(self, physical: u64) -> Option<(u64, u8)> {
        let end = self.physical_end()?;
        if physical < self.physical_start || physical >= end {
            return None;
        }
        let byte_delta = physical - self.physical_start;
        let unit = u64::from(self.unit.get());
        let index = self.logical_start.checked_add(byte_delta / unit)?;
        let lane = u8::try_from(byte_delta % unit).ok()?;
        Some((index, lane))
    }

    #[must_use]
    pub fn logical_alias(self, physical: u64) -> Option<LogicalAlias> {
        let mapping_revision = self.mapping_revision?;
        let (index, lane) = self.physical_to_logical(physical)?;
        Some(LogicalAlias {
            mapping_revision,
            index,
            lane,
        })
    }
}

/// Kind of observed physical byte claim supplied by frozen capture evidence.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ObservedClaimKind {
    Opcode,
    /// Execution is known, but its mapping cannot seed linear decoding.
    PhysicalOpcode,
    Operand,
    DataRead,
    DataWrite,
}

/// One observed physical byte span from frozen evidence.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ObservedClaim {
    pub producer: ProducerId,
    pub store: StoreId,
    pub generation: u64,
    /// Half-open physical byte range `[start, end)`.
    pub start: u64,
    pub end: u64,
    pub logical: Option<LogicalAlias>,
    pub kind: ObservedClaimKind,
    pub hits: Option<u64>,
}

/// An observed control-flow transition from RE-CORE-07 (`ObservedEdge`), paired
/// with snapshot generation and mapping revision metadata.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ObservedTransition {
    pub edge: ObservedEdge,
    pub origin_generation: u64,
    pub origin_mapping_revision: Option<u64>,
    pub destination_generation: u64,
    pub destination_mapping_revision: Option<u64>,
}

impl ObservedTransition {
    #[must_use]
    pub const fn from_edge(edge: ObservedEdge, mapping_revision: Option<u64>) -> Self {
        Self {
            origin_generation: edge.key.origin.scope().occurrence().ordinal,
            origin_mapping_revision: mapping_revision,
            destination_generation: edge.key.destination.scope().occurrence().ordinal,
            destination_mapping_revision: mapping_revision,
            edge,
        }
    }
}

/// Provenance of an explicit worklist seed.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum SeedProvenance {
    /// A mapped architectural entry point, without execution evidence.
    Board,
    Observed,
    User,
}

impl SeedProvenance {
    #[must_use]
    pub const fn evidence(self) -> Evidence {
        match self {
            Self::Board => Evidence::StaticReachable,
            Self::Observed => Evidence::Observed,
            Self::User => Evidence::User,
        }
    }
}

/// One explicit entry root for static worklist exploration.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Seed {
    pub producer: ProducerId,
    pub store: StoreId,
    pub generation: u64,
    pub offset: u64,
    pub logical: Option<LogicalAlias>,
    pub provenance: SeedProvenance,
}

/// Explicit deterministic resource bounds for worklist analysis.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AnalysisLimits {
    pub max_instructions: usize,
    pub max_regions: usize,
    pub max_xrefs: usize,
    pub max_worklist: usize,
    pub max_instruction_bytes: usize,
}

impl Default for AnalysisLimits {
    fn default() -> Self {
        Self {
            max_instructions: DEFAULT_MAX_INSTRUCTIONS,
            max_regions: DEFAULT_MAX_REGIONS,
            max_xrefs: DEFAULT_MAX_XREFS,
            max_worklist: DEFAULT_MAX_WORKLIST,
            max_instruction_bytes: DEFAULT_MAX_INSTRUCTION_BYTES,
        }
    }
}

impl AnalysisLimits {
    /// Clamp limits to the hard upper bounds so callers cannot cause unbounded work.
    #[must_use]
    pub fn clamped(self) -> Self {
        Self {
            max_instructions: self.max_instructions.min(MAX_INSTRUCTIONS_CAP),
            max_regions: self.max_regions.min(MAX_REGIONS_CAP),
            max_xrefs: self.max_xrefs.min(MAX_XREFS_CAP),
            max_worklist: self.max_worklist.min(MAX_WORKLIST_CAP),
            max_instruction_bytes: self
                .max_instruction_bytes
                .clamp(1, MAX_INSTRUCTION_BYTES_CAP),
        }
    }
}

/// Optional scope restricting which observed roots seed static traversal.
/// Observed claims outside the filter remain preserved verbatim in the output
/// without producing spurious losses.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SeedFilter {
    pub producer: Option<ProducerId>,
    pub store: Option<StoreId>,
    pub generation: Option<u64>,
    pub window: Option<(u64, u64)>,
}

impl SeedFilter {
    #[must_use]
    pub fn matches_point(
        self,
        producer: ProducerId,
        store: StoreId,
        generation: u64,
        offset: u64,
    ) -> bool {
        self.producer.is_none_or(|p| p == producer)
            && self.store.is_none_or(|s| s == store)
            && self.generation.is_none_or(|g| g == generation)
            && self
                .window
                .is_none_or(|(lo, hi)| lo <= offset && offset < hi)
    }
}

/// Frozen inputs to one deterministic analysis pass.
pub struct AnalysisInput<'a> {
    pub producers: &'a [ProducerDescriptor],
    pub stores: &'a [StoreDescriptor],
    pub planes: &'a [EvidencePlane],
    pub images: &'a [EvidenceImage],
    pub windows: &'a [MappingWindow],
    pub observed_claims: &'a [ObservedClaim],
    pub observed_edges: &'a [ObservedTransition],
    pub seeds: &'a [Seed],
    pub seed_filter: Option<SeedFilter>,
    pub limits: AnalysisLimits,
}

/// Physical interval + optional logical alias of an analyzed region.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct AnalyzedLocation {
    pub producer: ProducerId,
    pub store: StoreId,
    pub generation: u64,
    pub start: u64,
    pub end: u64,
    pub logical: Option<LogicalAlias>,
}

/// One region in the analyzed graph, ordered per ADR-0085 §6.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AnalyzedRegion {
    pub id: u64,
    pub location: AnalyzedLocation,
    pub kind: RegionKind,
    pub evidence: Evidence,
    pub label: Option<String>,
    pub text: Option<String>,
}

/// Endpoint of a directed xref (region start + repeated generation).
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct XrefEndpoint {
    pub region: u64,
    pub generation: u64,
}

/// One directed cross-reference in the analyzed graph, ordered per ADR-0085 §6.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AnalyzedXref {
    pub from: XrefEndpoint,
    pub to: XrefEndpoint,
    pub kind: XrefKind,
    pub evidence: Evidence,
    /// Present only for observed xrefs with non-saturated counts.
    pub hits: Option<u64>,
}

/// Deterministic summary statistics and truncation/budget flags.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct AnalysisStats {
    pub seeds_accepted: u64,
    pub seeds_rejected: u64,
    pub instructions_decoded: u64,
    pub observed_regions: u64,
    pub inferred_regions: u64,
    pub user_regions: u64,
    pub observed_xrefs: u64,
    pub inferred_xrefs: u64,
    pub overlapping_instructions: u64,
    pub truncated: bool,
    pub hit_instruction_limit: bool,
    pub hit_region_limit: bool,
    pub hit_xref_limit: bool,
    pub hit_worklist_limit: bool,
}

/// Output of one deterministic bounded analysis pass.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AnalysisResult {
    pub regions: Vec<AnalyzedRegion>,
    pub xrefs: Vec<AnalyzedXref>,
    pub losses: BTreeMap<(LossReason, LossUnit), u64>,
    pub stats: AnalysisStats,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct WorkKey {
    producer: ProducerId,
    store: StoreId,
    generation: u64,
    offset: u64,
    logical_rev: Option<u64>,
    logical_pc: u64,
    window_idx: usize,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct VisitedKey {
    producer: ProducerId,
    store: StoreId,
    generation: u64,
    offset: u64,
    logical_rev: Option<u64>,
    logical_pc: u64,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct PointKey {
    producer: ProducerId,
    store: StoreId,
    generation: u64,
    offset: u64,
    logical: Option<LogicalAlias>,
}

type RawByteKey = PointKey;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct ObservedByteRoles {
    opcode: bool,
    operand: bool,
    data: DataRoles,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct DataRoles {
    read: bool,
    write: bool,
}

#[derive(Clone, Debug)]
struct DecodedInsn {
    point: PointKey,
    byte_len: u64,
    text: Option<String>,
    seed_user: bool,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct PendingXref {
    from: PointKey,
    to: PointKey,
    kind: XrefKind,
    evidence: Evidence,
    /// Required minimum span if the target needs a newly synthesized data/unknown region.
    target_width: u64,
    /// Target kind if synthesized.
    target_kind: RegionKind,
    hits: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct RegionDraft {
    location: AnalyzedLocation,
    kind: RegionKind,
    evidence: Evidence,
    label: Option<String>,
    text: Option<String>,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct RegionSortKey<'a> {
    producer: ProducerId,
    store: StoreId,
    generation: u64,
    start: u64,
    end: u64,
    logical: Option<LogicalAlias>,
    kind: RegionKind,
    evidence: Evidence,
    label: Option<&'a str>,
    text: Option<&'a str>,
}

impl RegionDraft {
    fn sort_key(&self) -> RegionSortKey<'_> {
        RegionSortKey {
            producer: self.location.producer,
            store: self.location.store,
            generation: self.location.generation,
            start: self.location.start,
            end: self.location.end,
            logical: self.location.logical,
            kind: self.kind,
            evidence: self.evidence,
            label: self.label.as_deref(),
            text: self.text.as_deref(),
        }
    }
}

type ObservedXrefMap = BTreeMap<(u64, u64, XrefKind), (u64, u64, Option<u64>)>;
type InferredXrefMap = BTreeMap<(u64, u64, XrefKind, Evidence), (u64, u64)>;

enum TargetLookup {
    Resolved {
        window_idx: usize,
        point: PointKey,
        logical_pc: u64,
    },
    Unmapped,
    Ambiguous,
}

struct Context<'a> {
    producers: BTreeMap<ProducerId, ProducerDescriptor>,
    stores: BTreeMap<StoreId, StoreDescriptor>,
    planes: BTreeSet<EvidencePlane>,
    images: BTreeMap<(StoreId, u64), &'a EvidenceImage>,
    mapped_pieces: ObservedExtents<'a>,
    /// Static control flow stays inside a sparse installation.
    isolated: bool,
    windows: Vec<MappingWindow>,
    /// Indices into `windows` grouped by `(producer, mapping_revision)`.
    windows_by_rev: BTreeMap<(ProducerId, Option<u64>), Vec<usize>>,
    losses: BTreeMap<(LossReason, LossUnit), u64>,
    stats: AnalysisStats,
    limits: AnalysisLimits,
}

impl<'a> Context<'a> {
    fn new(input: &AnalysisInput<'a>, pieces: &ObservedExtents<'a>, isolated: bool) -> Self {
        let mut producers = BTreeMap::new();
        for &p in input.producers {
            producers.insert(p.id, p);
        }
        let mut stores = BTreeMap::new();
        for &s in input.stores {
            stores.insert(s.id, s);
        }
        let planes: BTreeSet<_> = input.planes.iter().copied().collect();
        let mut images = BTreeMap::new();
        for img in input.images {
            images.insert((img.store, img.generation), img);
        }

        let mut ctx = Self {
            producers,
            stores,
            planes,
            images,
            // A sparse installation needs a supplied mapping. An observed
            // edge alone does not authorize decoding the rest of the piece.
            mapped_pieces: input
                .windows
                .iter()
                .filter_map(|w| {
                    let key = (w.store, w.generation);
                    Some((key, *pieces.get(&key)?))
                })
                .collect(),
            isolated,
            windows: Vec::new(),
            windows_by_rev: BTreeMap::new(),
            losses: BTreeMap::new(),
            stats: AnalysisStats::default(),
            limits: input.limits.clamped(),
        };

        let mut unique_windows = BTreeSet::new();
        for &w in input.windows {
            if ctx.validate_window(w) {
                unique_windows.insert(w);
            } else {
                ctx.add_loss(LossReason::Unmapped, LossUnit::Plane, 1);
            }
        }
        for t in input.observed_edges {
            for (scope, generation, rev) in [
                (
                    t.edge.key.origin.scope(),
                    t.origin_generation,
                    t.origin_mapping_revision,
                ),
                (
                    t.edge.key.destination.scope(),
                    t.destination_generation,
                    t.destination_mapping_revision,
                ),
            ] {
                let w = MappingWindow::from_scope_with_generation(scope, generation, rev);
                // A sampled endpoint can prove just one byte. A matching
                // wider window already covers it and permits full decoding.
                let covered = input.windows.iter().any(|outer| {
                    outer.producer == w.producer
                        && outer.store == w.store
                        && outer.generation == w.generation
                        && outer.mapping_revision == w.mapping_revision
                        && outer.logical_end >= w.logical_end
                        && outer.logical_to_physical(w.logical_start) == Some(w.physical_start)
                        && ctx.validate_window(*outer)
                });
                if !covered
                    && ctx.images.contains_key(&(w.store, w.generation))
                    && ctx.validate_window(w)
                {
                    unique_windows.insert(w);
                }
            }
        }
        ctx.windows = unique_windows.into_iter().collect();
        for (idx, w) in ctx.windows.iter().enumerate() {
            ctx.windows_by_rev
                .entry((w.producer, w.mapping_revision))
                .or_default()
                .push(idx);
        }
        ctx
    }

    fn add_loss(&mut self, reason: LossReason, unit: LossUnit, count: u64) {
        if count == 0 {
            return;
        }
        let entry = self.losses.entry((reason, unit)).or_insert(0);
        *entry = entry.saturating_add(count);
    }

    fn validate_window(&self, w: MappingWindow) -> bool {
        let Some(producer) = self.producers.get(&w.producer) else {
            return false;
        };
        if producer.unit != w.unit {
            return false;
        }
        if !self.planes.contains(&EvidencePlane {
            producer: w.producer,
            store: w.store,
        }) {
            return false;
        }
        let Some(store) = self.stores.get(&w.store) else {
            return false;
        };
        let Some((base, bytes)) =
            observed_bytes_at(self, &self.mapped_pieces, w.store, w.generation)
        else {
            return false;
        };
        let Some(phys_end) = w.physical_end() else {
            return false;
        };
        w.physical_start >= base
            && phys_end <= store.byte_len
            && phys_end - base <= bytes.len() as u64
    }

    fn producer_isa(&self, producer_id: ProducerId) -> Option<Isa> {
        let producer = self.producers.get(&producer_id)?;
        if producer.unit.get() != 1 {
            return None;
        }
        match producer.kind {
            ProducerKind::Cpu { isa } => Isa::from_name(isa),
            ProducerKind::Dma | ProducerKind::Device => None,
        }
    }

    fn image_bytes(&self, store: StoreId, generation: u64) -> Option<&'a [u8]> {
        self.images.get(&(store, generation)).map(|img| &*img.bytes)
    }

    fn label_at(&self, store: StoreId, generation: u64, offset: u64) -> Option<String> {
        let img = self.images.get(&(store, generation))?;
        let idx = img
            .labels
            .binary_search_by_key(&offset, |label| label.0)
            .ok()?;
        Some(img.labels[idx].1.clone())
    }

    /// Find the unique window covering a physical point (matching any logical alias).
    fn find_window_for_point(&self, point: PointKey) -> Result<usize, LossReason> {
        let mut matched: Option<usize> = None;
        // Each sampled instruction can have its own revision. Narrow the
        // sorted windows before testing aliases, even for long-running loops.
        let key = |w: &MappingWindow| {
            (
                w.producer,
                w.store,
                w.generation,
                point.logical.and(w.mapping_revision),
            )
        };
        let wanted = (
            point.producer,
            point.store,
            point.generation,
            point.logical.map(|a| a.mapping_revision),
        );
        let first = self.windows.partition_point(|w| key(w) < wanted);
        for (idx, w) in self.windows.iter().enumerate().skip(first) {
            if key(w) != wanted {
                break;
            }
            let Some((logical_idx, lane)) = w.physical_to_logical(point.offset) else {
                continue;
            };
            if let Some(alias) = point.logical {
                if w.mapping_revision != Some(alias.mapping_revision)
                    || logical_idx != alias.index
                    || lane != alias.lane
                {
                    continue;
                }
            }
            if matched.is_some() {
                return Err(LossReason::Ambiguous);
            }
            matched = Some(idx);
        }
        matched.ok_or(LossReason::Unmapped)
    }

    /// Two retained installations need not have been in memory together, even
    /// when one revision maps both.
    fn leaves_installation(&self, from: &MappingWindow, to: &MappingWindow) -> bool {
        let key = |w: &MappingWindow| (w.store, w.generation);
        key(from) != key(to)
            && [from, to]
                .into_iter()
                .all(|w| !self.images.contains_key(&key(w)))
    }

    /// Resolve a logical target PC within the current window's mapping revision.
    fn resolve_target(
        &self,
        current_window_idx: usize,
        target_pc: u64,
        require_same_window: bool,
    ) -> TargetLookup {
        let current = self.windows[current_window_idx];
        if require_same_window || current.mapping_revision.is_none() {
            let Some(offset) = current.logical_to_physical(target_pc) else {
                return TargetLookup::Unmapped;
            };
            let logical = current
                .mapping_revision
                .map(|mapping_revision| LogicalAlias {
                    mapping_revision,
                    index: target_pc,
                    lane: 0,
                });
            return TargetLookup::Resolved {
                window_idx: current_window_idx,
                point: PointKey {
                    producer: current.producer,
                    store: current.store,
                    generation: current.generation,
                    offset,
                    logical,
                },
                logical_pc: target_pc,
            };
        }

        let Some(indices) = self
            .windows_by_rev
            .get(&(current.producer, current.mapping_revision))
        else {
            return TargetLookup::Unmapped;
        };

        let mut resolved: Option<(usize, PointKey)> = None;
        for &idx in indices {
            let w = self.windows[idx];
            if self.isolated && self.leaves_installation(&current, &w) {
                continue;
            }
            let Some(offset) = w.logical_to_physical(target_pc) else {
                continue;
            };
            let logical = w.mapping_revision.map(|mapping_revision| LogicalAlias {
                mapping_revision,
                index: target_pc,
                lane: 0,
            });
            let point = PointKey {
                producer: w.producer,
                store: w.store,
                generation: w.generation,
                offset,
                logical,
            };
            if let Some((_, existing)) = resolved {
                if existing != point {
                    return TargetLookup::Ambiguous;
                }
            } else {
                resolved = Some((idx, point));
            }
        }
        match resolved {
            Some((window_idx, point)) => TargetLookup::Resolved {
                window_idx,
                point,
                logical_pc: target_pc,
            },
            None => TargetLookup::Unmapped,
        }
    }
}

fn width_bytes(width: Width) -> u64 {
    match width {
        Width::Byte => 1,
        Width::Word => 2,
        Width::Long => 4,
    }
}

fn hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        use core::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Run one deterministic, bounded worklist analysis pass on frozen inputs.
#[must_use]
pub fn analyze(input: &AnalysisInput<'_>) -> AnalysisResult {
    analyze_with_extents(input, &ObservedExtents::new(), false)
}

/// Frozen fragments keyed by store and installation, with their physical base.
/// Static instruction decoding requires a supplied window entirely inside
/// the installation. Table recovery still requires a complete image.
pub type ObservedExtents<'a> = BTreeMap<(StoreId, u64), (u64, &'a [u8])>;

fn observed_bytes_at<'a>(
    ctx: &Context<'a>,
    pieces: &ObservedExtents<'a>,
    store: StoreId,
    generation: u64,
) -> Option<(u64, &'a [u8])> {
    let key = (store, generation);
    if let Some(&image) = ctx.images.get(&key) {
        return Some((0, &image.bytes));
    }
    let &(base, bytes) = pieces.get(&key)?;
    let end = base.checked_add(bytes.len() as u64)?;
    (end <= ctx.stores.get(&store)?.byte_len).then_some((base, bytes))
}

fn observed_byte(
    ctx: &Context<'_>,
    pieces: &ObservedExtents<'_>,
    store: StoreId,
    generation: u64,
    offset: u64,
) -> Option<u8> {
    let (base, bytes) = observed_bytes_at(ctx, pieces, store, generation)?;
    bytes
        .get(usize::try_from(offset.checked_sub(base)?).ok()?)
        .copied()
}

/// Analyze complete images and preserve observed regions and links in sparse installations.
/// With `isolated`, a static target that only another sparse installation
/// covers is an unmapped loss.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn analyze_with_extents<'a>(
    input: &AnalysisInput<'a>,
    pieces: &ObservedExtents<'a>,
    isolated: bool,
) -> AnalysisResult {
    let mut ctx = Context::new(input, pieces, isolated);

    // 1. Collect observed byte claims (immutable, never overwritten/downgraded).
    let mut observed_bytes: BTreeMap<RawByteKey, ObservedByteRoles> = BTreeMap::new();
    let mut observed_roots: BTreeSet<PointKey> = BTreeSet::new();
    let mut missing_images: BTreeSet<(StoreId, u64)> = BTreeSet::new();

    for claim in input.observed_claims {
        let Some(producer) = ctx.producers.get(&claim.producer) else {
            ctx.add_loss(LossReason::Unmapped, LossUnit::Region, 1);
            continue;
        };
        if !ctx.planes.contains(&EvidencePlane {
            producer: claim.producer,
            store: claim.store,
        }) {
            ctx.add_loss(LossReason::Unmapped, LossUnit::Region, 1);
            continue;
        }
        let Some((base, bytes)) = observed_bytes_at(&ctx, pieces, claim.store, claim.generation)
        else {
            if missing_images.insert((claim.store, claim.generation)) {
                ctx.add_loss(LossReason::Unavailable, LossUnit::Image, 1);
            }
            ctx.add_loss(LossReason::Unavailable, LossUnit::Region, 1);
            continue;
        };
        if claim.start < base || claim.start >= claim.end || claim.end - base > bytes.len() as u64 {
            ctx.add_loss(LossReason::Unmapped, LossUnit::Region, 1);
            continue;
        }
        let unit = u64::from(producer.unit.get());
        if claim.logical.is_some_and(|l| u64::from(l.lane) >= unit) {
            ctx.add_loss(LossReason::Unmapped, LossUnit::Region, 1);
            continue;
        }

        for offset in claim.start..claim.end {
            let delta = offset - claim.start;
            let logical = claim.logical.and_then(|base| {
                let total_lane = u64::from(base.lane).checked_add(delta)?;
                let index = base.index.checked_add(total_lane / unit)?;
                let lane = u8::try_from(total_lane % unit).ok()?;
                Some(LogicalAlias {
                    mapping_revision: base.mapping_revision,
                    index,
                    lane,
                })
            });
            let key = RawByteKey {
                producer: claim.producer,
                store: claim.store,
                generation: claim.generation,
                offset,
                logical,
            };
            let entry = observed_bytes.entry(key).or_default();
            match claim.kind {
                ObservedClaimKind::Opcode => {
                    entry.opcode = true;
                    if offset == claim.start {
                        observed_roots.insert(PointKey {
                            producer: claim.producer,
                            store: claim.store,
                            generation: claim.generation,
                            offset,
                            logical,
                        });
                    }
                }
                ObservedClaimKind::PhysicalOpcode => {
                    // A window from another observation of this image could
                    // fetch different operands. Keep the raw code claim only.
                    if !entry.opcode
                        && offset == claim.start
                        && input.seed_filter.is_none_or(|f| {
                            f.matches_point(key.producer, key.store, key.generation, offset)
                        })
                    {
                        ctx.add_loss(LossReason::Unsupported, LossUnit::Region, 1);
                    }
                    entry.opcode = true;
                }
                ObservedClaimKind::Operand => entry.operand = true,
                ObservedClaimKind::DataRead => entry.data.read = true,
                ObservedClaimKind::DataWrite => entry.data.write = true,
            }
        }
    }

    // 2. Collect observed control-flow edges (RE-CORE-07) and their observed endpoints.
    let mut observed_xrefs_raw: Vec<PendingXref> = Vec::new();
    let mut observed_edge_points: BTreeSet<PointKey> = BTreeSet::new();

    for t in input.observed_edges {
        let origin = t.edge.key.origin;
        let dest = t.edge.key.destination;
        let origin_plane = origin.scope().plane();
        let dest_plane = dest.scope().plane();

        let valid_origin = ctx.planes.contains(&origin_plane)
            && observed_byte(
                &ctx,
                pieces,
                origin_plane.store,
                t.origin_generation,
                origin.physical_offset(),
            )
            .is_some();
        let valid_dest = ctx.planes.contains(&dest_plane)
            && observed_byte(
                &ctx,
                pieces,
                dest_plane.store,
                t.destination_generation,
                dest.physical_offset(),
            )
            .is_some();

        if !valid_origin || !valid_dest {
            ctx.add_loss(LossReason::Unavailable, LossUnit::Xref, 1);
            continue;
        }

        let from = PointKey {
            producer: origin_plane.producer,
            store: origin_plane.store,
            generation: t.origin_generation,
            offset: origin.physical_offset(),
            logical: t
                .origin_mapping_revision
                .map(|mapping_revision| LogicalAlias {
                    mapping_revision,
                    index: origin.logical(),
                    lane: 0,
                }),
        };
        let to = PointKey {
            producer: dest_plane.producer,
            store: dest_plane.store,
            generation: t.destination_generation,
            offset: dest.physical_offset(),
            logical: t
                .destination_mapping_revision
                .map(|mapping_revision| LogicalAlias {
                    mapping_revision,
                    index: dest.logical(),
                    lane: 0,
                }),
        };

        let hits = if t.edge.saturated || t.edge.count == 0 {
            None
        } else {
            Some(t.edge.count)
        };

        observed_edge_points.insert(from);
        observed_edge_points.insert(to);
        observed_roots.insert(from);
        observed_roots.insert(to);
        observed_xrefs_raw.push(PendingXref {
            from,
            to,
            kind: XrefKind::from_observed_edge(t.edge.key.kind),
            evidence: Evidence::Observed,
            target_width: 1,
            target_kind: RegionKind::Code,
            hits,
        });
    }

    let mut recovery = recovery::Recovery::new(&observed_bytes);
    for edge in &observed_xrefs_raw {
        recovery.observe(edge);
    }

    // 3. Build deterministic worklist from observed roots + explicit seeds.
    let mut worklist: BTreeSet<WorkKey> = BTreeSet::new();
    let mut user_roots: BTreeSet<PointKey> = BTreeSet::new();
    let mut unsupported_producers: BTreeSet<ProducerId> = BTreeSet::new();

    let mut enqueue_seed = |ctx: &mut Context<'a>,
                            worklist: &mut BTreeSet<WorkKey>,
                            point: PointKey,
                            is_explicit_seed: bool,
                            is_user: bool| {
        if !ctx.planes.contains(&EvidencePlane {
            producer: point.producer,
            store: point.store,
        }) || observed_byte(
            ctx,
            &ctx.mapped_pieces,
            point.store,
            point.generation,
            point.offset,
        )
        .is_none()
        {
            if is_explicit_seed {
                ctx.stats.seeds_rejected += 1;
            }
            ctx.add_loss(LossReason::Unavailable, LossUnit::Region, 1);
            return;
        }
        let Some(isa) = ctx.producer_isa(point.producer) else {
            if is_explicit_seed {
                ctx.stats.seeds_rejected += 1;
            }
            if unsupported_producers.insert(point.producer) {
                ctx.add_loss(LossReason::Unsupported, LossUnit::Plane, 1);
            }
            return;
        };
        let window_idx = match ctx.find_window_for_point(point) {
            Ok(idx) => idx,
            Err(reason) => {
                if is_explicit_seed {
                    ctx.stats.seeds_rejected += 1;
                }
                ctx.add_loss(reason, LossUnit::Region, 1);
                return;
            }
        };
        let w = ctx.windows[window_idx];
        let Some((logical_pc, lane)) = w.physical_to_logical(point.offset) else {
            if is_explicit_seed {
                ctx.stats.seeds_rejected += 1;
            }
            ctx.add_loss(LossReason::Unmapped, LossUnit::Region, 1);
            return;
        };
        if lane != 0 || logical_pc % isa.alignment() != 0 || logical_pc > u64::from(isa.bus_mask())
        {
            if is_explicit_seed {
                ctx.stats.seeds_rejected += 1;
            }
            ctx.add_loss(LossReason::Unsupported, LossUnit::Region, 1);
            return;
        }
        let canonical_point = PointKey {
            logical: w.logical_alias(point.offset),
            ..point
        };
        if is_user {
            user_roots.insert(canonical_point);
        }
        let item = WorkKey {
            producer: canonical_point.producer,
            store: canonical_point.store,
            generation: canonical_point.generation,
            offset: canonical_point.offset,
            logical_rev: w.mapping_revision,
            logical_pc,
            window_idx,
        };
        if !worklist.contains(&item) {
            if worklist.len() >= ctx.limits.max_worklist {
                ctx.stats.truncated = true;
                ctx.stats.hit_worklist_limit = true;
                ctx.add_loss(LossReason::Budget, LossUnit::Region, 1);
                if is_explicit_seed {
                    ctx.stats.seeds_rejected += 1;
                }
                return;
            }
            worklist.insert(item);
        }
        if is_explicit_seed {
            ctx.stats.seeds_accepted += 1;
        }
    };

    // Enqueue observed roots first (in canonical BTreeSet order), honoring any
    // optional `seed_filter` without generating spurious losses for excluded roots.
    for &point in &observed_roots {
        if !ctx.images.contains_key(&(point.store, point.generation))
            && !ctx
                .mapped_pieces
                .contains_key(&(point.store, point.generation))
        {
            continue;
        }
        if input.seed_filter.is_some_and(|f| {
            !f.matches_point(point.producer, point.store, point.generation, point.offset)
        }) {
            continue;
        }
        enqueue_seed(&mut ctx, &mut worklist, point, false, false);
    }

    // Enqueue explicit caller seeds in canonical sorted order.
    let mut sorted_seeds: Vec<Seed> = input.seeds.to_vec();
    sorted_seeds.sort();
    sorted_seeds.dedup();
    for seed in sorted_seeds {
        let point = PointKey {
            producer: seed.producer,
            store: seed.store,
            generation: seed.generation,
            offset: seed.offset,
            logical: seed.logical,
        };
        let is_user = seed.provenance == SeedProvenance::User;
        if seed.provenance == SeedProvenance::Observed {
            observed_roots.insert(point);
        }
        enqueue_seed(&mut ctx, &mut worklist, point, true, is_user);
    }

    // 4. Deterministic bounded worklist loop.
    let mut visited: BTreeSet<VisitedKey> = BTreeSet::new();
    let mut decoded: BTreeMap<PointKey, DecodedInsn> = BTreeMap::new();
    let mut static_xrefs: Vec<PendingXref> = Vec::new();

    let roots: BTreeSet<_> = worklist
        .iter()
        .map(|item| PointKey {
            producer: item.producer,
            store: item.store,
            generation: item.generation,
            offset: item.offset,
            logical: ctx.windows[item.window_idx].logical_alias(item.offset),
        })
        .collect();
    while let Some(item) = worklist.pop_first() {
        let vkey = VisitedKey {
            producer: item.producer,
            store: item.store,
            generation: item.generation,
            offset: item.offset,
            logical_rev: item.logical_rev,
            logical_pc: item.logical_pc,
        };
        if visited.contains(&vkey) {
            continue;
        }
        if ctx.stats.instructions_decoded >= ctx.limits.max_instructions as u64 {
            ctx.stats.truncated = true;
            ctx.stats.hit_instruction_limit = true;
            // Count this popped item plus every remaining item in the queue.
            ctx.add_loss(
                LossReason::Budget,
                LossUnit::Region,
                1 + worklist.len() as u64,
            );
            break;
        }
        visited.insert(vkey);

        let Some(isa) = ctx.producer_isa(item.producer) else {
            continue;
        };
        let w = ctx.windows[item.window_idx];
        let Some(window_phys_end) = w.physical_end() else {
            continue;
        };
        let Some((base, img_bytes)) =
            observed_bytes_at(&ctx, &ctx.mapped_pieces, item.store, item.generation)
        else {
            ctx.add_loss(LossReason::Unavailable, LossUnit::Image, 1);
            continue;
        };
        let avail_end = window_phys_end.min(base + img_bytes.len() as u64);
        if item.offset < base || item.offset >= avail_end {
            ctx.add_loss(LossReason::Unmapped, LossUnit::Region, 1);
            continue;
        }
        let Ok(start_usize) = usize::try_from(item.offset - base) else {
            ctx.add_loss(LossReason::Unmapped, LossUnit::Region, 1);
            continue;
        };
        let max_slice = usize::try_from(avail_end - item.offset)
            .unwrap_or(ctx.limits.max_instruction_bytes)
            .min(ctx.limits.max_instruction_bytes);
        let slice = &img_bytes[start_usize..start_usize + max_slice];
        let Ok(pc32) = u32::try_from(item.logical_pc) else {
            ctx.add_loss(LossReason::Unmapped, LossUnit::Region, 1);
            continue;
        };

        let facts = match isa.decode_facts(pc32, slice) {
            Ok(f) => f,
            Err(Unresolved::Truncated) => {
                ctx.add_loss(LossReason::Unavailable, LossUnit::Region, 1);
                continue;
            }
            Err(Unresolved::UnsupportedCpu) => {
                ctx.add_loss(LossReason::Unsupported, LossUnit::Plane, 1);
                continue;
            }
        };

        let byte_len = facts.byte_len as u64;
        if byte_len == 0
            || item
                .offset
                .checked_add(byte_len)
                .is_none_or(|e| e > avail_end)
        {
            ctx.add_loss(LossReason::Unavailable, LossUnit::Region, 1);
            continue;
        }

        let point = PointKey {
            producer: item.producer,
            store: item.store,
            generation: item.generation,
            offset: item.offset,
            logical: w.logical_alias(item.offset),
        };
        if isa == Isa::Z80 {
            if let Err(reason) = recovery::check_span(
                &ctx,
                item.window_idx,
                item.window_idx,
                item.logical_pc,
                byte_len,
            ) {
                ctx.add_loss(reason, LossUnit::Region, 1);
                continue;
            }
        }
        if recovery.overlaps(point, byte_len) && !roots.contains(&point) {
            ctx.add_loss(LossReason::Ambiguous, LossUnit::Region, 1);
            continue;
        }
        // An executed slot is observed like any other opcode. Its branch,
        // popped just before, already owns it unless something else enters it.
        if isa == Isa::Sh2
            && recovery.sh2_owned_slot(point, &static_xrefs)
            && !input.seeds.iter().any(|s| {
                s.provenance != SeedProvenance::Observed
                    && (s.producer, s.store, s.generation, s.offset)
                        == (point.producer, point.store, point.generation, point.offset)
            })
        {
            visited.remove(&vkey);
            continue;
        }
        let text = isa
            .decode(pc32, &slice[..facts.byte_len])
            .map(|row| row.instruction);
        let seed_user = user_roots.contains(&point);
        decoded.insert(
            point,
            DecodedInsn {
                point,
                byte_len,
                text,
                seed_user,
            },
        );
        ctx.stats.instructions_decoded += 1;

        let recovered = match isa {
            Isa::M68k => recovery.m68k_step(
                &mut ctx,
                item,
                point,
                &facts,
                u16::from_be_bytes([slice[0], slice[1]]),
            ),
            Isa::Z80 => recovery.z80_step(
                &mut ctx,
                item,
                point,
                &facts,
                &slice[..facts.byte_len],
                &decoded,
            ),
            Isa::Sh2 => recovery.sh2_step(
                &mut ctx,
                item,
                point,
                &facts,
                u16::from_be_bytes([slice[0], slice[1]]),
                &mut decoded,
            ),
        };
        static_xrefs.extend(recovered.xrefs);
        if recovered.barrier {
            continue;
        }

        // Helper to push a discovered control-flow successor.
        let follow_target = |ctx: &mut Context<'a>,
                             worklist: &mut BTreeSet<WorkKey>,
                             static_xrefs: &mut Vec<PendingXref>,
                             target_pc: u64,
                             (from, xref_kind, evidence): (PointKey, XrefKind, Evidence),
                             same_window_only: bool| {
            if target_pc % isa.alignment() != 0 {
                ctx.add_loss(LossReason::Unsupported, LossUnit::Xref, 1);
                return;
            }
            match ctx.resolve_target(item.window_idx, target_pc, same_window_only) {
                TargetLookup::Resolved {
                    window_idx,
                    point: to,
                    logical_pc,
                } => {
                    static_xrefs.push(PendingXref {
                        from,
                        to,
                        kind: xref_kind,
                        evidence,
                        target_width: 1,
                        target_kind: RegionKind::Code,
                        hits: None,
                    });
                    let next_w = ctx.windows[window_idx];
                    let next_vkey = VisitedKey {
                        producer: to.producer,
                        store: to.store,
                        generation: to.generation,
                        offset: to.offset,
                        logical_rev: next_w.mapping_revision,
                        logical_pc,
                    };
                    if !visited.contains(&next_vkey) {
                        let next_item = WorkKey {
                            producer: to.producer,
                            store: to.store,
                            generation: to.generation,
                            offset: to.offset,
                            logical_rev: next_w.mapping_revision,
                            logical_pc,
                            window_idx,
                        };
                        if !worklist.contains(&next_item) {
                            if worklist.len() >= ctx.limits.max_worklist {
                                ctx.stats.truncated = true;
                                ctx.stats.hit_worklist_limit = true;
                                ctx.add_loss(LossReason::Budget, LossUnit::Region, 1);
                            } else {
                                worklist.insert(next_item);
                            }
                        }
                    }
                }
                TargetLookup::Unmapped => {
                    ctx.add_loss(LossReason::Unmapped, LossUnit::Xref, 1);
                }
                TargetLookup::Ambiguous => {
                    ctx.add_loss(LossReason::Ambiguous, LossUnit::Xref, 1);
                }
            }
        };

        let follow_fallthrough =
            |ctx: &mut Context<'a>,
             worklist: &mut BTreeSet<WorkKey>,
             static_xrefs: &mut Vec<PendingXref>| {
                // Sequential fallthrough must stay contiguous within the same window
                // (never wrap around the CPU address space into an unrelated bank).
                let Some(next_logical) = item.logical_pc.checked_add(byte_len) else {
                    ctx.add_loss(LossReason::Unmapped, LossUnit::Xref, 1);
                    return;
                };
                if next_logical != u64::from(facts.next_pc)
                    || next_logical + u64::from(recovered.skip) > u64::from(isa.bus_mask())
                {
                    ctx.add_loss(LossReason::Unmapped, LossUnit::Xref, 1);
                    return;
                }
                follow_target(
                    ctx,
                    worklist,
                    static_xrefs,
                    next_logical + u64::from(recovered.skip),
                    (
                        recovered.delay.unwrap_or(point),
                        XrefKind::Fallthrough,
                        Evidence::StaticReachable,
                    ),
                    true,
                );
            };

        for (addr, evidence) in recovered.targets {
            let kind = if evidence == Evidence::CallbackCandidate {
                XrefKind::Callback
            } else if matches!(facts.control, ControlFlow::Return { .. }) {
                XrefKind::Return
            } else if matches!(facts.control, ControlFlow::Call { .. }) {
                XrefKind::Call
            } else {
                XrefKind::Branch
            };
            let (from, kind) = recovered.helper.unwrap_or((point, kind));
            follow_target(
                &mut ctx,
                &mut worklist,
                &mut static_xrefs,
                u64::from(addr),
                (from, kind, evidence),
                false,
            );
        }

        // Process structured control flow from RE-CORE-08.
        match facts.control {
            ControlFlow::Fallthrough => {
                follow_fallthrough(&mut ctx, &mut worklist, &mut static_xrefs);
            }
            ControlFlow::Branch {
                target,
                conditional,
            }
            | ControlFlow::Jump {
                target,
                conditional,
            } => {
                match target {
                    Target::Direct(addr) => {
                        follow_target(
                            &mut ctx,
                            &mut worklist,
                            &mut static_xrefs,
                            u64::from(addr),
                            (point, XrefKind::Branch, Evidence::StaticReachable),
                            false,
                        );
                    }
                    Target::Indirect if recovered.handled => {}
                    Target::Indirect | Target::AddressError(_) => {
                        ctx.add_loss(LossReason::Unsupported, LossUnit::Xref, 1);
                    }
                }
                if conditional {
                    follow_fallthrough(&mut ctx, &mut worklist, &mut static_xrefs);
                }
            }
            ControlFlow::Call { target, .. } => {
                match target {
                    Target::Direct(addr) => {
                        follow_target(
                            &mut ctx,
                            &mut worklist,
                            &mut static_xrefs,
                            u64::from(addr),
                            (point, XrefKind::Call, Evidence::StaticReachable),
                            false,
                        );
                    }
                    Target::Indirect if recovered.handled => {}
                    Target::Indirect | Target::AddressError(_) => {
                        ctx.add_loss(LossReason::Unsupported, LossUnit::Xref, 1);
                    }
                }
                // An inline dispatcher consumes the saved PC as a table base.
                if recovered.helper.is_none() {
                    follow_fallthrough(&mut ctx, &mut worklist, &mut static_xrefs);
                }
            }
            ControlFlow::Return { conditional } => {
                if conditional {
                    follow_fallthrough(&mut ctx, &mut worklist, &mut static_xrefs);
                }
            }
            ControlFlow::Trap { conditional, .. } => {
                if conditional {
                    // DIVU/DIVS/CHK/TRAPV continue normally on the non-trapping path.
                    follow_fallthrough(&mut ctx, &mut worklist, &mut static_xrefs);
                } else {
                    ctx.add_loss(LossReason::Unsupported, LossUnit::Xref, 1);
                }
            }
            ControlFlow::Vector(_) | ControlFlow::Stop => {
                // Hard static control-flow barriers.
            }
        }

        // Process static data/address operand xrefs from RE-CORE-08.
        for operand in &facts.operands {
            if operand.role == AccessRole::ControlTarget {
                continue;
            }
            let Some(addr) = operand.ea.address() else {
                continue;
            };
            let w_bytes = width_bytes(operand.width);
            match ctx.resolve_target(item.window_idx, u64::from(addr), false) {
                TargetLookup::Resolved { point: to, .. } => {
                    let push = |static_xrefs: &mut Vec<PendingXref>,
                                kind: XrefKind,
                                target_kind: RegionKind| {
                        static_xrefs.push(PendingXref {
                            from: point,
                            to,
                            kind,
                            evidence: Evidence::StaticReachable,
                            target_width: w_bytes,
                            target_kind,
                            hits: None,
                        });
                    };
                    match operand.role {
                        AccessRole::Read | AccessRole::Compare => {
                            push(&mut static_xrefs, XrefKind::Read, RegionKind::Data);
                        }
                        AccessRole::Write => {
                            push(&mut static_xrefs, XrefKind::Write, RegionKind::Data);
                        }
                        AccessRole::ReadModifyWrite => {
                            push(&mut static_xrefs, XrefKind::Read, RegionKind::Data);
                            push(&mut static_xrefs, XrefKind::Write, RegionKind::Data);
                        }
                        AccessRole::AddressAnchor => {
                            push(&mut static_xrefs, XrefKind::Pointer, RegionKind::Unknown);
                        }
                        AccessRole::ControlTarget => {}
                    }
                }
                TargetLookup::Unmapped => {
                    ctx.add_loss(LossReason::Unmapped, LossUnit::Xref, 1);
                }
                TargetLookup::Ambiguous => {
                    ctx.add_loss(LossReason::Ambiguous, LossUnit::Xref, 1);
                }
            }
        }
    }

    recovery.finish_z80(&mut ctx);
    recovery.correlate(&mut ctx, &mut static_xrefs);
    recovery.prune(&mut ctx, roots, &mut decoded, &mut static_xrefs);

    // 5. Detect overlapping decoded instructions deterministically.
    // Two instructions overlap when a decoded instruction starts strictly inside
    // another decoded instruction on the same (producer, store, generation).
    {
        let mut by_image: BTreeMap<(ProducerId, StoreId, u64), Vec<(u64, u64)>> = BTreeMap::new();
        for insn in decoded.values() {
            by_image
                .entry((insn.point.producer, insn.point.store, insn.point.generation))
                .or_default()
                .push((insn.point.offset, insn.point.offset + insn.byte_len));
        }
        for spans in by_image.values_mut() {
            spans.sort_unstable();
            spans.dedup();
            let mut max_end = 0u64;
            for &(start, end) in spans.iter() {
                if start < max_end {
                    ctx.stats.overlapping_instructions += 1;
                    ctx.add_loss(LossReason::Ambiguous, LossUnit::Region, 1);
                }
                if end > max_end {
                    max_end = end;
                }
            }
        }
    }

    // 6. Determine which decoded instructions are FULLY covered by observed code
    // bytes (so they stay Observed with mnemonic text and do not fabricate
    // Observed claims on any unobserved byte).
    let mut observed_covered_code_bytes: BTreeSet<RawByteKey> = BTreeSet::new();
    let mut fully_observed_insns: BTreeSet<PointKey> = BTreeSet::new();

    for (&point, insn) in &decoded {
        let Some(producer) = ctx.producers.get(&point.producer) else {
            continue;
        };
        let unit = u64::from(producer.unit.get());
        let mut all_observed = true;
        let mut keys = Vec::new();
        for delta in 0..insn.byte_len {
            let offset = point.offset + delta;
            let logical = point.logical.and_then(|base| {
                let total_lane = u64::from(base.lane).checked_add(delta)?;
                let index = base.index.checked_add(total_lane / unit)?;
                let lane = u8::try_from(total_lane % unit).ok()?;
                Some(LogicalAlias {
                    mapping_revision: base.mapping_revision,
                    index,
                    lane,
                })
            });
            let rkey = RawByteKey {
                producer: point.producer,
                store: point.store,
                generation: point.generation,
                offset,
                logical,
            };
            let is_obs_code = observed_bytes.get(&rkey).is_some_and(|roles| {
                if delta == 0 {
                    roles.opcode
                } else {
                    roles.opcode || roles.operand
                }
            });
            if !is_obs_code {
                all_observed = false;
                break;
            }
            keys.push(rkey);
        }
        if all_observed && !keys.is_empty() {
            fully_observed_insns.insert(point);
            for k in keys {
                observed_covered_code_bytes.insert(k);
            }
        }
    }

    // Collect every reference site, reference target, and label offset so coalesced
    // observed byte regions split cleanly at every endpoint and label (ADR-0085 §5).
    let mut split_offsets: BTreeSet<(StoreId, u64, u64)> = BTreeSet::new();
    for (&(store, generation), img) in &ctx.images {
        for &(at, _) in img.labels.iter() {
            split_offsets.insert((store, generation, at));
        }
    }
    for point in observed_edge_points
        .iter()
        .chain(decoded.keys())
        .chain(observed_xrefs_raw.iter().flat_map(|x| [&x.from, &x.to]))
        .chain(static_xrefs.iter().flat_map(|x| [&x.from, &x.to]))
    {
        split_offsets.insert((point.store, point.generation, point.offset));
    }

    // 7. Assemble region drafts: observed first (never dropped), then user/inferred
    // within `limits.max_regions`.
    let mut drafts: Vec<RegionDraft> = Vec::new();
    let mut observed_starts: BTreeSet<(PointKey, RegionKind)> = BTreeSet::new();

    // 7a. Fully-observed decoded instructions -> Observed Code regions with mnemonic text.
    for &point in &fully_observed_insns {
        let insn = &decoded[&point];
        let label = ctx.label_at(point.store, point.generation, point.offset);
        drafts.push(RegionDraft {
            location: AnalyzedLocation {
                producer: point.producer,
                store: point.store,
                generation: point.generation,
                start: point.offset,
                end: point.offset + insn.byte_len,
                logical: point.logical,
            },
            kind: RegionKind::Code,
            evidence: Evidence::Observed,
            label,
            text: insn.text.clone(),
        });
        observed_starts.insert((point, RegionKind::Code));
    }

    // 7b. Remaining observed code bytes (not covered by fully_observed_insns) and
    // ALL observed data bytes -> coalesced Observed regions split at endpoints/labels.
    let mut emit_raw_observed = |kind: RegionKind, bytes: &[(RawByteKey, u8)]| {
        let mut i = 0;
        while i < bytes.len() {
            let (first_key, _) = bytes[i];
            let unit = ctx
                .producers
                .get(&first_key.producer)
                .map_or(1u64, |p| u64::from(p.unit.get()));
            let mut end_idx = i + 1;
            let mut run_end = first_key.offset + 1;
            while end_idx < bytes.len() && (run_end - first_key.offset) < MAX_COALESCED_RAW_BYTES {
                let (next_key, _) = bytes[end_idx];
                if next_key.producer != first_key.producer
                    || next_key.store != first_key.store
                    || next_key.generation != first_key.generation
                    || next_key.offset != run_end
                    || split_offsets.contains(&(
                        next_key.store,
                        next_key.generation,
                        next_key.offset,
                    ))
                {
                    break;
                }
                let expected_logical = first_key.logical.and_then(|base| {
                    let delta = run_end - first_key.offset;
                    let total_lane = u64::from(base.lane).checked_add(delta)?;
                    let index = base.index.checked_add(total_lane / unit)?;
                    let lane = u8::try_from(total_lane % unit).ok()?;
                    Some(LogicalAlias {
                        mapping_revision: base.mapping_revision,
                        index,
                        lane,
                    })
                });
                if next_key.logical != expected_logical {
                    break;
                }
                run_end += 1;
                end_idx += 1;
            }
            let raw_slice: Vec<u8> = bytes[i..end_idx].iter().map(|&(_, b)| b).collect();
            let label = ctx.label_at(first_key.store, first_key.generation, first_key.offset);
            let point = PointKey {
                producer: first_key.producer,
                store: first_key.store,
                generation: first_key.generation,
                offset: first_key.offset,
                logical: first_key.logical,
            };
            drafts.push(RegionDraft {
                location: AnalyzedLocation {
                    producer: first_key.producer,
                    store: first_key.store,
                    generation: first_key.generation,
                    start: first_key.offset,
                    end: run_end,
                    logical: first_key.logical,
                },
                kind,
                evidence: Evidence::Observed,
                label,
                text: Some(hex_bytes(&raw_slice)),
            });
            observed_starts.insert((point, kind));
            i = end_idx;
        }
    };

    let mut raw_obs_code: Vec<(RawByteKey, u8)> = Vec::new();
    let mut raw_obs_data: Vec<(RawByteKey, u8)> = Vec::new();
    for (&rkey, roles) in &observed_bytes {
        let Some(byte) = observed_byte(&ctx, pieces, rkey.store, rkey.generation, rkey.offset)
        else {
            continue;
        };
        if (roles.opcode || roles.operand) && !observed_covered_code_bytes.contains(&rkey) {
            raw_obs_code.push((rkey, byte));
        }
        if roles.data.read || roles.data.write {
            raw_obs_data.push((rkey, byte));
        }
    }
    let sort_raw = |list: &mut Vec<(RawByteKey, u8)>| {
        list.sort_by_key(|&(k, _)| {
            (
                k.producer,
                k.store,
                k.generation,
                k.logical.map(|l| l.mapping_revision),
                k.offset,
                k.logical,
            )
        });
    };
    sort_raw(&mut raw_obs_code);
    sort_raw(&mut raw_obs_data);
    emit_raw_observed(RegionKind::Code, &raw_obs_code);
    emit_raw_observed(RegionKind::Data, &raw_obs_data);

    // 7c. Ensure every ObservedEdge endpoint starts an Observed Code region.
    for &point in &observed_edge_points {
        if observed_starts.contains(&(point, RegionKind::Code)) {
            continue;
        }
        let Some(byte) = observed_byte(&ctx, pieces, point.store, point.generation, point.offset)
        else {
            continue;
        };
        let label = ctx.label_at(point.store, point.generation, point.offset);
        drafts.push(RegionDraft {
            location: AnalyzedLocation {
                producer: point.producer,
                store: point.store,
                generation: point.generation,
                start: point.offset,
                end: point.offset + 1,
                logical: point.logical,
            },
            kind: RegionKind::Code,
            evidence: Evidence::Observed,
            label,
            text: Some(format!("{byte:02x}")),
        });
        observed_starts.insert((point, RegionKind::Code));
    }

    // Track all points that already have at least one region starting at them.
    let mut covered_starts: BTreeSet<PointKey> = observed_starts.iter().map(|&(p, _)| p).collect();

    // A table claim can coexist with observed reads of the same bytes.
    for (&point, &(kind, len)) in &recovery.spans {
        if drafts.len() >= ctx.limits.max_regions {
            ctx.stats.truncated = true;
            ctx.stats.hit_region_limit = true;
            ctx.add_loss(LossReason::Budget, LossUnit::Region, 1);
            continue;
        }
        let Some(bytes) = ctx.image_bytes(point.store, point.generation) else {
            continue;
        };
        let (Ok(start), Ok(end)) = (
            usize::try_from(point.offset),
            usize::try_from(point.offset + len),
        ) else {
            continue;
        };
        drafts.push(RegionDraft {
            location: AnalyzedLocation {
                producer: point.producer,
                store: point.store,
                generation: point.generation,
                start: point.offset,
                end: point.offset + len,
                logical: point.logical,
            },
            kind,
            evidence: Evidence::TableCandidate,
            label: ctx.label_at(point.store, point.generation, point.offset),
            text: Some(hex_bytes(&bytes[start..end])),
        });
        covered_starts.insert(point);
    }

    // 7d. Add non-observed decoded instructions (User or StaticReachable), respecting `max_regions`.
    for (&point, insn) in &decoded {
        if fully_observed_insns.contains(&point) {
            continue;
        }
        if drafts.len() >= ctx.limits.max_regions {
            ctx.stats.truncated = true;
            ctx.stats.hit_region_limit = true;
            ctx.add_loss(LossReason::Budget, LossUnit::Region, 1);
            continue;
        }
        let evidence = if insn.seed_user {
            Evidence::User
        } else {
            Evidence::StaticReachable
        };
        let label = ctx.label_at(point.store, point.generation, point.offset);
        drafts.push(RegionDraft {
            location: AnalyzedLocation {
                producer: point.producer,
                store: point.store,
                generation: point.generation,
                start: point.offset,
                end: point.offset + insn.byte_len,
                logical: point.logical,
            },
            kind: RegionKind::Code,
            evidence,
            label,
            text: insn.text.clone(),
        });
        covered_starts.insert(point);
    }

    // 7e. Synthesize StaticReachable data/unknown regions for static data/pointer xref targets
    // that do not already start an existing region.
    let mut synth_targets: BTreeMap<PointKey, (RegionKind, u64)> = BTreeMap::new();
    for xref in &static_xrefs {
        if xref.evidence == Evidence::StaticReachable
            && matches!(
                xref.kind,
                XrefKind::Read | XrefKind::Write | XrefKind::Pointer
            )
            && !covered_starts.contains(&xref.to)
        {
            synth_targets
                .entry(xref.to)
                .and_modify(|(kind, width)| {
                    if *kind == RegionKind::Unknown && xref.target_kind == RegionKind::Data {
                        *kind = RegionKind::Data;
                    }
                    if xref.target_width > *width {
                        *width = xref.target_width;
                    }
                })
                .or_insert((xref.target_kind, xref.target_width));
        }
    }

    for (point, (kind, width)) in synth_targets {
        if drafts.len() >= ctx.limits.max_regions {
            ctx.stats.truncated = true;
            ctx.stats.hit_region_limit = true;
            ctx.add_loss(LossReason::Budget, LossUnit::Region, 1);
            continue;
        }
        let Some(img_bytes) = ctx.image_bytes(point.store, point.generation) else {
            continue;
        };
        let max_len = (img_bytes.len() as u64).saturating_sub(point.offset);
        if max_len == 0 {
            continue;
        }
        let span_len = width.clamp(1, max_len.min(MAX_COALESCED_RAW_BYTES));
        let Ok(start_usize) = usize::try_from(point.offset) else {
            continue;
        };
        let len_usize = usize::try_from(span_len).unwrap_or(1);
        let label = ctx.label_at(point.store, point.generation, point.offset);
        drafts.push(RegionDraft {
            location: AnalyzedLocation {
                producer: point.producer,
                store: point.store,
                generation: point.generation,
                start: point.offset,
                end: point.offset + span_len,
                logical: point.logical,
            },
            kind,
            evidence: Evidence::StaticReachable,
            label,
            text: Some(hex_bytes(&img_bytes[start_usize..start_usize + len_usize])),
        });
        covered_starts.insert(point);
    }

    // 8. Canonical ADR-0085 §6 sort, dedup, and zero-based region ID assignment.
    drafts.sort_by(|a, b| a.sort_key().cmp(&b.sort_key()));
    drafts.dedup();

    let mut regions: Vec<AnalyzedRegion> = Vec::with_capacity(drafts.len());
    // Lookup tables from PointKey -> best region ID for xref endpoint binding.
    let mut observed_code_region: BTreeMap<PointKey, u64> = BTreeMap::new();
    let mut best_code_region: BTreeMap<PointKey, (u8, u64)> = BTreeMap::new();
    let mut table_region = BTreeMap::new();
    let mut best_any_region: BTreeMap<PointKey, (u8, u64)> = BTreeMap::new();

    let evidence_rank = |ev: Evidence| -> u8 {
        match ev {
            Evidence::Observed => 0,
            Evidence::User => 1,
            Evidence::StaticReachable => 2,
            Evidence::TableCandidate => 3,
            Evidence::CallbackCandidate => 4,
            Evidence::Unknown => 5,
        }
    };

    for (idx, draft) in drafts.into_iter().enumerate() {
        let id = idx as u64;
        match draft.evidence {
            Evidence::Observed => ctx.stats.observed_regions += 1,
            Evidence::User => ctx.stats.user_regions += 1,
            _ => ctx.stats.inferred_regions += 1,
        }
        let point = PointKey {
            producer: draft.location.producer,
            store: draft.location.store,
            generation: draft.location.generation,
            offset: draft.location.start,
            logical: draft.location.logical,
        };
        let rank = evidence_rank(draft.evidence);
        if draft.evidence == Evidence::TableCandidate {
            table_region.insert(point, id);
        }
        if draft.kind == RegionKind::Code {
            if draft.evidence == Evidence::Observed {
                observed_code_region.entry(point).or_insert(id);
            }
            best_code_region
                .entry(point)
                .and_modify(|(best_r, best_id)| {
                    if rank < *best_r {
                        *best_r = rank;
                        *best_id = id;
                    }
                })
                .or_insert((rank, id));
        }
        best_any_region
            .entry(point)
            .and_modify(|(best_r, best_id)| {
                if rank < *best_r {
                    *best_r = rank;
                    *best_id = id;
                }
            })
            .or_insert((rank, id));

        regions.push(AnalyzedRegion {
            id,
            location: draft.location,
            kind: draft.kind,
            evidence: draft.evidence,
            label: draft.label,
            text: draft.text,
        });
    }

    // 9. Resolve and deduplicate xrefs: observed first (never overwritten), then inferred.
    let mut observed_xref_map: ObservedXrefMap = BTreeMap::new();

    for pending in observed_xrefs_raw {
        let Some(&from_id) = observed_code_region.get(&pending.from) else {
            ctx.add_loss(LossReason::Unavailable, LossUnit::Xref, 1);
            continue;
        };
        let Some(&to_id) = observed_code_region.get(&pending.to) else {
            ctx.add_loss(LossReason::Unavailable, LossUnit::Xref, 1);
            continue;
        };
        observed_xref_map
            .entry((from_id, to_id, pending.kind))
            .and_modify(|(_, _, hits)| {
                *hits = match (*hits, pending.hits) {
                    (Some(a), Some(b)) => a.checked_add(b),
                    _ => None,
                };
            })
            .or_insert((pending.from.generation, pending.to.generation, pending.hits));
    }

    let mut inferred_xref_map: InferredXrefMap = BTreeMap::new();

    for pending in static_xrefs {
        let Some(&(_, from_id)) = best_code_region.get(&pending.from) else {
            ctx.add_loss(LossReason::Budget, LossUnit::Xref, 1);
            continue;
        };
        let to_id = if pending.target_kind == RegionKind::Code {
            best_code_region.get(&pending.to).map(|&(_, id)| id)
        } else if pending.evidence == Evidence::TableCandidate {
            table_region.get(&pending.to).copied()
        } else {
            best_any_region.get(&pending.to).map(|&(_, id)| id)
        };
        let Some(to_id) = to_id else {
            // Target was truncated by budget or failed to decode.
            if ctx.stats.truncated {
                ctx.add_loss(LossReason::Budget, LossUnit::Xref, 1);
            } else {
                ctx.add_loss(LossReason::Unavailable, LossUnit::Xref, 1);
            }
            continue;
        };
        // Never duplicate or downgrade an already-observed identical transition.
        if observed_xref_map.contains_key(&(from_id, to_id, pending.kind)) {
            continue;
        }
        inferred_xref_map.insert(
            (from_id, to_id, pending.kind, pending.evidence),
            (pending.from.generation, pending.to.generation),
        );
    }

    // Apply `limits.max_xrefs` deterministically: observed xrefs take strict priority
    // over inferred xrefs, then combine and sort in exact ADR-0085 §6 order.
    let mut xrefs: Vec<AnalyzedXref> = Vec::new();
    let mut admitted = 0usize;

    for ((from_id, to_id, kind), (from_gen, to_gen, hits)) in observed_xref_map {
        if admitted >= ctx.limits.max_xrefs {
            ctx.stats.truncated = true;
            ctx.stats.hit_xref_limit = true;
            ctx.add_loss(LossReason::Budget, LossUnit::Xref, 1);
            continue;
        }
        xrefs.push(AnalyzedXref {
            from: XrefEndpoint {
                region: from_id,
                generation: from_gen,
            },
            to: XrefEndpoint {
                region: to_id,
                generation: to_gen,
            },
            kind,
            evidence: Evidence::Observed,
            hits,
        });
        admitted += 1;
        ctx.stats.observed_xrefs += 1;
    }

    for ((from_id, to_id, kind, evidence), (from_gen, to_gen)) in inferred_xref_map {
        if admitted >= ctx.limits.max_xrefs {
            ctx.stats.truncated = true;
            ctx.stats.hit_xref_limit = true;
            ctx.add_loss(LossReason::Budget, LossUnit::Xref, 1);
            continue;
        }
        xrefs.push(AnalyzedXref {
            from: XrefEndpoint {
                region: from_id,
                generation: from_gen,
            },
            to: XrefEndpoint {
                region: to_id,
                generation: to_gen,
            },
            kind,
            evidence,
            hits: None,
        });
        admitted += 1;
        ctx.stats.inferred_xrefs += 1;
    }

    xrefs.sort_by(|a, b| {
        (a.from.region, a.to.region, a.kind, a.evidence).cmp(&(
            b.from.region,
            b.to.region,
            b.kind,
            b.evidence,
        ))
    });

    AnalysisResult {
        regions,
        xrefs,
        losses: ctx.losses,
        stats: ctx.stats,
    }
}
