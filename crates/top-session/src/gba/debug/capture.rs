// SPDX-License-Identifier: MPL-2.0
//! Bounded host captures over the accepted prefix of an Exact GBA run.
//! ARM demand beats are charged to the instruction in flight, including
//! pipeline refills before retirement. One clock per beat is the base cost.
//! Background prefetch fills and DMA beats never count as demand hits.

use alloc::{collections::BTreeMap, vec::Vec};
use top_core::gba::{ArmDebugEvent, GbaBeat, GbaEvent, GbaRegion, GbaTimebase, GbaWait, GbaWriter};
use top_host_api::{
    AddressSpace, AppliedWrite, GBA_ARM, GbaWaitCost, MAX_PROFILE_FUNCTIONS, MAX_TRACE_BYTES,
    SourceId, Time, TraceEntry, TraceRegisters, WriterOrigin,
};

use crate::debug::{
    byte_console::ByteConsole, cpu_profile::CpuProfile, memory_search::Search, trace::TraceBuffer,
    writers::PhysicalWriters,
};

use super::{Flow, T};

pub(super) const EWRAM: AddressSpace = AddressSpace(0x4742_4101);
pub(super) const IWRAM: AddressSpace = AddressSpace(0x4742_4102);
pub(super) const RAM: [(AddressSpace, usize); 2] = [(EWRAM, 0x40000), (IWRAM, 0x8000)];

#[derive(Default)]
pub(super) struct Capture {
    pub epoch: u64,
    pub through: Option<Time>,
    pub trace: Option<TraceBuffer>,
    pub profile: Option<Profile>,
    pub writers: Option<PhysicalWriters>,
    pub search: Option<Search>,
    pub freeze_applied: bool,
    pub console_address: Option<u32>,
    pub console: Option<ByteConsole>,
    pc: Option<u32>,
}

impl Capture {
    pub fn clear(&mut self, cut: Time) {
        self.epoch = self.epoch.wrapping_add(1);
        self.through = None;
        self.pc = None;
        self.search = None;
        self.freeze_applied = false;
        if let Some(console) = &mut self.console {
            *console = ByteConsole::default();
        }
        if let Some(writers) = &mut self.writers {
            writers.reset(cut);
        }
        if let Some(trace) = &mut self.trace {
            trace.clear(self.epoch);
        }
        if let Some(profile) = &mut self.profile {
            *profile = Profile::default();
        }
    }

    pub fn retain(&mut self, through: Time) {
        self.through = Some(through);
        if let Some(writers) = &mut self.writers {
            writers.retain(through);
        }
    }

    fn record_instruction(
        &mut self,
        at: Time,
        context: top_core::gba::ArmDebugContext,
        opcode: u32,
    ) {
        self.pc = Some(context.pc);
        if let Some(trace) = &mut self.trace {
            let len = if context.cpsr & T == 0 { 4 } else { 2 };
            let mut bytes = [0; MAX_TRACE_BYTES];
            bytes[..usize::from(len)].copy_from_slice(&opcode.to_le_bytes()[..usize::from(len)]);
            trace.record(TraceEntry {
                context: None,
                seq: 0,
                cut: at,
                source: GBA_ARM,
                pc: context.pc,
                bank: None,
                bytes,
                len,
                snes: None,
                registers: trace
                    .config()
                    .capture_registers
                    .then_some(TraceRegisters::GbaArm {
                        args: context.args,
                        sp: context.sp,
                        cpsr: context.cpsr,
                    }),
            });
        }
    }

    pub fn observe(&mut self, event: GbaEvent, flow: &Flow) {
        if let GbaEvent::Flow {
            at, clock, event, ..
        } = event
        {
            match event {
                ArmDebugEvent::Instruction { context, opcode } => {
                    self.record_instruction(at.into(), context, opcode);
                    if let Some(profile) = &mut self.profile {
                        profile.start(context.pc, clock, flow);
                    }
                }
                ArmDebugEvent::Call { target, .. }
                | ArmDebugEvent::Exception { vector: target, .. } => {
                    if let Some(profile) = &mut self.profile {
                        profile.cpu.entered(target);
                    }
                }
                ArmDebugEvent::Retired(_) => {}
            }
        }
        if let GbaEvent::Retired { clock, .. } = event {
            if let Some(profile) = &mut self.profile {
                profile.retire(clock);
            }
            self.pc = None;
        }
        if let GbaEvent::PrefetchDemand {
            cycles, buffered, ..
        } = event
            && let Some(profile) = &mut self.profile
        {
            profile.prefetch(cycles, buffered);
        }
        if let (Some(console), Some(address)) = (&mut self.console, self.console_address)
            && let GbaEvent::Arm {
                at,
                event:
                    top_core::ProbeEvent::After {
                        addr,
                        data,
                        kind,
                        size: top_core::gba::Size::Byte,
                        ..
                    },
                ..
            } = event
            && addr == address
            && kind.is_write()
        {
            console.byte(at.into(), data.to_le_bytes()[0]);
        }
        if let GbaEvent::Beat(beat) = event {
            self.freeze_applied |= beat.writer == GbaWriter::Freeze;
            if let Some(profile) = &mut self.profile {
                profile.beat(beat);
            }
            if let Some(writers) = &mut self.writers
                && beat.kind.is_write()
                && let Some((space, offset)) = beat
                    .ram
                    .and_then(|region| ram_backing(region, beat.address))
            {
                let (source, origin) = match beat.writer {
                    GbaWriter::Arm => (
                        GBA_ARM,
                        self.pc
                            .map_or(WriterOrigin::Unknown, |pc| WriterOrigin::Instruction { pc }),
                    ),
                    GbaWriter::Dma(channel) => (
                        dma_source(channel),
                        WriterOrigin::Dma {
                            beat: u64::from(beat.sequence),
                        },
                    ),
                    GbaWriter::Debugger | GbaWriter::Cheat | GbaWriter::Freeze => {
                        (GBA_ARM, WriterOrigin::DebugMutation)
                    }
                    GbaWriter::Prefetch => return,
                };
                writers.record_bytes(
                    space,
                    offset,
                    &beat.data.to_le_bytes()[..usize::from(beat.size as u8)],
                    AppliedWrite {
                        origin,
                        source,
                        lanes: beat.lanes,
                        value: 0,
                        at: beat.at.into(),
                    },
                );
            }
        }
    }
}

pub(super) const fn dma_source(channel: u8) -> SourceId {
    SourceId(GBA_ARM.0 + channel as u32 + 0x10)
}

pub(super) const fn ram_backing(region: GbaRegion, address: u32) -> Option<(AddressSpace, u64)> {
    match region {
        GbaRegion::Ewram => Some((EWRAM, (address & 0x3ffff) as u64)),
        GbaRegion::Iwram => Some((IWRAM, (address & 0x7fff) as u64)),
        _ => None,
    }
}

#[derive(Default)]
pub(super) struct Profile {
    pub cpu: CpuProfile,
    pub waits: BTreeMap<u32, GbaWaitCost>,
    root: Option<u32>,
    start: Option<(u32, u64)>,
    frames: Vec<u32>,
    pending: GbaWaitCost,
}

impl Profile {
    fn start(&mut self, pc: u32, at: u64, flow: &Flow) {
        if self.start.replace((pc, at)).is_some() {
            self.cpu.abandon_instruction();
        }
        self.frames.clear();
        self.frames.extend(flow.entries());
        if self.frames.is_empty() {
            self.root.get_or_insert(pc);
        }
        self.pending = GbaWaitCost::default();
    }

    fn prefetch(&mut self, cycles: u64, buffered: bool) {
        if self.start.is_some() {
            if buffered {
                self.pending.prefetch_hits = self.pending.prefetch_hits.saturating_add(1);
            }
            self.pending.rom_cycles = self
                .pending
                .rom_cycles
                .saturating_add(cycles.saturating_sub(1));
        }
    }

    fn beat(&mut self, beat: GbaBeat) {
        if self.start.is_none() || beat.writer != GbaWriter::Arm {
            return;
        }
        let cycles = beat.at.edge().saturating_sub(beat.grant.edge()) / GbaTimebase::MASTER_CYCLE;
        let extra = cycles.saturating_sub(1);
        let counter = match (beat.wait, beat.address >> 24) {
            (GbaWait::Ewram, _) => &mut self.pending.ewram_cycles,
            (GbaWait::Internal, _) if beat.ram == Some(GbaRegion::Iwram) => {
                &mut self.pending.iwram_cycles
            }
            (GbaWait::GamePak | GbaWait::Turnaround, 8..=13) => &mut self.pending.rom_cycles,
            _ => return,
        };
        *counter = counter.saturating_add(extra);
    }

    fn retire(&mut self, at: u64) {
        let instruction = self
            .start
            .take()
            .map(|(pc, start)| (pc, at.saturating_sub(start)));
        self.cpu.retire(instruction, self.frames.iter().copied());
        if instruction.is_some()
            && let Some(entry) = self.frames.last().copied().or(self.root)
            && (self.waits.len() < MAX_PROFILE_FUNCTIONS || self.waits.contains_key(&entry))
        {
            let cost = self.waits.entry(entry).or_default();
            cost.iwram_cycles = cost.iwram_cycles.saturating_add(self.pending.iwram_cycles);
            cost.ewram_cycles = cost.ewram_cycles.saturating_add(self.pending.ewram_cycles);
            cost.rom_cycles = cost.rom_cycles.saturating_add(self.pending.rom_cycles);
            cost.prefetch_hits = cost
                .prefetch_hits
                .saturating_add(self.pending.prefetch_hits);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::{
        CycleKind,
        gba::{GbaCut, SeatId, Size},
    };

    #[test]
    fn charge_demand_waits_and_prefetch_to_the_retiring_function() {
        let mut profile = Profile::default();
        profile.start(0x0800_0100, 0, &Flow::default());
        let tick = GbaTimebase::MASTER_CYCLE;
        let beat = GbaBeat {
            at: GbaCut::new(tick * 3),
            grant: GbaCut::new(0),
            seat: SeatId(0),
            writer: GbaWriter::Arm,
            sequence: 0,
            address: 0x0200_0000,
            ram: Some(GbaRegion::Ewram),
            size: Size::Word,
            lanes: 3,
            kind: CycleKind::Fetch,
            requested_sequential: false,
            effective_sequential: false,
            wait: GbaWait::Ewram,
            data: 0,
        };
        profile.beat(beat);
        profile.prefetch(1, true);
        profile.prefetch(3, false);
        profile.beat(GbaBeat {
            writer: GbaWriter::Prefetch,
            wait: GbaWait::Prefetch,
            ..beat
        });
        profile.retire(5);
        assert_eq!(profile.cpu.view().total.ticks, 5);
        assert_eq!(
            profile.waits[&0x0800_0100],
            GbaWaitCost {
                ewram_cycles: 2,
                rom_cycles: 2,
                prefetch_hits: 1,
                ..GbaWaitCost::default()
            }
        );
    }
}
