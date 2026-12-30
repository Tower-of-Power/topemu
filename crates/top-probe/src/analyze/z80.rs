// SPDX-License-Identifier: MPL-2.0
//! Bounded Z80 dispatch on a single contiguous path. High confidence in
//! instruction semantics (Zilog UM0080, LD, ADD, CP, JP, PUSH, POP, RET and
//! RST; listing/z80.rs:186-205,218-259,261-328). Table layout is inferred.
//! A scaled address selects code. Only two matching byte loads establish a
//! little-endian pointer. A call supplies an inline base only when the helper
//! consumes the saved PC and uses it for the indexed access.

use super::{
    BTreeMap, BTreeSet, Context, ControlFlow, DecodedInsn, Evidence, InstructionFacts, Isa,
    LossReason, LossUnit, PointKey, RegionKind, Target, TargetLookup, Vec, WorkKey, XrefKind,
    recovery::{MAX_ENTRIES, Outcome, Recovery, byte, check_span, reference},
};

#[derive(Clone, Copy, PartialEq)]
struct Index {
    // Do not combine independent indexes merely because their bounds agree.
    source: Option<u64>,
    count: Option<u32>,
    stride: u32,
}

impl Index {
    fn add(self, other: Self, max: u32) -> Option<Self> {
        if self.source != other.source || self.count != other.count {
            return None;
        }
        let stride = self.stride.checked_add(other.stride)?;
        if stride > 4 || self.count.is_some_and(|n| (n - 1) * stride > max) {
            return None;
        }
        Some(Self { stride, ..self })
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Address {
    base: u32,
    index: Index,
}

impl Address {
    fn offset(self, delta: i32) -> Option<Self> {
        let base = self.base.checked_add_signed(delta)?;
        (base <= 0xffff).then_some(Self { base, ..self })
    }
}

#[derive(Clone, Copy, Default)]
enum Byte {
    #[default]
    Unknown,
    Zero,
    Index(Index),
    Read(Address, PointKey),
}

#[derive(Clone, Copy)]
enum Word {
    Bytes(Byte, Byte), // high, low
    Base(u32),
    Offset(Index),
    Indexed(Address),
}

impl Default for Word {
    fn default() -> Self {
        Self::Bytes(Byte::Unknown, Byte::Unknown)
    }
}

impl Word {
    fn parts(self) -> (Byte, Byte) {
        match self {
            Self::Bytes(h, l) => (h, l),
            Self::Base(0) => (Byte::Zero, Byte::Zero),
            _ => (Byte::Unknown, Byte::Unknown),
        }
    }

    fn normalized(self) -> Self {
        match self {
            Self::Bytes(Byte::Zero, Byte::Index(index)) => Self::Offset(index),
            _ => self,
        }
    }

    fn add(self, other: Self) -> Option<Self> {
        match (self.normalized(), other.normalized()) {
            (Self::Base(base), Self::Offset(index)) | (Self::Offset(index), Self::Base(base)) => {
                Some(Self::Indexed(Address { base, index }))
            }
            (Self::Offset(a), Self::Offset(b)) => Some(Self::Offset(a.add(b, 0xffff)?)),
            (Self::Indexed(mut addr), Self::Offset(index)) => {
                addr.index = addr.index.add(index, 0xffff)?;
                Some(Self::Indexed(addr))
            }
            _ => None,
        }
    }

    fn address(self) -> Option<Address> {
        match self {
            Self::Indexed(addr) => Some(addr),
            _ => None,
        }
    }

    fn dispatch(self) -> Option<Table> {
        match self {
            Self::Bytes(Byte::Read(hi, _), Byte::Read(lo, load))
                if lo.index.stride == 2 && lo.offset(1) == Some(hi) =>
            {
                Some(Table {
                    addr: lo,
                    load: Some(load),
                })
            }
            Self::Indexed(addr) if (2..=4).contains(&addr.index.stride) => {
                Some(Table { addr, load: None })
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
struct Table {
    addr: Address,
    load: Option<PointKey>,
}

// Pair numbers match the Z80 register encoding. The index prefixes select
// IX or IY in place of HL, except for H/L alongside indexed memory operands.
const BC: usize = 0;
const DE: usize = 1;
const HL: usize = 2;
const IX: usize = 3;
const IY: usize = 4;
const A: u8 = 7;

#[derive(Default)]
struct Trace {
    pairs: [Word; 5],
    a: Byte,
    compare: Option<u8>,
    pushed: Option<Word>,
}

impl Trace {
    fn fresh() -> Self {
        Self {
            a: Byte::Index(Index {
                source: None,
                count: None,
                stride: 1,
            }),
            ..Self::default()
        }
    }

    fn get(&self, reg: u8) -> Byte {
        if reg == A {
            return self.a;
        }
        let (hi, lo) = self.pairs[usize::from(reg / 2)].parts();
        if reg & 1 == 0 { hi } else { lo }
    }

    fn put(&mut self, reg: u8, value: Byte) {
        if reg == A {
            self.a = value;
        } else {
            let pair = &mut self.pairs[usize::from(reg / 2)];
            let (hi, lo) = pair.parts();
            *pair = if reg & 1 == 0 {
                Word::Bytes(value, lo)
            } else {
                Word::Bytes(hi, value)
            };
        }
    }

    fn terminal(&self, bytes: &[u8]) -> Option<(Table, XrefKind)> {
        let word = match bytes {
            [0xe9] => self.pairs[HL],
            [0xdd, 0xe9] => self.pairs[IX],
            [0xfd, 0xe9] => self.pairs[IY],
            [0xc9] => return Some((self.pushed?.dispatch()?, XrefKind::Return)),
            _ => return None,
        };
        Some((word.dispatch()?, XrefKind::Branch))
    }

    // Only exact, decoder-delimited operations whose effects are modeled
    // survive. In particular a write to either half destroys a pair address.
    fn advance(&mut self, bytes: &[u8], point: PointKey) -> Option<()> {
        let compare = self.compare.take();
        let (pair, op) = match bytes {
            [0xdd, rest @ ..] => (IX, rest),
            [0xfd, rest @ ..] => (IY, rest),
            _ => (HL, bytes),
        };
        match op {
            [0x21, l, h] => self.pairs[pair] = Word::Base(u32::from(u16::from_le_bytes([*l, *h]))),
            [0x09] => self.pairs[pair] = self.pairs[pair].add(self.pairs[BC])?,
            [0x19] => self.pairs[pair] = self.pairs[pair].add(self.pairs[DE])?,
            [0x29] => self.pairs[pair] = self.pairs[pair].add(self.pairs[pair])?,
            [op @ (0x23 | 0x2b)] => {
                let delta = if *op == 0x23 { 1 } else { -1 };
                self.pairs[pair] = Word::Indexed(self.pairs[pair].address()?.offset(delta)?);
            }
            [0xe5] => self.pushed = Some(self.pairs[pair]),
            [0xe1] => self.pairs[pair] = self.pushed.take()?,
            [load, d] if pair != HL && load & 0xc7 == 0x46 && *load != 0x76 => {
                let addr = self.pairs[pair]
                    .address()?
                    .offset(i32::from(i8::from_ne_bytes([*d])))?;
                self.put((load >> 3) & 7, Byte::Read(addr, point));
            }
            _ if pair != HL => return None,
            [0x00] => {}
            [0xfe, n] if *n > 0 => self.compare = Some(*n),
            // Unsigned CP followed immediately by JR/JP/RET NC.
            [0x30, _] | [0xd2, _, _] | [0xd0] => {
                // CP may compare the scaled byte offset against the table
                // size. Only a power-of-two scale survives byte wrap intact.
                let end = u32::from(compare?);
                let (stride, prior) = match self.a {
                    Byte::Index(i) if i.count.is_some() || i.stride.is_power_of_two() => {
                        (i.stride, i.count)
                    }
                    Byte::Index(_) => return None,
                    _ => (1, None),
                };
                let count = end.div_ceil(stride);
                self.a = Byte::Index(Index {
                    source: Some(point.offset),
                    count: Some(prior.map_or(count, |n| n.min(count))),
                    stride,
                });
            }
            [0xe6, mask] if *mask != 0 => {
                let stride = 1 << mask.trailing_zeros();
                let count = u32::from(*mask) / stride + 1;
                if !count.is_power_of_two() {
                    return None;
                }
                self.a = Byte::Index(Index {
                    source: Some(point.offset),
                    count: Some(count),
                    stride,
                });
            }
            [op @ 0x80..=0x87] if *op != 0x86 => {
                let (Byte::Index(a), Byte::Index(b)) = (self.a, self.get(op & 7)) else {
                    return None;
                };
                self.a = Byte::Index(a.add(b, 255)?);
            }
            [op @ (0x01 | 0x11), l, h] => {
                self.pairs[usize::from(op >> 4)] =
                    Word::Base(u32::from(u16::from_le_bytes([*l, *h])));
            }
            [op, 0] if op & 0xc7 == 0x06 && *op != 0x36 => self.put((op >> 3) & 7, Byte::Zero),
            [op @ 0x40..=0x7f] if op & 0x38 != 0x30 => {
                let source = if op & 7 == 6 {
                    Byte::Read(self.pairs[HL].address()?, point)
                } else {
                    self.get(op & 7)
                };
                self.put((op >> 3) & 7, source);
            }
            [0xeb] => self.pairs.swap(DE, HL),
            [0xd5] => self.pushed = Some(self.pairs[DE]),
            [0xd1] => self.pairs[DE] = self.pushed.take()?,
            _ => return None,
        }
        Some(())
    }
}

#[derive(Default)]
pub(super) struct State {
    paths: BTreeMap<usize, (u64, Trace)>,
    // A lower-address helper can be visited before its caller.
    pending: BTreeMap<PointKey, Vec<(u32, Evidence)>>,
    unresolved: BTreeSet<PointKey>,
}

fn resolve(ctx: &Context<'_>, origin: usize, pc: u32) -> Result<(usize, PointKey), LossReason> {
    if pc > 0xffff {
        return Err(LossReason::Unmapped);
    }
    match ctx.resolve_target(origin, u64::from(pc), false) {
        TargetLookup::Resolved {
            window_idx, point, ..
        } => Ok((window_idx, point)),
        TargetLookup::Ambiguous => Err(LossReason::Ambiguous),
        TargetLookup::Unmapped => Err(LossReason::Unmapped),
    }
}

fn instruction<'a>(
    ctx: &Context<'a>,
    origin: usize,
    pc: u32,
) -> Option<(usize, PointKey, &'a [u8])> {
    let (window, point) = resolve(ctx, origin, pc).ok()?;
    let image = ctx.image_bytes(point.store, point.generation)?;
    let start = usize::try_from(point.offset).ok()?;
    let bytes = image.get(start..)?;
    let remaining = ctx.windows[window].logical_end.checked_sub(u64::from(pc))?;
    let limit = ctx
        .limits
        .max_instruction_bytes
        .min(usize::try_from(remaining).ok()?)
        .min(bytes.len());
    let facts = Isa::Z80.decode_facts(pc, &bytes[..limit]).ok()?;
    check_span(ctx, origin, window, u64::from(pc), facts.byte_len as u64).ok()?;
    Some((window, point, &bytes[..facts.byte_len]))
}

// Look ahead only for a short straight-line helper, optionally through a
// vector trampoline. Start with a single saved PC on the abstract stack.
// No other table base is allowed, even if numerically equal to the saved PC.
fn inline(
    ctx: &Context<'_>,
    origin: usize,
    mut pc: u32,
    next: u32,
    caller: &Trace,
) -> Option<(Table, PointKey, XrefKind)> {
    let mut trace = Trace::fresh();
    trace.a = caller.a;
    // The caller can prepare a zero-extended offset before the CALL.
    for (dest, source) in trace.pairs.iter_mut().zip(&caller.pairs) {
        if let offset @ Word::Offset(_) = source.normalized() {
            *dest = offset;
        }
    }
    let mut path = None;
    trace.pushed = Some(Word::Base(next));
    for n in 0..16 {
        let (window, point, bytes) = instruction(ctx, origin, pc)?;
        if path
            .replace(window)
            .is_some_and(|previous| previous != window)
        {
            return None;
        }
        if let (0, [0xc3, l, h]) = (n, bytes) {
            path = None;
            pc = u32::from(u16::from_le_bytes([*l, *h]));
            continue;
        }
        if let Some((table, kind)) = trace.terminal(bytes) {
            return (table.addr.base == next && table.load.is_some())
                .then_some((table, point, kind));
        }
        // A conditional exit before consuming the PC may return to it.
        if trace.pushed.is_some() && matches!(bytes, [0x30, _] | [0xd2, _, _] | [0xd0]) {
            return None;
        }
        if matches!(
            bytes,
            [0x01 | 0x11 | 0x21, _, _] | [0xdd | 0xfd, 0x21, _, _]
        ) {
            return None;
        }
        trace.advance(bytes, point)?;
        pc += u32::try_from(bytes.len()).ok()?;
    }
    None
}

impl Recovery<'_> {
    pub fn z80_step(
        &mut self,
        ctx: &mut Context<'_>,
        item: WorkKey,
        point: PointKey,
        facts: &InstructionFacts,
        bytes: &[u8],
        decoded: &BTreeMap<PointKey, DecodedInsn>,
    ) -> Outcome {
        let window = item.window_idx;
        let mut out = Outcome::default();
        let mut trace = self
            .z80
            .paths
            .remove(&window)
            .filter(|p| p.0 == item.logical_pc)
            .map_or_else(Trace::fresh, |p| p.1);
        if let Some(targets) = self.z80.pending.remove(&point) {
            out.targets = targets;
            out.handled = true;
            return out;
        }
        let (table, site, kind) = if let ControlFlow::Call {
            target: Target::Direct(pc),
            conditional: false,
        } = facts.control
        {
            if u64::from(facts.next_pc) <= item.logical_pc {
                return out;
            }
            let Some((table, site, kind)) = inline(ctx, window, pc, facts.next_pc, &trace) else {
                return out;
            };
            self.z80.unresolved.remove(&site);
            out.helper = Some((site, kind));
            (table, site, kind)
        } else if let Some((table, kind)) = trace.terminal(bytes) {
            (table, point, kind)
        } else {
            if matches!(
                facts.control,
                ControlFlow::Jump {
                    target: Target::Indirect,
                    ..
                }
            ) {
                self.z80.unresolved.insert(point);
                out.handled = true;
            } else if trace.advance(bytes, point).is_some() {
                self.z80
                    .paths
                    .insert(window, (u64::from(facts.next_pc), trace));
            }
            return out;
        };
        out.handled = true;
        if let Err(reason) = self.z80_table(ctx, window, (site, kind), table, &mut out) {
            ctx.add_loss(reason, LossUnit::Xref, 1);
        }
        // Claim the inline words immediately, but do not spend a worklist
        // slot on a destination before the helper itself has been reached.
        if out.helper.is_some() && !decoded.contains_key(&site) {
            self.z80
                .pending
                .entry(site)
                .or_default()
                .append(&mut out.targets);
        }
        out
    }

    pub fn finish_z80(&self, ctx: &mut Context<'_>) {
        let missing = self.z80.unresolved.len();
        ctx.add_loss(LossReason::Unsupported, LossUnit::Xref, missing as u64);
    }

    fn z80_table(
        &mut self,
        ctx: &mut Context<'_>,
        origin: usize,
        site: (PointKey, XrefKind),
        table: Table,
        out: &mut Outcome,
    ) -> Result<(), LossReason> {
        let Address {
            base,
            index: Index { stride, count, .. },
        } = table.addr;
        let (window, first) = resolve(ctx, origin, base)?;
        if out.helper.is_some() && window != origin {
            return Err(LossReason::Unmapped);
        }
        let bytes = ctx
            .image_bytes(first.store, first.generation)
            .ok_or(LossReason::Unavailable)?;
        let end = count.map(|n| base + n * stride);
        if let Some(end) = end {
            if end > 0x10000 || u64::from(end) > ctx.windows[window].logical_end {
                return Err(LossReason::Unmapped);
            }
        }
        let limit = count.map_or(MAX_ENTRIES, |n| self.allow(ctx, n));
        for i in 0..limit {
            let delta = i * stride;
            let pc = base + delta;
            if count.is_none() && self.allow(ctx, 1) == 0 {
                return Err(LossReason::Ambiguous);
            }
            self.entries += 1;
            check_span(ctx, origin, window, u64::from(pc), u64::from(stride))?;
            let entry = byte(first, u64::from(delta));
            if count.is_none()
                && table.load.is_some()
                && !(0..2).all(|n| {
                    self.bytes
                        .get(&byte(entry, n))
                        .is_some_and(|roles| roles.data.read)
                })
            {
                return Err(LossReason::Ambiguous);
            }
            let start = usize::try_from(entry.offset).map_err(|_| LossReason::Unavailable)?;
            let raw = &bytes[start..];
            let target = if table.load.is_some() {
                u32::from(u16::from_le_bytes([raw[0], raw[1]]))
            } else {
                // Slots are executable. The regular decoder follows their
                // direct targets and any CALL fallthrough from the slot PC.
                match (raw[0], stride) {
                    (0x18, 2..=4) | (0xc3 | 0xcd, 3..=4) => pc,
                    _ => return Err(LossReason::Ambiguous),
                }
            };
            let resolved = resolve(ctx, origin, target);
            if count.is_none() {
                let (_, to) = resolved?;
                if !self.observed.get(&site).is_some_and(|s| s.contains(&to)) {
                    return Err(LossReason::Ambiguous);
                }
            }
            if let Some(load) = table.load {
                self.protect(entry, RegionKind::Table, 2)?;
                out.xrefs.push(reference(
                    load,
                    entry,
                    XrefKind::Read,
                    Evidence::TableCandidate,
                    RegionKind::Table,
                ));
                if end.is_some_and(|end| (base..end).contains(&target)) {
                    ctx.add_loss(LossReason::Ambiguous, LossUnit::Xref, 1);
                    continue;
                }
            }
            if let Err(reason) = resolved {
                ctx.add_loss(reason, LossUnit::Xref, 1);
                continue;
            }
            out.targets.push((target, Evidence::TableCandidate));
        }
        if count.is_none() {
            // Exhausting the scan is a budget loss even when every inspected
            // entry was corroborated. Its actual extent is still unknown.
            Self::exhausted(ctx, 1);
            return Err(LossReason::Ambiguous);
        }
        Ok(())
    }
}
