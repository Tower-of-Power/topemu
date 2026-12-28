// SPDX-License-Identifier: MPL-2.0
//! Bank- and function-aware SM83 profiler for Game Boy and Game Boy Color (`#832`).
//!
//! Host-only session metadata. Counts elapsed `GbTimebase` (`2^24 Hz`) ticks per
//! `(pc, bank)` and per `(function_entry, bank)` call frame, attributing `CALL`,
//! `RST`, `RET`, `RETI`, and interrupt handler dispatches accurately across ROM
//! and RAM bank switches.

use alloc::{collections::BTreeMap, vec, vec::Vec};
use core::cmp::Reverse;
use top_core::gb::{
    GbBankedAddress, GbMemoryRegion, GbObservedEvent, Sm83CycleKind, Sm83CycleRole,
};
use top_host_api::{
    MAX_PROFILE_FUNCTIONS, MAX_PROFILE_PCS, MAX_PROFILE_STACK_DEPTH, ProfileAddress, ProfileCost,
    ProfileCpu, ProfileFunction, ProfileLoss, ProfilePc, ProfilerView, Time,
};

use super::{call_paths::CallPaths, gb::SM83};

/// Bank identity included in [`ProfileAddress::bank`] for banked GB regions.
#[must_use]
pub(crate) const fn profile_bank(banked: GbBankedAddress) -> Option<u16> {
    match banked.region {
        GbMemoryRegion::Rom0
        | GbMemoryRegion::RomX
        | GbMemoryRegion::Vram
        | GbMemoryRegion::Sram
        | GbMemoryRegion::Wram0
        | GbMemoryRegion::WramX => Some(banked.bank),
        GbMemoryRegion::Boot
        | GbMemoryRegion::Oam
        | GbMemoryRegion::Unused
        | GbMemoryRegion::Io
        | GbMemoryRegion::Hram
        | GbMemoryRegion::Ie => None,
    }
}

#[must_use]
fn profile_address(banked: GbBankedAddress) -> ProfileAddress {
    ProfileAddress {
        context: None,
        pc: u32::from(banked.addr),
        bank: profile_bank(banked),
    }
}

const fn is_call_or_rst(opcode: u8) -> bool {
    matches!(
        opcode,
        0xcd | 0xc4 | 0xcc | 0xd4 | 0xdc | 0xc7 | 0xcf | 0xd7 | 0xdf | 0xe7 | 0xef | 0xf7 | 0xff
    )
}

const fn is_ret(opcode: u8) -> bool {
    matches!(opcode, 0xc9 | 0xd9 | 0xc0 | 0xc8 | 0xd0 | 0xd8)
}

const fn add_cost(cost: &mut ProfileCost, ticks: u64) {
    cost.executions = cost.executions.saturating_add(1);
    cost.ticks = cost.ticks.saturating_add(ticks);
}

#[derive(Clone, Copy, Debug)]
struct PendingInsn {
    at: u64,
    address: ProfileAddress,
    banked: GbBankedAddress,
    sp: u16,
    opcode: Option<u8>,
}

#[derive(Clone, Copy, Debug)]
struct CallFrame {
    entry: ProfileAddress,
    caller_sp: u16,
}

/// Opt-in per-function and per-bank Game Boy SM83 profiler.
pub(crate) struct GbProfiler {
    epoch: u64,
    through: Option<Time>,
    gaps: u64,
    last_debug_epoch: u64,
    pending: Option<PendingInsn>,
    pending_interrupt: Option<u16>,
    root: Option<ProfileAddress>,
    stack: Vec<CallFrame>,
    total: ProfileCost,
    pcs: BTreeMap<ProfileAddress, ProfileCost>,
    functions: BTreeMap<ProfileAddress, ProfileFunction>,
    /// The call tree: every retired instruction charged to its live chain.
    calls: CallPaths,
    loss: ProfileLoss,
    resets: u64,
}

impl GbProfiler {
    #[must_use]
    pub(crate) fn new(epoch: u64, debug_epoch: u64) -> Self {
        Self {
            epoch,
            through: None,
            gaps: 0,
            last_debug_epoch: debug_epoch,
            pending: None,
            pending_interrupt: None,
            root: None,
            stack: Vec::new(),
            total: ProfileCost::default(),
            pcs: BTreeMap::new(),
            functions: BTreeMap::new(),
            calls: CallPaths::default(),
            loss: ProfileLoss::default(),
            resets: 0,
        }
    }

    pub(crate) fn clear(&mut self, epoch: u64, debug_epoch: u64) {
        *self = Self::new(epoch, debug_epoch);
    }

    /// Synchronize before a retained pass; any gap or mutation epoch bump drops
    /// in-flight instruction and call-stack context without discarding totals.
    pub(crate) fn sync(&mut self, from: Time, debug_epoch: u64) {
        let gap =
            self.last_debug_epoch != debug_epoch || self.through.is_some_and(|cut| cut != from);
        if gap {
            if self.through.is_some() {
                self.gaps = self.gaps.saturating_add(1);
            }
            if self.pending.take().is_some() {
                self.loss.abandoned_starts = self.loss.abandoned_starts.saturating_add(1);
            }
            self.pending_interrupt = None;
            self.stack.clear();
            self.root = None;
            self.last_debug_epoch = debug_epoch;
        }
    }

    /// Fold retained observer events from `[from, through)` into profile tables.
    pub(crate) fn record_events(&mut self, events: &[GbObservedEvent], through: Time) {
        for &event in events {
            match event {
                GbObservedEvent::Insn { at, banked, sp, .. } => {
                    self.on_insn(at, banked, sp);
                }
                GbObservedEvent::BusAccess {
                    banked,
                    kind: Sm83CycleKind::Fetch,
                    role: Sm83CycleRole::Opcode,
                    data,
                    ..
                } => {
                    if let Some(pending) = &mut self.pending
                        && pending.opcode.is_none()
                        && pending.banked == banked
                    {
                        pending.opcode = Some(data);
                    }
                }
                GbObservedEvent::Interrupt { at, vector, .. } => {
                    if let Some(prev) = self.pending.take() {
                        self.retire(prev.address, at.saturating_sub(prev.at));
                    }
                    self.pending_interrupt = Some(vector);
                }
                GbObservedEvent::BusAccess { .. } | GbObservedEvent::PpuLine { .. } => {}
            }
        }
        self.through = Some(through);
    }

    fn on_insn(&mut self, at: u64, banked: GbBankedAddress, sp: u16) {
        let next = profile_address(banked);
        if let Some(prev) = self.pending.take() {
            self.retire(prev.address, at.saturating_sub(prev.at));
            if self.pending_interrupt == Some(banked.addr) {
                self.pending_interrupt = None;
                self.push_frame(next, sp.wrapping_add(2));
            } else if prev.opcode.is_some_and(is_call_or_rst) && sp == prev.sp.wrapping_sub(2) {
                self.push_frame(next, prev.sp);
            } else if prev.opcode.is_some_and(is_ret) && sp == prev.sp.wrapping_add(2) {
                self.pop_to_sp(sp);
            }
        } else if self.pending_interrupt == Some(banked.addr) {
            self.pending_interrupt = None;
            self.push_frame(next, sp.wrapping_add(2));
        }
        self.pending = Some(PendingInsn {
            at,
            address: next,
            banked,
            sp,
            opcode: None,
        });
    }

    fn push_frame(&mut self, entry: ProfileAddress, caller_sp: u16) {
        if self.stack.len() >= MAX_PROFILE_STACK_DEPTH {
            self.stack.clear();
            self.root = None;
            self.loss.stack_overflows = self.loss.stack_overflows.saturating_add(1);
            return;
        }
        self.stack.push(CallFrame { entry, caller_sp });
        if let Some(row) = function_mut(&mut self.functions, entry) {
            row.entries = row.entries.saturating_add(1);
        } else {
            self.loss.omitted_function_entries =
                self.loss.omitted_function_entries.saturating_add(1);
        }
    }

    fn pop_to_sp(&mut self, sp: u16) {
        if let Some(pos) = self.stack.iter().rposition(|frame| frame.caller_sp == sp) {
            self.stack.truncate(pos);
        } else {
            self.stack.clear();
            self.root = None;
            self.loss.stack_discontinuities = self.loss.stack_discontinuities.saturating_add(1);
        }
    }

    fn retire(&mut self, address: ProfileAddress, ticks: u64) {
        add_cost(&mut self.total, ticks);
        if self.pcs.len() < MAX_PROFILE_PCS || self.pcs.contains_key(&address) {
            add_cost(self.pcs.entry(address).or_default(), ticks);
        } else {
            add_cost(&mut self.loss.omitted_pcs, ticks);
        }

        if self.stack.is_empty() || self.root.is_some() {
            let root = *self.root.get_or_insert(address);
            charge_function(
                &mut self.functions,
                &mut self.loss,
                root,
                ticks,
                self.stack.is_empty(),
                true,
            );
        }
        let depth = self.stack.len();
        for (index, frame) in self.stack.iter().enumerate() {
            charge_function(
                &mut self.functions,
                &mut self.loss,
                frame.entry,
                ticks,
                index + 1 == depth,
                false,
            );
        }
        // After the block above, the root is present exactly when this
        // instruction was charged to it.
        self.calls.charge(
            self.root
                .into_iter()
                .chain(self.stack.iter().map(|frame| frame.entry)),
            ticks,
        );
    }

    /// Aggregated execution counts and ticks grouped by bank identity (`None` for unbanked).
    #[must_use]
    pub(crate) fn bank_totals(&self) -> Vec<(Option<u16>, ProfileCost)> {
        let mut by_bank: BTreeMap<Option<u16>, ProfileCost> = BTreeMap::new();
        for (&address, &cost) in &self.pcs {
            let slot = by_bank.entry(address.bank).or_default();
            slot.executions = slot.executions.saturating_add(cost.executions);
            slot.ticks = slot.ticks.saturating_add(cost.ticks);
        }
        let mut rows: Vec<_> = by_bank.into_iter().collect();
        rows.sort_unstable_by_key(|&(bank, cost)| {
            (Reverse(cost.ticks), Reverse(cost.executions), bank)
        });
        rows
    }

    /// Build the owned host-API [`ProfilerView`] snapshot.
    #[must_use]
    pub(crate) fn view(&self) -> ProfilerView {
        let mut pcs: Vec<_> = self
            .pcs
            .iter()
            .map(|(&address, &cost)| ProfilePc { address, cost })
            .collect();
        pcs.sort_unstable_by_key(|row| {
            (
                Reverse(row.cost.ticks),
                Reverse(row.cost.executions),
                row.address,
            )
        });
        let mut functions: Vec<_> = self.functions.values().cloned().collect();
        functions.sort_unstable_by_key(|row| {
            (
                Reverse(row.self_cost.ticks),
                Reverse(row.self_cost.executions),
                row.entry,
            )
        });
        ProfilerView {
            epoch: self.epoch,
            through: self.through,
            gaps: self.gaps,
            tick_label: "GB ticks",
            cpus: vec![(
                SM83,
                ProfileCpu {
                    contexts: top_host_api::evidence::ContextDictionary::default(),
                    total: self.total,
                    pcs,
                    functions,
                    calls: self.calls.view(),
                    resets: self.resets,
                    loss: self.loss.clone(),
                },
            )],
        }
    }
}

fn function_mut(
    functions: &mut BTreeMap<ProfileAddress, ProfileFunction>,
    entry: ProfileAddress,
) -> Option<&mut ProfileFunction> {
    if functions.len() >= MAX_PROFILE_FUNCTIONS && !functions.contains_key(&entry) {
        return None;
    }
    Some(functions.entry(entry).or_insert_with(|| ProfileFunction {
        entry,
        symbol: None,
        entries: 0,
        self_cost: ProfileCost::default(),
        inclusive_cost: ProfileCost::default(),
        approximate_self: ProfileCost::default(),
        approximate_inclusive: ProfileCost::default(),
    }))
}

fn charge_function(
    functions: &mut BTreeMap<ProfileAddress, ProfileFunction>,
    loss: &mut ProfileLoss,
    entry: ProfileAddress,
    ticks: u64,
    own: bool,
    inferred: bool,
) {
    if let Some(row) = function_mut(functions, entry) {
        add_cost(&mut row.inclusive_cost, ticks);
        if inferred {
            add_cost(&mut row.approximate_inclusive, ticks);
        }
        if own {
            add_cost(&mut row.self_cost, ticks);
            if inferred {
                add_cost(&mut row.approximate_self, ticks);
            }
        }
    } else {
        add_cost(&mut loss.omitted_function_inclusive, ticks);
        if own {
            add_cost(&mut loss.omitted_function_self, ticks);
        }
    }
}
