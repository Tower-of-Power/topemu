// SPDX-License-Identifier: MPL-2.0
//! Common admission, provenance and code/data conflict handling for dispatches.

use super::{
    BTreeMap, BTreeSet, Context, DecodedInsn, Evidence, LossReason, LossUnit, ObservedByteRoles,
    PendingXref, PointKey, RegionKind, TargetLookup, Vec, XrefKind, m68k, sh2, z80,
};

pub(super) const MAX_ENTRIES: u32 = 256;

#[derive(Default)]
pub(super) struct Outcome {
    pub targets: Vec<(u32, Evidence)>,
    pub xrefs: Vec<PendingXref>,
    pub handled: bool,
    // A helper that consumes the return address dispatches from its own PC.
    pub helper: Option<(PointKey, XrefKind)>,
    pub skip: u32,
    /// Slot instruction of a delayed branch, from which execution continues.
    pub delay: Option<PointKey>,
    /// The instruction cannot complete, so nothing it names is reached.
    pub barrier: bool,
}

pub(super) fn reference(
    from: PointKey,
    to: PointKey,
    kind: XrefKind,
    evidence: Evidence,
    target_kind: RegionKind,
) -> PendingXref {
    PendingXref {
        from,
        to,
        kind,
        evidence,
        target_kind,
        target_width: 1,
        hits: None,
    }
}

pub(super) struct Recovery<'a> {
    pub m68k: m68k::State,
    pub z80: z80::State,
    pub sh2: sh2::State,
    pub spans: BTreeMap<PointKey, (RegionKind, u64)>,
    protected: BTreeSet<PointKey>,
    pub bytes: &'a BTreeMap<PointKey, ObservedByteRoles>,
    pub observed: BTreeMap<(PointKey, XrefKind), BTreeSet<PointKey>>,
    pub entries: usize,
}

// A second mapping can start partway through an otherwise valid span.
pub(super) fn check_span(
    ctx: &Context<'_>,
    origin: usize,
    window: usize,
    pc: u64,
    len: u64,
) -> Result<(), LossReason> {
    let isa = ctx
        .producer_isa(ctx.windows[origin].producer)
        .ok_or(LossReason::Unsupported)?;
    if pc + len > ctx.windows[window].logical_end || pc + len > u64::from(isa.bus_mask()) + 1 {
        return Err(LossReason::Unmapped);
    }
    for n in 0..len {
        if !matches!(ctx.resolve_target(origin, pc + n, false),
            TargetLookup::Resolved { window_idx, .. } if window_idx == window)
        {
            return Err(LossReason::Ambiguous);
        }
    }
    Ok(())
}

pub(super) fn byte(point: PointKey, delta: u64) -> PointKey {
    let mut next = point;
    next.offset += delta;
    if let Some(alias) = &mut next.logical {
        alias.index += delta;
    }
    next
}

impl<'a> Recovery<'a> {
    pub fn new(bytes: &'a BTreeMap<PointKey, ObservedByteRoles>) -> Self {
        Self {
            m68k: m68k::State::default(),
            z80: z80::State::default(),
            sh2: sh2::State::default(),
            spans: BTreeMap::new(),
            protected: BTreeSet::new(),
            bytes,
            observed: BTreeMap::new(),
            entries: 0,
        }
    }

    pub fn observe(&mut self, edge: &PendingXref) {
        if matches!(
            edge.kind,
            XrefKind::Call | XrefKind::Branch | XrefKind::Return
        ) {
            self.observed
                .entry((edge.from, edge.kind))
                .or_default()
                .insert(edge.to);
        }
    }

    pub fn overlaps(&self, point: PointKey, len: u64) -> bool {
        (0..len).any(|n| self.protected.contains(&byte(point, n)))
    }

    pub fn protect(
        &mut self,
        point: PointKey,
        kind: RegionKind,
        len: u64,
    ) -> Result<(), LossReason> {
        if self.overlaps(point, len) && self.spans.get(&point) != Some(&(kind, len)) {
            return Err(LossReason::Ambiguous);
        }
        self.spans.insert(point, (kind, len));
        self.protected.extend((0..len).map(|n| byte(point, n)));
        Ok(())
    }

    // Share a global probe budget across all dispatches, including failures.
    pub fn allow(&self, ctx: &mut Context<'_>, count: u32) -> u32 {
        let remaining = ctx.limits.max_xrefs.saturating_sub(self.entries);
        let limit = MAX_ENTRIES.min(u32::try_from(remaining).unwrap_or(MAX_ENTRIES));
        if count > limit {
            Self::exhausted(ctx, count - limit);
        }
        count.min(limit)
    }

    pub fn exhausted(ctx: &mut Context<'_>, count: u32) {
        ctx.stats.truncated = true;
        ctx.stats.hit_xref_limit = true;
        ctx.add_loss(LossReason::Budget, LossUnit::Xref, u64::from(count));
    }
}

impl Recovery<'_> {
    // A lower-address path can reach the bytes before a higher-address
    // dispatch proves the layout. Withdraw that speculative path, including
    // its descendants, while retaining independent roots and observations.
    pub fn prune(
        &mut self,
        ctx: &mut Context<'_>,
        mut roots: BTreeSet<PointKey>,
        decoded: &mut BTreeMap<PointKey, DecodedInsn>,
        xrefs: &mut Vec<PendingXref>,
    ) {
        if self.spans.is_empty() {
            return;
        }
        let mut blocked = BTreeSet::new();
        for (&point, insn) in decoded.iter() {
            if self.overlaps(point, insn.byte_len) {
                ctx.add_loss(LossReason::Ambiguous, LossUnit::Region, 1);
                if !roots.contains(&point) {
                    blocked.insert(point);
                }
            }
        }
        if blocked.is_empty() {
            return;
        }
        let mut edges = BTreeMap::<_, Vec<_>>::new();
        for x in xrefs.iter() {
            if x.target_kind == RegionKind::Code
                && x.kind != XrefKind::Pointer
                && !blocked.contains(&x.to)
            {
                edges.entry(x.from).or_default().push(x.to);
            }
        }
        let mut live = BTreeSet::new();
        while let Some(p) = roots.pop_first() {
            if live.insert(p) {
                if let Some(next) = edges.remove(&p) {
                    roots.extend(next);
                }
            }
        }
        decoded.retain(|p, _| live.contains(p));
        xrefs.retain(|x| {
            live.contains(&x.from) && (x.target_kind != RegionKind::Code || live.contains(&x.to))
        });
        let data: BTreeSet<_> = xrefs
            .iter()
            .filter(|x| x.evidence == Evidence::TableCandidate && x.target_kind != RegionKind::Code)
            .map(|x| x.to)
            .collect();
        self.spans.retain(|p, _| data.contains(p));
    }
}
