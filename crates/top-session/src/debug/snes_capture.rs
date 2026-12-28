// SPDX-License-Identifier: MPL-2.0
//! SNES trace and profiler consumers of the native instruction observer.
//! Both count elapsed clocks from the opcode strobe through retirement, in
//! each CPU's own observer domain. The CPUs can execute concurrently.

use alloc::vec;
use top_host_api::{
    MAX_TRACE_BYTES, ProfilerView, SnesTraceDetail, SourceId, Time, TraceConfig, TraceCpuMask,
    TraceEntry, TraceRegisters,
    snes::{CPU, SMP},
};

use super::{cpu_profile::CpuProfile, trace::TraceBuffer};

pub(super) struct SnesTrace {
    pub(super) ring: TraceBuffer,
    active: [Option<u64>; 3],
}

impl SnesTrace {
    pub(super) fn new(config: TraceConfig, epoch: u64, seq: u64) -> Self {
        Self {
            ring: TraceBuffer::new(config, epoch, seq),
            active: [None; 3],
        }
    }

    pub(super) fn clear(&mut self, epoch: u64) {
        self.ring.clear(epoch);
        self.active = [None; 3];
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
        let max_len = if cpu == 1 { 3 } else { 4 };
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
            detail.ticks = Some(at.edge.saturating_sub(entry.cut.edge).saturating_add(1));
        }
    }

    pub(super) fn abandon(&mut self, cpu: usize) {
        if let Some(active) = self.active.get_mut(cpu) {
            *active = None;
        }
    }
}

pub(super) fn trace_entry(
    source: SourceId,
    pc: u32,
    cut: Time,
    emx: Option<[bool; 3]>,
    registers: TraceRegisters,
) -> TraceEntry {
    TraceEntry {
        context: None,
        seq: 0,
        cut,
        source,
        pc,
        bank: (source != SMP).then(|| u16::from(pc.to_le_bytes()[2])),
        bytes: [0; MAX_TRACE_BYTES],
        len: 0,
        registers: Some(registers),
        snes: Some(SnesTraceDetail { ticks: None, emx }),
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
