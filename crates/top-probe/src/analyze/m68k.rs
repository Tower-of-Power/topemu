// SPDX-License-Identifier: MPL-2.0
//! Bounded 68000 idioms on a contiguous fallthrough path. The decoder owns
//! addressing and instruction lengths. Opcode masks distinguish operations
//! with identical operand roles (e.g. CMP vs AND). A bare indexed JMP adds
//! the index to the EA, it does not fetch a pointer.
//!
//! High confidence in EA and stack arithmetic (MC68000PRM, MOVE, LEA, JMP,
//! JSR, ADDQ, RTS; listing/m68k.rs:62-129,455-538). Table layout and object
//! identity remain hypotheses even when a destination was observed.

use super::{
    BTreeMap, BTreeSet, Context, ControlFlow, Evidence, InstructionFacts, LossReason, LossUnit,
    PendingXref, PointKey, RegionKind, Target, TargetLookup, Vec, Width, WorkKey, XrefKind,
    width_bytes,
};
use crate::flow::{EffectiveAddress as Ea, Index, Register, Update};

const MAX_ENTRIES: u32 = 256;
const MAX_PC: u32 = 0xff_ffff;

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct Slot(u16, i32);

fn slot(ea: Ea) -> Option<Slot> {
    match ea {
        Ea::Indirect {
            register: Register::Address(n),
            displacement,
            index: None,
            update: Update::None,
        } if n != 7 => Some(Slot(n, displacement)),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct Bound {
    index: Index,
    count: u32,
    stride: u32,
}

impl Bound {
    fn scaled(self, factor: u32) -> Option<Self> {
        let stride = self.stride.checked_mul(factor)?;
        let last = self.count.checked_sub(1)?.checked_mul(stride)?;
        let max = if self.index.width == Width::Word {
            0x7fff
        } else {
            0x7fff_ffff
        };
        (last <= max).then_some(Self { stride, ..self })
    }
}

#[derive(Clone, Copy)]
struct Table {
    load: PointKey,
    start: u32,
    width: Width,
    count: Option<u32>,
}

#[derive(Clone, Copy)]
enum Source {
    Table(Table),
    Slot(Slot),
    Address(u32),
}

#[derive(Clone, Copy, Default)]
struct Trace {
    compare: Option<Bound>,
    bound: Option<Bound>,
    address: Option<(u16, u32)>,
    installed: Option<(Slot, u32, PointKey)>,
    loaded: Option<(Register, Source)>,
}

impl Trace {
    fn indexed(self, ea: Ea) -> Option<(u32, Index)> {
        match ea {
            Ea::Relative {
                base,
                index: Some(index),
                ..
            } => Some((base, index)),
            Ea::Indirect {
                register: Register::Address(n),
                displacement,
                index: Some(index),
                update: Update::None,
            } => {
                let (_, base) = self.address.filter(|&(reg, _)| reg == n)?;
                Some((base.checked_add_signed(displacement)?, index))
            }
            _ => None,
        }
    }

    fn count(self, index: Index, stride: u32) -> Option<u32> {
        self.bound
            .filter(|b| b.index == index && b.stride == stride)
            .map(|b| b.count)
    }

    // Only propagate operations whose effects are fully accounted for.
    // Unknown writes, calls, alternate paths and register clobbers lose state.
    fn advance(mut self, op: u16, facts: &InstructionFacts, point: PointKey) -> Option<Self> {
        let r = op & 7;
        let d = (op >> 9) & 7;
        let first = facts.operands.first().map(|o| o.ea);
        let compare = self.compare.take();
        if let Some((Register::Address(n), Source::Slot(s))) = self.loaded {
            if s.0 == n {
                self.installed = None;
            }
        }
        match op {
            0x4e71 => {}
            _ if matches!(op & 0xfff8, 0x0c40 | 0x0c80 | 0x0240 | 0x0280) => {
                let Ea::Immediate(value) = first? else {
                    return None;
                };
                let index = Index {
                    register: Register::Data(r),
                    width: facts.operands[0].width,
                };
                self.bound = None;
                self.loaded = None;
                if op & 0xff00 == 0x0c00 {
                    self.compare = Some(Bound {
                        index,
                        count: value.checked_add(1)?,
                        stride: 1,
                    });
                } else {
                    // ANDI with contiguous set bits, optionally already scaled.
                    let stride = 1u32.checked_shl(value.trailing_zeros())?;
                    let count = (value / stride).checked_add(1)?;
                    if !count.is_power_of_two() {
                        return None;
                    }
                    self.bound = Bound {
                        index,
                        count,
                        stride,
                    }
                    .scaled(1);
                }
            }
            _ if matches!(op >> 8, 0x62 | 0x64) => {
                // Unsigned BHI / BCC rejects out-of-range values.
                let mut b = compare?;
                if op >> 8 == 0x64 {
                    b.count = b.count.checked_sub(1)?;
                }
                self.bound = b.scaled(1);
            }
            _ if (matches!(op & 0xf1f8, 0xd040 | 0xd080) && d == r)
                || matches!(op & 0xf1f8, 0xe148 | 0xe188) =>
            {
                let b = self.bound?;
                let width = if op & 0x80 == 0 {
                    Width::Word
                } else {
                    Width::Long
                };
                if b.index
                    != (Index {
                        register: Register::Data(r),
                        width,
                    })
                {
                    return None;
                }
                let shift = if op >> 12 == 0xd {
                    1
                } else if d == 0 {
                    8
                } else {
                    d
                };
                self.bound = b.scaled(1 << shift);
                self.loaded = None;
            }
            _ if op & 0xf1c0 == 0x41c0 => {
                let base = first?.address()?;
                self.address = Some((d, base));
                self.loaded = Some((Register::Address(d), Source::Address(base)));
                self.installed = self.installed.filter(|(s, _, _)| s.0 != d);
            }
            _ if matches!(op >> 12, 2 | 3) => return self.move_value(op, facts, point),
            _ => return None,
        }
        Some(self)
    }

    fn move_value(mut self, op: u16, facts: &InstructionFacts, point: PointKey) -> Option<Self> {
        let d = (op >> 9) & 7;
        let src = facts.operands.first()?.ea;
        let width = facts.operands[0].width;
        let mode = (op >> 6) & 7;
        if mode > 1 {
            if width != Width::Long {
                return None;
            }
            let dest = slot(facts.operands.get(1)?.ea)?;
            let addr = match src {
                Ea::Immediate(addr) => addr,
                Ea::Register(Register::Address(n)) => self.address.filter(|a| a.0 == n)?.1,
                _ => return None,
            };
            if addr > MAX_PC || addr & 1 != 0 {
                return None;
            }
            return Some(Self {
                installed: Some((dest, addr, point)),
                ..Self::default()
            });
        }
        let dest = if mode == 0 {
            Register::Data(d)
        } else {
            Register::Address(d)
        };
        let source = if let Some((start, index)) = self.indexed(src) {
            let stride = if width == Width::Long { 4 } else { 2 };
            Source::Table(Table {
                load: point,
                start,
                width,
                count: self.count(index, stride),
            })
        } else if mode == 1 && width == Width::Long {
            match src {
                Ea::Immediate(base) if base <= MAX_PC => Source::Address(base),
                _ => Source::Slot(slot(src)?),
            }
        } else {
            return None;
        };
        if mode == 1 {
            self.address = self.address.filter(|a| a.0 != d);
            if let Source::Address(base) = source {
                self.address = Some((d, base));
            }
        }
        self.loaded = Some((dest, source));
        self.bound = None;
        // Keep a matching install for this load only. MOVEA may
        // itself replace the object base.
        if !matches!(source, Source::Slot(_)) {
            self.installed = None;
        }
        Some(self)
    }
}

#[derive(Default)]
pub(super) struct Outcome {
    pub targets: Vec<(u32, Evidence)>,
    pub xrefs: Vec<PendingXref>,
    pub handled: bool,
    pub skip: u32,
}

fn reference(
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
    paths: BTreeMap<usize, (u64, Trace)>,
    pub spans: BTreeMap<PointKey, (RegionKind, u64)>,
    protected: BTreeSet<PointKey>,
    bytes: &'a BTreeMap<PointKey, super::ObservedByteRoles>,
    observed: BTreeMap<(PointKey, XrefKind), BTreeSet<PointKey>>,
    installs: BTreeMap<(usize, Slot, PointKey), Option<PointKey>>,
    dispatches: Vec<(usize, Slot, PointKey, XrefKind)>,
    entries: usize,
}

fn resolve(ctx: &Context<'_>, window: usize, pc: u32) -> Result<(usize, PointKey), LossReason> {
    if pc > MAX_PC || pc & 1 != 0 {
        return Err(LossReason::Ambiguous);
    }
    match ctx.resolve_target(window, u64::from(pc), false) {
        TargetLookup::Resolved {
            window_idx, point, ..
        } => {
            check_span(ctx, window, window_idx, u64::from(pc), 2)?;
            Ok((window_idx, point))
        }
        TargetLookup::Ambiguous => Err(LossReason::Ambiguous),
        TargetLookup::Unmapped => Err(LossReason::Unmapped),
    }
}

// A second mapping can start partway through an otherwise valid span.
fn check_span(
    ctx: &Context<'_>,
    origin: usize,
    window: usize,
    pc: u64,
    len: u64,
) -> Result<(), LossReason> {
    if pc + len > ctx.windows[window].logical_end || pc + len > u64::from(MAX_PC) + 1 {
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

fn byte(point: PointKey, delta: u64) -> PointKey {
    let mut next = point;
    next.offset += delta;
    if let Some(alias) = &mut next.logical {
        alias.index += delta;
    }
    next
}

impl<'a> Recovery<'a> {
    pub fn new(bytes: &'a BTreeMap<PointKey, super::ObservedByteRoles>) -> Self {
        Self {
            paths: BTreeMap::new(),
            spans: BTreeMap::new(),
            protected: BTreeSet::new(),
            bytes,
            observed: BTreeMap::new(),
            installs: BTreeMap::new(),
            dispatches: Vec::new(),
            entries: 0,
        }
    }

    pub fn observe(&mut self, edge: &PendingXref) {
        if matches!(edge.kind, XrefKind::Call | XrefKind::Branch) {
            self.observed
                .entry((edge.from, edge.kind))
                .or_default()
                .insert(edge.to);
        }
    }

    pub fn overlaps(&self, point: PointKey, len: u64) -> bool {
        (0..len).any(|n| self.protected.contains(&byte(point, n)))
    }

    fn protect(&mut self, point: PointKey, kind: RegionKind, len: u64) -> Result<(), LossReason> {
        if self.overlaps(point, len) && self.spans.get(&point) != Some(&(kind, len)) {
            return Err(LossReason::Ambiguous);
        }
        self.spans.insert(point, (kind, len));
        self.protected.extend((0..len).map(|n| byte(point, n)));
        Ok(())
    }

    pub fn step(
        &mut self,
        ctx: &mut Context<'_>,
        item: WorkKey,
        point: PointKey,
        facts: &InstructionFacts,
        op: u16,
    ) -> Outcome {
        let window = item.window_idx;
        let trace = self
            .paths
            .remove(&window)
            .filter(|p| p.0 == item.logical_pc)
            .map(|p| p.1)
            .unwrap_or_default();
        let mut out = Outcome::default();
        match facts.control {
            ControlFlow::Call {
                target: Target::Direct(pc),
                ..
            } => {
                if let Some(len) = inline_length(ctx, window, pc) {
                    out.skip = len;
                    let next = u64::from(facts.next_pc);
                    let start = byte(point, facts.byte_len as u64);
                    let span = if next <= item.logical_pc {
                        Err(LossReason::Unmapped)
                    } else {
                        check_span(ctx, window, window, next, u64::from(len))
                            .and_then(|()| self.protect(start, RegionKind::Data, u64::from(len)))
                    };
                    if let Err(reason) = span {
                        ctx.add_loss(reason, LossUnit::Region, 1);
                    } else {
                        out.xrefs.push(reference(
                            point,
                            start,
                            XrefKind::Pointer,
                            Evidence::TableCandidate,
                            RegionKind::Data,
                        ));
                    }
                }
            }
            ControlFlow::Call {
                target: Target::Indirect,
                ..
            }
            | ControlFlow::Jump {
                target: Target::Indirect,
                ..
            } => {
                let kind = if matches!(facts.control, ControlFlow::Call { .. }) {
                    XrefKind::Call
                } else {
                    XrefKind::Branch
                };
                if let Some(operand) = facts.operands.first() {
                    let site = Site {
                        window,
                        point,
                        kind,
                    };
                    if let Err(reason) = self.dispatch(ctx, site, trace, operand.ea, &mut out) {
                        ctx.add_loss(reason, LossUnit::Xref, 1);
                    }
                    out.handled = true;
                }
            }
            ControlFlow::Fallthrough
            | ControlFlow::Branch {
                conditional: true, ..
            } => {
                if let Some(next) = trace.advance(op, facts, point) {
                    if let Some((slot, addr, site)) = next.installed {
                        if site == point {
                            if let Ok((_, to)) = resolve(ctx, window, addr) {
                                self.installs
                                    .entry((window, slot, to))
                                    .and_modify(|p| *p = None)
                                    .or_insert(Some(site));
                            }
                        }
                    }
                    self.paths.insert(window, (u64::from(facts.next_pc), next));
                }
            }
            _ => {}
        }
        out
    }

    fn dispatch(
        &mut self,
        ctx: &mut Context<'_>,
        site: Site,
        trace: Trace,
        ea: Ea,
        out: &mut Outcome,
    ) -> Result<(), LossReason> {
        if let Some((base, index)) = trace.indexed(ea) {
            if let Some((_, Source::Table(table))) = trace.loaded.filter(|p| p.0 == index.register)
            {
                if table.width != index.width {
                    return Err(LossReason::Ambiguous);
                }
                return self.table(ctx, site, table, Some(base), out);
            }
            // A scaled, bounded direct index selects executable stubs.
            let bound = trace
                .bound
                .filter(|b| b.index == index && b.stride & 1 == 0)
                .ok_or(LossReason::Ambiguous)?;
            for i in 0..self.allow(ctx, bound.count) {
                self.entries += 1;
                let target = base
                    .checked_add(i * bound.stride)
                    .ok_or(LossReason::Ambiguous)?;
                resolve(ctx, site.window, target)?;
                out.targets.push((target, Evidence::TableCandidate));
            }
            return Ok(());
        }
        let Slot(reg, 0) = slot(ea).ok_or(LossReason::Ambiguous)? else {
            return Err(LossReason::Ambiguous);
        };
        let (_, source) = trace
            .loaded
            .filter(|p| p.0 == Register::Address(reg))
            .ok_or(LossReason::Ambiguous)?;
        let addr = match source {
            Source::Table(table) if table.width == Width::Long => {
                return self.table(ctx, site, table, None, out);
            }
            Source::Table(_) => return Err(LossReason::Ambiguous),
            Source::Address(addr) => addr,
            Source::Slot(s) => {
                let Some((_, addr, install)) = trace.installed.filter(|p| p.0 == s) else {
                    self.dispatches
                        .push((site.window, s, site.point, site.kind));
                    return Ok(());
                };
                let (_, to) = resolve(ctx, site.window, addr)?;
                out.xrefs.push(reference(
                    install,
                    to,
                    XrefKind::Pointer,
                    Evidence::CallbackCandidate,
                    RegionKind::Code,
                ));
                addr
            }
        };
        resolve(ctx, site.window, addr)?;
        out.targets.push((addr, Evidence::CallbackCandidate));
        Ok(())
    }

    // Across distinct paths a matching displacement alone says nothing
    // about object identity. Require a unique install and a retained transfer
    // to that exact destination. Do this after traversal for either site order.
    pub fn correlate(&self, ctx: &mut Context<'_>, xrefs: &mut Vec<PendingXref>) {
        for &(window, slot, dispatch, kind) in &self.dispatches {
            let Some(destinations) = self.observed.get(&(dispatch, kind)) else {
                ctx.add_loss(LossReason::Ambiguous, LossUnit::Xref, 1);
                continue;
            };
            for &to in destinations {
                if let Some(&Some(install)) = self.installs.get(&(window, slot, to)) {
                    xrefs.push(reference(
                        install,
                        to,
                        XrefKind::Pointer,
                        Evidence::CallbackCandidate,
                        RegionKind::Code,
                    ));
                    xrefs.push(reference(
                        dispatch,
                        to,
                        XrefKind::Callback,
                        Evidence::CallbackCandidate,
                        RegionKind::Code,
                    ));
                } else {
                    ctx.add_loss(LossReason::Ambiguous, LossUnit::Xref, 1);
                }
            }
        }
    }

    // Share a global probe budget across all dispatches, including failures.
    fn allow(&self, ctx: &mut Context<'_>, count: u32) -> u32 {
        let remaining = ctx.limits.max_xrefs.saturating_sub(self.entries);
        let limit = MAX_ENTRIES.min(u32::try_from(remaining).unwrap_or(MAX_ENTRIES));
        if count > limit {
            ctx.stats.truncated = true;
            ctx.stats.hit_xref_limit = true;
            ctx.add_loss(LossReason::Budget, LossUnit::Xref, u64::from(count - limit));
        }
        count.min(limit)
    }

    fn table(
        &mut self,
        ctx: &mut Context<'_>,
        site: Site,
        table: Table,
        base: Option<u32>,
        out: &mut Outcome,
    ) -> Result<(), LossReason> {
        let width = width_bytes(table.width);
        let (window, first) = resolve(ctx, site.window, table.start)?;
        let bytes = ctx
            .image_bytes(first.store, first.generation)
            .ok_or(LossReason::Unavailable)?;
        let w = ctx.windows[window];
        let count = table.count.map_or(MAX_ENTRIES, |n| self.allow(ctx, n));
        let end = u64::from(table.start) + width * u64::from(table.count.unwrap_or(count));
        if table.count.is_some() && (end > w.logical_end || end > u64::from(MAX_PC) + 1) {
            return Err(LossReason::Ambiguous);
        }
        for i in 0..count {
            let delta = u64::from(i) * width;
            let pc = u64::from(table.start) + delta;
            if pc + width > w.logical_end || pc + width > u64::from(MAX_PC) + 1 {
                break;
            }
            let entry = byte(first, delta);
            // Without a guard require both a full data read and a matching
            // observed transfer. A visited destination alone is insufficient.
            if table.count.is_none() {
                if self.allow(ctx, 1) == 0 {
                    break;
                }
                if !(0..width).all(|n| {
                    self.bytes
                        .get(&byte(entry, n))
                        .is_some_and(|roles| roles.data.read)
                }) {
                    break;
                }
            }
            self.entries += 1;
            check_span(ctx, site.window, window, pc, width)?;
            let start = usize::try_from(entry.offset).map_err(|_| LossReason::Unavailable)?;
            let raw = &bytes[start..];
            let value = match table.width {
                Width::Word => i32::from(i16::from_be_bytes([raw[0], raw[1]])),
                Width::Long => i32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]),
                Width::Byte => return Err(LossReason::Unsupported),
            };
            let target = base
                .unwrap_or(0)
                .checked_add_signed(value)
                .ok_or(LossReason::Ambiguous)
                .and_then(|addr| resolve(ctx, site.window, addr).map(|(_, to)| (addr, to)));
            if table.count.is_none() {
                let (_, to) = target?;
                if !self
                    .observed
                    .get(&(site.point, site.kind))
                    .is_some_and(|s| s.contains(&to))
                {
                    break;
                }
            }
            self.protect(entry, RegionKind::Table, width)?;
            out.xrefs.push(reference(
                table.load,
                entry,
                XrefKind::Read,
                Evidence::TableCandidate,
                RegionKind::Table,
            ));
            let target = match target {
                Ok((addr, _)) => addr,
                Err(reason) => {
                    ctx.add_loss(reason, LossUnit::Xref, 1);
                    continue;
                }
            };
            if (u64::from(table.start)..end).contains(&u64::from(target)) && table.count.is_some() {
                ctx.add_loss(LossReason::Ambiguous, LossUnit::Xref, 1);
                continue;
            }
            out.targets.push((target, Evidence::TableCandidate));
        }
        if table.count.is_none() {
            return Err(LossReason::Ambiguous);
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Site {
    window: usize,
    point: PointKey,
    kind: XrefKind,
}

// An exact ADDQ.L #even,(SP); RTS changes the saved PC by this many bytes.
// Do not treat arbitrary data reads after a call as proof of a skipped span.
fn inline_length(ctx: &Context<'_>, window: usize, pc: u32) -> Option<u32> {
    let (callee, at) = resolve(ctx, window, pc).ok()?;
    check_span(ctx, window, callee, u64::from(pc), 4).ok()?;
    if ctx.limits.max_instruction_bytes < 2 {
        return None;
    }
    let bytes = ctx.image_bytes(at.store, at.generation)?;
    let start = usize::try_from(at.offset).ok()?;
    let [hi, 0x97, 0x4e, 0x75] = *bytes.get(start..start + 4)? else {
        return None;
    };
    if hi & 0xf1 != 0x50 {
        return None;
    }
    let amount = u32::from((hi >> 1) & 7);
    (amount & 1 == 0).then_some(if amount == 0 { 8 } else { amount })
}

impl Recovery<'_> {
    // A lower-address path can reach the bytes before a higher-address
    // dispatch proves the layout. Withdraw that speculative path, including
    // its descendants, while retaining independent roots and observations.
    pub fn prune(
        &mut self,
        ctx: &mut Context<'_>,
        mut roots: BTreeSet<PointKey>,
        decoded: &mut BTreeMap<PointKey, super::DecodedInsn>,
        xrefs: &mut Vec<PendingXref>,
    ) {
        if self.spans.is_empty() {
            return;
        }
        let mut blocked = BTreeSet::new();
        for (&point, insn) in decoded.iter() {
            if ctx.producer_isa(point.producer) == Some(super::Isa::M68k)
                && self.overlaps(point, insn.byte_len)
            {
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
