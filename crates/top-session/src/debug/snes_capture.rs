// SPDX-License-Identifier: MPL-2.0
//! SNES trace and profiler consumers of the native instruction observer.
//! Both count elapsed clocks from the opcode strobe through retirement, in
//! each CPU's own observer domain. The two CPUs can execute concurrently.

use alloc::{collections::BTreeMap, vec, vec::Vec};
use core::cmp::Reverse;
use top_host_api::{
    MAX_PROFILE_FUNCTIONS, MAX_PROFILE_PCS, MAX_TRACE_BYTES, ProfileAddress, ProfileCost,
    ProfileCpu, ProfileFunction, ProfileLoss, ProfilePc, ProfilerView, SnesTraceDetail, Time,
    TraceConfig, TraceCpuMask, TraceEntry, TraceRegisters,
    snes::{CPU, SMP},
};

use super::{snes_stack::SnesCallFrame, trace::TraceBuffer};

pub(super) struct SnesTrace {
    pub(super) ring: TraceBuffer,
    active: [Option<u64>; 2],
}

impl SnesTrace {
    pub(super) fn new(config: TraceConfig, epoch: u64, seq: u64) -> Self {
        Self {
            ring: TraceBuffer::new(config, epoch, seq),
            active: [None; 2],
        }
    }

    pub(super) fn clear(&mut self, epoch: u64) {
        self.ring.clear(epoch);
        self.active = [None; 2];
    }

    pub(super) fn start(
        &mut self,
        cpu: usize,
        mask: TraceCpuMask,
        mut entry: TraceEntry,
        opcode: u8,
    ) {
        if !self.ring.config().cpus.contains(mask) {
            return;
        }
        if !self.ring.config().capture_registers {
            entry.registers = None;
        }
        entry.bytes[0] = opcode;
        entry.len = 1;
        if let Some(active) = self.active.get_mut(cpu) {
            *active = Some(self.ring.next_seq());
            self.ring.record(entry);
        }
    }

    fn entry_mut(&mut self, seq: u64) -> Option<&mut TraceEntry> {
        let front = self.ring.entries.front()?.seq;
        let index = usize::try_from(seq.wrapping_sub(front)).ok()?;
        self.ring.entries.get_mut(index)
    }

    pub(super) fn operand(&mut self, cpu: usize, pc: u32, byte: u8) {
        let Some(Some(seq)) = self.active.get(cpu).copied() else {
            return;
        };
        let Some(entry) = self.entry_mut(seq) else {
            return;
        };
        let next = (entry.pc & 0xff_0000) | (entry.pc.wrapping_add(u32::from(entry.len)) & 0xffff);
        let max_len = if cpu == 0 { 4 } else { 3 };
        if pc == next && entry.len < max_len {
            entry.bytes[usize::from(entry.len)] = byte;
            entry.len += 1;
        }
    }

    pub(super) fn retire(&mut self, cpu: usize, at: Time) {
        if let Some(seq) = self.active.get_mut(cpu).and_then(Option::take)
            && let Some(entry) = self.entry_mut(seq)
            && let Some(detail) = &mut entry.snes
        {
            detail.ticks = Some(cost(entry.cut, at));
        }
    }

    pub(super) fn abandon(&mut self, cpu: usize) {
        if let Some(active) = self.active.get_mut(cpu) {
            *active = None;
        }
    }
}

pub(super) fn trace_entry(
    cpu: usize,
    pc: u32,
    cut: Time,
    emx: Option<[bool; 3]>,
    registers: TraceRegisters,
) -> TraceEntry {
    TraceEntry {
        seq: 0,
        cut,
        source: if cpu == 0 { CPU } else { SMP },
        pc,
        bank: (cpu == 0).then(|| u16::from(pc.to_le_bytes()[2])),
        bytes: [0; MAX_TRACE_BYTES],
        len: 0,
        registers: Some(registers),
        snes: Some(SnesTraceDetail { ticks: None, emx }),
    }
}

fn cost(start: Time, end: Time) -> u64 {
    end.edge.saturating_sub(start.edge).saturating_add(1)
}

#[derive(Default)]
pub(super) struct CpuProfile {
    root: Option<u32>,
    total: ProfileCost,
    pcs: BTreeMap<u32, ProfileCost>,
    functions: BTreeMap<u32, ProfileFunction>,
    loss: ProfileLoss,
    resets: u64,
}

fn add(cost: &mut ProfileCost, ticks: u64) {
    cost.executions = cost.executions.saturating_add(1);
    cost.ticks = cost.ticks.saturating_add(ticks);
}

const fn address(pc: u32) -> ProfileAddress {
    // The full program bank is already part of the 24-bit S-CPU address.
    ProfileAddress { pc, bank: None }
}

impl CpuProfile {
    fn function(&mut self, pc: u32) -> Option<&mut ProfileFunction> {
        if self.functions.len() >= MAX_PROFILE_FUNCTIONS && !self.functions.contains_key(&pc) {
            return None;
        }
        Some(self.functions.entry(pc).or_insert_with(|| ProfileFunction {
            entry: address(pc),
            symbol: None,
            entries: 0,
            self_cost: ProfileCost::default(),
            inclusive_cost: ProfileCost::default(),
            approximate_self: ProfileCost::default(),
            approximate_inclusive: ProfileCost::default(),
        }))
    }

    pub(super) fn entered(&mut self, pc: u32) {
        if let Some(row) = self.function(pc) {
            row.entries = row.entries.saturating_add(1);
        } else {
            self.loss.omitted_function_entries =
                self.loss.omitted_function_entries.saturating_add(1);
        }
    }

    fn charge(&mut self, pc: u32, ticks: u64, own: bool, inferred: bool) {
        if let Some(row) = self.function(pc) {
            add(&mut row.inclusive_cost, ticks);
            if inferred {
                add(&mut row.approximate_inclusive, ticks);
            }
            if own {
                add(&mut row.self_cost, ticks);
                if inferred {
                    add(&mut row.approximate_self, ticks);
                }
            }
        } else {
            add(&mut self.loss.omitted_function_inclusive, ticks);
            if own {
                add(&mut self.loss.omitted_function_self, ticks);
            }
        }
    }

    pub(super) fn retire(
        &mut self,
        instruction: Option<(u32, Time)>,
        end: Time,
        frames: &[SnesCallFrame],
    ) {
        let Some((pc, start)) = instruction else {
            self.loss.unpaired_boundaries = self.loss.unpaired_boundaries.saturating_add(1);
            return;
        };
        let ticks = cost(start, end);
        add(&mut self.total, ticks);
        if self.pcs.len() < MAX_PROFILE_PCS || self.pcs.contains_key(&pc) {
            add(self.pcs.entry(pc).or_default(), ticks);
        } else {
            add(&mut self.loss.omitted_pcs, ticks);
        }
        if frames.is_empty() || self.root.is_some() {
            let root = *self.root.get_or_insert(pc);
            self.charge(root, ticks, frames.is_empty(), true);
        }
        for (index, frame) in frames.iter().enumerate() {
            self.charge(frame.target_pc, ticks, index + 1 == frames.len(), false);
        }
    }

    pub(super) fn reset(&mut self) {
        self.root = None;
        self.resets = self.resets.saturating_add(1);
    }

    pub(super) fn discontinuity(&mut self) {
        self.root = None;
        self.loss.stack_discontinuities = self.loss.stack_discontinuities.saturating_add(1);
    }

    fn view(&self) -> ProfileCpu {
        let mut pcs: Vec<_> = self
            .pcs
            .iter()
            .map(|(&pc, &cost)| ProfilePc {
                address: address(pc),
                cost,
            })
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
        ProfileCpu {
            total: self.total,
            pcs,
            functions,
            resets: self.resets,
            loss: self.loss.clone(),
        }
    }
}

pub(super) struct SnesProfiler {
    pub(super) cpus: [CpuProfile; 2],
    pub(super) through: Option<Time>,
    epoch: u64,
}

impl SnesProfiler {
    pub(super) fn new(epoch: u64) -> Self {
        Self {
            cpus: [CpuProfile::default(), CpuProfile::default()],
            through: None,
            epoch,
        }
    }

    #[must_use]
    pub(super) fn view(&self) -> ProfilerView {
        ProfilerView {
            epoch: self.epoch,
            through: self.through,
            tick_label: "CPU clock-domain ticks",
            cpus: vec![(CPU, self.cpus[0].view()), (SMP, self.cpus[1].view())],
            ..ProfilerView::default()
        }
    }
}
