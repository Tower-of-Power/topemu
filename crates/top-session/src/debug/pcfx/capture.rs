// SPDX-License-Identifier: MPL-2.0
//! Tool state for the rewindable PC-FX observer. Large CDL tables and the
//! published trace ring only receive records after the retained cut is known.

use alloc::{boxed::Box, vec, vec::Vec};

use top_core::{
    Apply, CycleKind, CycleStatus, InputKind, ProbeEvent, Size, Time,
    pcfx::{
        PCFX_CPU_MASTER, PcfxBusRegion, PcfxProbeContext, PcfxRetirement, PcfxStorage,
        PcfxStorageWrite, PcfxTraceItem,
    },
};
use top_host_api::{
    AddressSpace, CdlConfig, CdlFlags, CdlSummary, DebugError, GuestFaultsView,
    MAX_PROFILE_STACK_DEPTH, MAX_TRACE_BYTES, ProfilerView, TraceConfig, TraceCpuMask, TraceEntry,
    TraceLogView, TraceRegisters,
    guest::{GuestAccess, GuestCpu, GuestDetail, GuestDiagnostic, GuestDiagnosticKind},
};
use top_probe::listing::v810::{ControlFlow, PSW_REGISTER, control_flow};

use crate::{
    PhysicalCdl, PhysicalCdlSpace,
    debug::{cpu_profile::CpuProfile, trace::TraceBuffer},
    pcfx::{PCFX_BIOS, PCFX_DRAM, PCFX_FXBMP, PCFX_INTERNAL_BACKUP, PCFX_V810},
};

use super::timing::Timing;

pub(crate) const V810_MASK: TraceCpuMask = TraceCpuMask::from_bits(1 << 4);

#[derive(Clone, Copy)]
struct Frame {
    entry: u32,
    return_pc: u32,
    exception: bool,
}

#[derive(Clone, Default)]
struct Profile {
    totals: CpuProfile,
    frames: Vec<Frame>,
    handler: Option<(u32, u32)>,
    gaps: u64,
    through: Option<Time>,
}

impl Profile {
    fn retire(&mut self, start: Option<(u32, Time)>, end: PcfxRetirement) {
        self.totals.retire(
            start.map(|(pc, at)| (pc, end.at.edge.saturating_sub(at.edge))),
            self.frames.iter().map(|frame| frame.entry),
        );
        match control_flow(end.first, end.extension) {
            ControlFlow::Call { len } => self.push(Frame {
                entry: end.next_pc,
                return_pc: end.pc.wrapping_add(u32::from(len)),
                exception: false,
            }),
            flow @ (ControlFlow::LinkReturn | ControlFlow::ExceptionReturn) => {
                let exception = flow == ControlFlow::ExceptionReturn;
                if self.frames.last().is_some_and(|frame| {
                    frame.exception == exception && frame.return_pc == end.next_pc
                }) {
                    self.frames.pop();
                } else {
                    self.frames.clear();
                    self.totals.discontinuity();
                }
            }
            ControlFlow::Other => {}
        }
    }

    fn push(&mut self, frame: Frame) {
        if self.frames.len() == MAX_PROFILE_STACK_DEPTH {
            self.frames.clear();
            self.totals.stack_overflow();
        }
        self.totals.entered(frame.entry);
        self.frames.push(frame);
    }

    fn reset(&mut self) {
        self.frames.clear();
        self.handler = None;
        self.totals.reset();
    }
}

#[derive(Clone, Copy)]
struct Start {
    pc: u32,
    at: Time,
    registers: Option<TraceRegisters>,
    trace: bool,
    profile: bool,
}

/// The first finding of each rule, and whether the host still has to receive it.
#[derive(Clone, Default)]
struct Faults {
    found: [Option<GuestDiagnostic>; 2],
    pending: [bool; 2],
}

/// The places of the rules in [`Faults`].
const FATAL: usize = 0;
const UNANSWERED: usize = 1;

impl Faults {
    fn report(&mut self, rule: usize, finding: GuestDiagnostic) {
        if self.found[rule].is_none() {
            self.found[rule] = Some(finding);
            self.pending[rule] = true;
        }
    }

    /// Report a data access that the board marked open: no device answered it (PC-FX board
    /// spec, "Memory space" and "I/O space"). Instruction fetches are left out, because the
    /// V810 can fetch ahead of the code it runs.
    fn unanswered(&mut self, event: &ProbeEvent) {
        let ProbeEvent::AfterWithStatus {
            master: PCFX_CPU_MASTER,
            addr,
            pc,
            status: CycleStatus::OpenBus,
            kind,
            at,
            ..
        } = *event
        else {
            return;
        };
        let (access, io) = match kind {
            CycleKind::Read => (GuestAccess::Read, false),
            CycleKind::Write => (GuestAccess::Write, false),
            CycleKind::IoRead => (GuestAccess::Read, true),
            CycleKind::IoWrite => (GuestAccess::Write, true),
            _ => return,
        };
        if expansion(addr, io) {
            return;
        }
        self.report(
            UNANSWERED,
            GuestDiagnostic {
                kind: GuestDiagnosticKind::PcfxUnansweredAccess,
                cpu: GuestCpu::V810,
                access,
                address: addr,
                at,
                cause: None,
                detail: GuestDetail::PcfxUnanswered { pc, io },
            },
        );
    }
}

/// Where optional hardware answers when it is fitted: the FXGA and SCSI adapters, and the
/// FX-BMP card with its battery status (U-1717). A program probes these to find it.
const fn expansion(address: u32, io: bool) -> bool {
    if io {
        matches!(address, 0x50_0000..=0x7f_ffff)
    } else {
        matches!(address, 0x8050_0000..=0x807f_ffff | 0xe800_0000..=0xefff_ffff)
    }
}

#[derive(Clone, Default)]
struct Live {
    start: Option<Start>,
    registers: Option<(u32, u64, TraceRegisters)>,
    timing: Option<Timing>,
    audio_cd: Option<top_host_api::PcfxAudioCdCounters>,
    profiler: Option<Box<Profile>>,
    faults: Option<Faults>,
}

struct Trace {
    ring: TraceBuffer,
    pass: Option<TraceBuffer>,
}

#[derive(Clone, Copy)]
struct CdlOp {
    space: AddressSpace,
    offset: u32,
    size: u8,
    flags: CdlFlags,
    at: Time,
}

pub(crate) struct CaptureMark {
    live: Live,
    trace: Option<(u64, u64, u64)>,
    cdl_len: usize,
}

#[derive(Default)]
pub(crate) struct Capture {
    live: Live,
    trace: Option<Box<Trace>>,
    trace_epoch: u64,
    trace_seq: u64,
    cdl: Option<PhysicalCdl>,
    cdl_epoch: u64,
    cdl_ops: Vec<CdlOp>,
    profile_epoch: u64,
}

impl Capture {
    pub(crate) fn active(&self) -> bool {
        self.trace.is_some()
            || self.cdl.is_some()
            || self.live.timing.is_some()
            || self.live.audio_cd.is_some()
            || self.live.profiler.is_some()
            || self.live.faults.is_some()
    }

    pub(crate) fn begin(&mut self) {
        if let Some(trace) = self.trace.as_mut() {
            trace.pass = Some(TraceBuffer::pass(
                trace.ring.config(),
                trace.ring.next_seq(),
            ));
        }
    }

    pub(crate) fn retain(&mut self, from: Time, cut: Time) {
        if let Some(trace) = self.trace.as_mut()
            && let Some(mut pass) = trace.pass.take()
        {
            pass.settle(trace.ring.config().capacity);
            trace.ring.append(pass);
        }
        if let Some(cdl) = self.cdl.as_mut() {
            for op in self.cdl_ops.drain(..).filter(|op| op.at.edge < cut.edge) {
                for lane in 0..op.size {
                    cdl.mark(
                        op.space,
                        u64::from(op.offset) + u64::from(lane),
                        op.flags,
                        op.flags == CdlFlags::DATA_WRITE,
                    );
                }
            }
        }
        if from != cut {
            if let Some(profile) = self.live.profiler.as_mut() {
                profile.through = Some(cut);
            }
            if let Some(timing) = self.live.timing.as_mut() {
                timing.through = Some(cut);
            }
        }
    }

    pub(super) fn mark(&mut self) -> CaptureMark {
        let trace = self.trace.as_mut().and_then(|trace| {
            let capacity = trace.ring.config().capacity;
            trace.pass.as_mut().map(|pass| pass.checkpoint(capacity))
        });
        CaptureMark {
            live: self.live.clone(),
            trace,
            cdl_len: self.cdl_ops.len(),
        }
    }

    pub(super) fn rewind(&mut self, mark: &CaptureMark) {
        self.live.clone_from(&mark.live);
        if let Some(mark) = mark.trace
            && let Some(pass) = self.trace.as_mut().and_then(|trace| trace.pass.as_mut())
        {
            pass.rollback(mark);
        }
        self.cdl_ops.truncate(mark.cdl_len);
    }

    pub(crate) fn discontinuity(&mut self) {
        self.live.start = None;
        self.live.registers = None;
        if let Some(trace) = self.trace.as_mut() {
            self.trace_epoch = self.trace_epoch.wrapping_add(1);
            trace.ring.clear(self.trace_epoch);
            trace.pass = None;
        }
        if let Some(cdl) = self.cdl.as_mut() {
            self.cdl_epoch = self.cdl_epoch.wrapping_add(1);
            cdl.clear(self.cdl_epoch);
        }
        self.cdl_ops.clear();
        if let Some(profile) = self.live.profiler.as_mut() {
            self.profile_epoch = self.profile_epoch.wrapping_add(1);
            **profile = Profile {
                gaps: profile.gaps.saturating_add(1),
                ..Profile::default()
            };
        }
        if let Some(timing) = self.live.timing.as_mut() {
            timing.discontinuity();
        }
        if let Some(counters) = &mut self.live.audio_cd {
            *counters = top_host_api::PcfxAudioCdCounters::default();
        }
        self.clear_faults();
    }

    pub(crate) fn control_discontinuity(&mut self) {
        self.abandon();
        if let Some(profile) = self.live.profiler.as_mut() {
            profile.frames.clear();
            profile.handler = None;
            profile.totals.discontinuity();
            profile.gaps = profile.gaps.saturating_add(1);
        }
    }

    fn abandon(&mut self) {
        if self.live.start.take().is_some_and(|start| start.profile)
            && let Some(profile) = self.live.profiler.as_mut()
        {
            profile.totals.abandon_instruction();
        }
        self.live.registers = None;
    }

    pub(super) fn wants_registers(&self) -> bool {
        self.trace_config()
            .is_some_and(|config| config.capture_registers)
    }

    pub(super) fn registers(&mut self, event: &ProbeEvent, ctx: &PcfxProbeContext<'_>) {
        if let ProbeEvent::Insn {
            master: PCFX_CPU_MASTER,
            pc,
            at,
        } = *event
        {
            self.live.registers = Some((
                pc,
                at,
                TraceRegisters::V810 {
                    gpr: *ctx.registers,
                    psw: (ctx.system_register)(PSW_REGISTER),
                },
            ));
        }
    }

    pub(super) fn probe(&mut self, event: ProbeEvent) {
        if let Some(faults) = self.live.faults.as_mut() {
            faults.unanswered(&event);
        }
        match event {
            ProbeEvent::Insn {
                master: PCFX_CPU_MASTER,
                pc,
                at,
            } => {
                let registers = self
                    .live
                    .registers
                    .take()
                    .filter(|&(saved_pc, edge, _)| saved_pc == pc && edge == at)
                    .map(|(_, _, registers)| registers);
                self.abandon();
                self.live.start = Some(Start {
                    pc,
                    at: Time::pcfx(at),
                    registers,
                    trace: self.trace.is_some(),
                    profile: self.live.profiler.is_some(),
                });
            }
            ProbeEvent::HandlerEntry {
                master: PCFX_CPU_MASTER,
                pc,
                ..
            } => {
                if let Some(profile) = self.live.profiler.as_mut()
                    && let Some((entry, return_pc)) = profile.handler.take()
                    && entry == pc
                {
                    profile.push(Frame {
                        entry,
                        return_pc,
                        exception: true,
                    });
                }
            }
            ProbeEvent::Accept {
                master: PCFX_CPU_MASTER,
                kind: InputKind::Interrupt,
                ..
            } => self.abandon(),
            ProbeEvent::Accept {
                master: PCFX_CPU_MASTER,
                kind: InputKind::Reset,
                ..
            } => {
                self.abandon();
                if let Some(profile) = self.live.profiler.as_mut() {
                    profile.reset();
                }
                if let Some(timing) = self.live.timing.as_mut() {
                    timing.reset();
                }
            }
            _ => {}
        }
    }

    pub(super) fn retired(&mut self, end: PcfxRetirement) {
        if self.trace.is_some() || self.live.profiler.is_some() {
            let start = self.live.start.take().filter(|start| start.pc == end.pc);
            if let Some(profile) = self.live.profiler.as_mut() {
                profile.retire(
                    start
                        .filter(|start| start.profile)
                        .map(|start| (start.pc, start.at)),
                    end,
                );
            }
            if let Some(start) = start.filter(|start| start.trace)
                && let Some(pass) = self.trace.as_mut().and_then(|trace| trace.pass.as_mut())
            {
                let mut bytes = [0; MAX_TRACE_BYTES];
                bytes[..2].copy_from_slice(&end.first.to_le_bytes());
                let len = if let Some(word) = end.extension {
                    bytes[2..4].copy_from_slice(&word.to_le_bytes());
                    4
                } else {
                    2
                };
                pass.record(TraceEntry {
                    context: None,
                    seq: 0,
                    cut: start.at,
                    source: PCFX_V810,
                    pc: end.pc,
                    bank: None,
                    bytes,
                    len,
                    registers: start.registers,
                    snes: None,
                });
            }
        }
        if self.cdl.is_some() {
            for (lane, backing) in end.backing.into_iter().enumerate() {
                if let Some((region, offset)) = backing
                    && let Some(space) = storage_space(region)
                {
                    let flags = if lane == 0 {
                        CdlFlags::CODE
                    } else {
                        CdlFlags::OPERAND
                    };
                    self.cdl_ops.push(CdlOp {
                        space,
                        offset,
                        size: 1,
                        flags,
                        at: end.at,
                    });
                }
            }
        }
    }

    pub(super) fn exception(&mut self, effect: Apply) {
        if let Some(profile) = self.live.profiler.as_mut() {
            profile.handler = (effect.sampled != 0 && effect.written != 0xfff0)
                .then_some((effect.sampled, effect.addr));
        }
        if effect.sampled == 0
            && let Some(faults) = self.live.faults.as_mut()
        {
            let [lo, hi, ..] = effect.written.to_le_bytes();
            faults.report(
                FATAL,
                GuestDiagnostic {
                    kind: GuestDiagnosticKind::PcfxFatalException,
                    cpu: GuestCpu::V810,
                    access: GuestAccess::Exception,
                    address: effect.addr,
                    at: effect.at.edge,
                    cause: None,
                    detail: GuestDetail::PcfxFatal {
                        code: u16::from_le_bytes([lo, hi]),
                    },
                },
            );
        }
    }

    pub(crate) fn trace_config(&self) -> Option<TraceConfig> {
        self.trace.as_ref().map(|trace| trace.ring.config())
    }

    pub(crate) fn set_trace(&mut self, config: Option<TraceConfig>) {
        if config == self.trace_config() {
            return;
        }
        if let Some(trace) = self.trace.take() {
            self.trace_seq = trace.ring.next_seq();
        }
        self.trace_epoch = self.trace_epoch.wrapping_add(1);
        self.trace = config.map(|config| {
            Box::new(Trace {
                ring: TraceBuffer::new(config, self.trace_epoch, self.trace_seq),
                pass: None,
            })
        });
        self.live.registers = None;
        if let Some(start) = self.live.start.as_mut() {
            start.registers = None;
            start.trace = false;
        }
    }

    pub(crate) fn trace_view(&self) -> TraceLogView {
        self.trace.as_ref().map_or_else(
            || TraceLogView {
                epoch: self.trace_epoch,
                ..TraceLogView::default()
            },
            |trace| trace.ring.view(),
        )
    }

    pub(crate) fn clear_trace(&mut self) -> Result<(), DebugError> {
        let trace = self.trace.as_mut().ok_or(DebugError::Unavailable)?;
        self.trace_epoch = self.trace_epoch.wrapping_add(1);
        trace.ring.clear(self.trace_epoch);
        if let Some(start) = self.live.start.as_mut() {
            start.trace = false;
            start.registers = None;
        }
        Ok(())
    }

    pub(crate) fn cdl_config(&self) -> Option<CdlConfig> {
        self.cdl.as_ref().map(PhysicalCdl::config)
    }

    pub(crate) fn set_cdl(&mut self, config: Option<CdlConfig>, spaces: &[PhysicalCdlSpace]) {
        if config != self.cdl_config() {
            self.cdl_epoch = self.cdl_epoch.wrapping_add(1);
            self.cdl = config.map(|config| PhysicalCdl::new(config, spaces, self.cdl_epoch));
            self.cdl_ops = Vec::new();
        }
    }

    pub(crate) fn cdl_read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        self.cdl
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .read(space, offset, len)
    }

    pub(crate) fn cdl_summary(&self) -> CdlSummary {
        self.cdl.as_ref().map_or_else(
            || CdlSummary {
                epoch: self.cdl_epoch,
                ..CdlSummary::default()
            },
            PhysicalCdl::summary,
        )
    }

    pub(crate) fn clear_cdl(&mut self) -> Result<(), DebugError> {
        let cdl = self.cdl.as_mut().ok_or(DebugError::Unavailable)?;
        self.cdl_epoch = self.cdl_epoch.wrapping_add(1);
        cdl.clear(self.cdl_epoch);
        Ok(())
    }

    pub(super) fn bus_detail(
        &mut self,
        region: PcfxBusRegion,
        read: Option<(u32, Size)>,
        at: Time,
    ) {
        if let Some(timing) = self.live.timing.as_mut() {
            timing.bus_region(region);
        }
        if let Some((offset, size)) = read
            && let Some(space) = storage_space(region)
        {
            self.cdl_ops.push(CdlOp {
                space,
                offset,
                size: size as u8,
                flags: CdlFlags::DATA_READ,
                at,
            });
        }
    }

    pub(super) fn storage_write(&mut self, write: PcfxStorageWrite) {
        if self.cdl.is_some() && write.pc.is_some() {
            let space = match write.storage {
                PcfxStorage::Dram => PCFX_DRAM,
                PcfxStorage::InternalBackup => PCFX_INTERNAL_BACKUP,
                PcfxStorage::FxBmp => PCFX_FXBMP,
            };
            self.cdl_ops.push(CdlOp {
                space,
                offset: write.offset,
                size: write.size as u8,
                flags: CdlFlags::DATA_WRITE,
                at: write.at,
            });
        }
    }

    pub(crate) fn profiler_enabled(&self) -> bool {
        self.live.profiler.is_some()
    }

    pub(crate) fn set_profiler(&mut self, enabled: bool) {
        if self.profiler_enabled() != enabled {
            self.profile_epoch = self.profile_epoch.wrapping_add(1);
            self.live.profiler = enabled.then(Box::default);
            if let Some(start) = self.live.start.as_mut() {
                start.profile = false;
            }
        }
    }

    /// Include the instruction that starts at a stop in collectors that were
    /// enabled there. One that is further along stays out.
    pub(crate) fn admit_start(&mut self, cut: Time) {
        if let Some(start) = self.live.start.as_mut()
            && start.at.edge + 1 == cut.edge
        {
            start.trace |= self.trace.is_some();
            start.profile |= self.live.profiler.is_some();
        }
    }

    pub(crate) fn clear_profiler(&mut self) -> Result<(), DebugError> {
        let profile = self.live.profiler.as_mut().ok_or(DebugError::Unavailable)?;
        **profile = Profile::default();
        if let Some(start) = self.live.start.as_mut() {
            start.profile = false;
        }
        self.profile_epoch = self.profile_epoch.wrapping_add(1);
        Ok(())
    }

    pub(crate) fn profiler_view(&self) -> Result<ProfilerView, DebugError> {
        let profile = self.live.profiler.as_ref().ok_or(DebugError::Unavailable)?;
        Ok(ProfilerView {
            epoch: self.profile_epoch,
            through: profile.through,
            gaps: profile.gaps,
            tick_label: "reference ticks",
            cpus: vec![(PCFX_V810, profile.totals.view())],
        })
    }

    pub(crate) const fn audio_cd_counters(&self) -> Option<top_host_api::PcfxAudioCdCounters> {
        self.live.audio_cd
    }

    pub(crate) fn set_audio_cd_tracking(&mut self, enabled: bool) {
        if enabled {
            self.live.audio_cd.get_or_insert_default();
        } else {
            self.live.audio_cd = None;
        }
    }

    pub(super) fn audio_cd_event(&mut self, space: u16, sampled: u32) {
        if let Some(counters) = &mut self.live.audio_cd {
            match space {
                top_core::pcfx::debug::ADPCM_WORDS => {
                    counters.adpcm_words = counters.adpcm_words.saturating_add(u64::from(sampled));
                }
                top_core::pcfx::debug::CDDA_PAIR => {
                    counters.cdda_pairs = counters.cdda_pairs.saturating_add(1);
                    counters.cdda_nonzero_pairs = counters
                        .cdda_nonzero_pairs
                        .saturating_add(u64::from(sampled));
                }
                _ => {}
            }
        }
    }

    pub(crate) fn timing_enabled(&self) -> bool {
        self.live.timing.is_some()
    }

    pub(crate) fn set_timing(&mut self, enabled: bool) {
        if self.timing_enabled() != enabled {
            self.live.timing = enabled.then(Timing::default);
        }
    }

    pub(crate) fn clear_timing(&mut self) -> Result<(), DebugError> {
        *self.live.timing.as_mut().ok_or(DebugError::Unavailable)? = Timing::default();
        Ok(())
    }

    pub(crate) fn timing_view(
        &self,
    ) -> Result<top_host_api::pcfx_timing::PcfxTimingView, DebugError> {
        self.live
            .timing
            .as_ref()
            .map(Timing::view)
            .ok_or(DebugError::Unavailable)
    }

    pub(super) fn timing_event(&mut self, item: PcfxTraceItem) {
        if let Some(timing) = self.live.timing.as_mut() {
            timing.trace(item);
        }
    }

    pub(super) fn cache_eviction(&mut self, blocks: u8) {
        if let Some(timing) = self.live.timing.as_mut() {
            timing.eviction(blocks);
        }
    }

    pub(crate) fn faults_enabled(&self) -> bool {
        self.live.faults.is_some()
    }

    pub(crate) fn set_faults(&mut self, enabled: bool) {
        if self.faults_enabled() != enabled {
            self.live.faults = enabled.then(Faults::default);
        }
    }

    pub(crate) fn clear_faults(&mut self) {
        if let Some(faults) = self.live.faults.as_mut() {
            *faults = Faults::default();
        }
    }

    pub(crate) fn fault_view(&self) -> Result<GuestFaultsView, DebugError> {
        let faults = self.live.faults.as_ref().ok_or(DebugError::Unavailable)?;
        Ok(GuestFaultsView {
            found: faults.found.into_iter().flatten().collect(),
            ram_armed: false,
        })
    }

    pub(crate) fn take_fault(&mut self) -> Option<GuestDiagnostic> {
        let faults = self.live.faults.as_mut()?;
        let rule = faults.pending.iter().position(|&pending| pending)?;
        faults.pending[rule] = false;
        faults.found[rule]
    }
}

const fn storage_space(region: PcfxBusRegion) -> Option<AddressSpace> {
    match region {
        PcfxBusRegion::Dram => Some(PCFX_DRAM),
        PcfxBusRegion::Bios => Some(PCFX_BIOS),
        PcfxBusRegion::InternalBackup => Some(PCFX_INTERNAL_BACKUP),
        PcfxBusRegion::FxBmp => Some(PCFX_FXBMP),
        _ => None,
    }
}

#[cfg(test)]
mod audio_cd_tests {
    use super::Capture;
    use top_core::pcfx::debug::{ADPCM_WORDS, CDDA_PAIR};
    use top_host_api::PcfxAudioCdCounters;

    #[test]
    fn audio_cd_counts_only_retained_activity_while_enabled() {
        let mut capture = Capture::default();
        capture.audio_cd_event(ADPCM_WORDS, 2);
        assert!(capture.audio_cd_counters().is_none());
        assert!(!capture.active());

        capture.set_audio_cd_tracking(true);
        assert!(capture.active());
        capture.audio_cd_event(ADPCM_WORDS, 2);
        let mark = capture.mark();
        capture.audio_cd_event(CDDA_PAIR, 1);
        capture.rewind(&mark);
        capture.audio_cd_event(CDDA_PAIR, 0);
        let counters = capture.audio_cd_counters().unwrap();
        assert_eq!(counters.adpcm_words, 2);
        assert_eq!(counters.cdda_pairs, 1);
        assert_eq!(counters.cdda_nonzero_pairs, 0);

        capture.discontinuity();
        assert_eq!(
            capture.audio_cd_counters(),
            Some(PcfxAudioCdCounters::default())
        );
        capture.set_audio_cd_tracking(false);
        assert!(!capture.active());
    }
}
