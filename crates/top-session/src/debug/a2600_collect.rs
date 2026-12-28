// SPDX-License-Identifier: MPL-2.0
//! The instruction collectors of the Atari 2600 debugger: trace, Code/Data Logger and
//! profiler (`docs/debug-atari-2600.md`).
//!
//! The one observer feeds them from three sources: the instruction start (`Insn`), the
//! registers the board reports with it, and what each bus cycle was for and which storage
//! it reached (`Observer::cycle_backing`, delivered just before the cycle's `After`).
//! Opt-in: with no collector the observer holds none, the board reports nothing and an
//! unarmed run is untouched.
//!
//! An instruction is assembled from its cycles: the opcode fetch gives the length, and the
//! operand cycles, in order, give the other bytes. It is complete when its last byte has
//! arrived, and the trace and the logger take it then. A stop inside an instruction leaves
//! it open for the next run. The profiler needs the cost, which is known when the next
//! instruction starts, and the entry of a call, which is known when the target's opcode
//! fetch reports its bank, so a finished instruction waits one step for its successor.
//!
//! Everything here follows the observer's marks: a pass the core withdraws and replays
//! leaves no trace entry, no flag and no staged instruction behind.

use alloc::{boxed::Box, vec::Vec};
use top_core::{
    CycleBacking, CycleKind, CycleRole, a2600::BACKING_ROM, a5200::debug_bus::Interrupt,
};
use top_host_api::{
    A2600ProfilerView, CdlConfig, DebugError, MAX_TRACE_BYTES, ProfileAddress, SourceId, Time,
    TraceConfig, TraceCpuMask, TraceEntry, TraceLogView, TraceRegisters,
};
use top_probe::mos6502::{self, Flow as Transfer};

use super::a2600::M6507;
use super::a2600_cdl::{Cdl, Mark as CdlMark};
use super::a2600_profiler::{Flow, Profiler, Retired, Stage};
use super::trace::TraceBuffer;

/// The instruction in assembly.
#[derive(Clone, Copy)]
struct Open {
    pc: u32,
    at: u64,
    end: Option<u64>,
    regs: Option<[u16; 6]>,
    opcode: Option<u8>,
    bytes: [u8; 3],
    backing: [Option<CycleBacking>; 3],
    len: u8,
    got: u8,
}

impl Open {
    fn address(&self) -> ProfileAddress {
        ProfileAddress {
            context: None,
            pc: self.pc,
            bank: self.backing[0]
                .filter(|b| b.space == BACKING_ROM)
                .map(|b| b.bank),
        }
    }
}

/// An instruction that has run, waiting for its successor to name where control went.
#[derive(Clone, Copy)]
struct Done {
    address: ProfileAddress,
    opcode: u8,
    ticks: u64,
}

/// Trace entries of the run in flight.
pub(crate) struct TraceFeed {
    registers: bool,
    entries: Vec<TraceEntry>,
}

impl TraceFeed {
    pub(crate) fn new(registers: bool) -> Self {
        Self {
            registers,
            entries: Vec::new(),
        }
    }

    pub(crate) fn take(&mut self) -> Vec<TraceEntry> {
        core::mem::take(&mut self.entries)
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }
}

/// What a withdrawn pass restores.
#[derive(Clone, Copy)]
pub(crate) struct Snapshot {
    open: Option<Open>,
    done: Option<Done>,
    regs: Option<[u16; 6]>,
    note: Option<(CycleRole, Option<CycleBacking>)>,
    interrupt: Option<Interrupt>,
    trace: usize,
    cdl: Option<CdlMark>,
    stage: (usize, u64),
}

#[derive(Default)]
pub(crate) struct Collector {
    open: Option<Open>,
    done: Option<Done>,
    regs: Option<[u16; 6]>,
    note: Option<(CycleRole, Option<CycleBacking>)>,
    interrupt: Option<Interrupt>,
    pub(crate) trace: Option<TraceFeed>,
    pub(crate) cdl: Option<Cdl>,
    pub(crate) profile: Option<Stage>,
}

impl Collector {
    /// Whether any collector is on.
    pub(crate) const fn active(&self) -> bool {
        self.trace.is_some() || self.cdl.is_some() || self.profile.is_some()
    }

    /// Forget the instruction in flight, as a stretch of unobserved execution does.
    pub(crate) fn forget(&mut self) {
        self.open = None;
        self.done = None;
        self.regs = None;
        self.note = None;
        self.interrupt = None;
    }

    pub(crate) fn registers(&mut self, registers: [u16; 6]) {
        self.regs = Some(registers);
    }

    pub(crate) fn note(&mut self, role: CycleRole, backing: Option<CycleBacking>) {
        self.note = Some((role, backing));
    }

    /// An instruction starts at `pc`, its fetch granted at edge `at`.
    pub(crate) fn insn(&mut self, pc: u32, at: u64) {
        // An instruction that never reported its last byte (a stretch the observer did not
        // see) can say nothing for the trace or the logger, and nothing for the cost.
        self.done = self.open.take().and_then(|open| {
            Some(Done {
                address: open.address(),
                opcode: open.opcode?,
                ticks: open.end.unwrap_or(at).saturating_sub(open.at),
            })
        });
        self.open = Some(Open {
            pc,
            at,
            end: None,
            regs: self.regs.take(),
            opcode: None,
            bytes: [0; 3],
            backing: [None; 3],
            len: 0,
            got: 0,
        });
    }

    pub(crate) fn instruction_end(&mut self, at: u64) {
        if let Some(open) = &mut self.open {
            open.end = Some(at);
        }
    }

    pub(crate) fn interrupt(&mut self, source: Interrupt) {
        self.interrupt = Some(source);
    }

    pub(crate) fn reset(&mut self) {
        self.forget();
        if let Some(stage) = &mut self.profile {
            stage.reset();
        }
    }

    /// A bus cycle completed with `byte`.
    pub(crate) fn cycle(&mut self, kind: CycleKind, byte: u8) {
        let (role, backing) = self.note.take().unwrap_or((CycleRole::Dummy, None));
        match role {
            CycleRole::Opcode if kind == CycleKind::Fetch => self.opcode(byte, backing),
            CycleRole::Operand => self.operand(byte, backing),
            CycleRole::Data => {
                if let Some(cdl) = &mut self.cdl {
                    cdl.access(backing, kind == CycleKind::Write);
                }
            }
            CycleRole::Opcode | CycleRole::Dummy => {}
        }
    }

    pub(crate) fn sally_probe<P>(
        &mut self,
        event: &top_core::ProbeEvent,
        ctx: &top_core::a5200::debug_bus::Context<P>,
    ) {
        use top_core::{ProbeEvent, a5200::debug_bus::AccessRole};

        match *event {
            ProbeEvent::Insn { pc, at, .. } => {
                self.registers(ctx.registers);
                self.insn(pc, at);
            }
            ProbeEvent::InsnEnd { at, .. } => self.instruction_end(at),
            ProbeEvent::After {
                addr,
                kind,
                data,
                at,
                ..
            } => {
                let Some(role) = ctx.access_role else { return };
                let role = match role {
                    AccessRole::Opcode => CycleRole::Opcode,
                    AccessRole::Operand => CycleRole::Operand,
                    AccessRole::Dummy => CycleRole::Dummy,
                    AccessRole::Data
                    | AccessRole::StackPush
                    | AccessRole::StackPull
                    | AccessRole::Vector => CycleRole::Data,
                };
                // Logging can begin after the opcode grant but before its transfer.
                if role == CycleRole::Opcode
                    && self
                        .open
                        .is_none_or(|open| open.pc != addr || open.opcode.is_some())
                {
                    self.registers(ctx.registers);
                    self.insn(addr, at);
                }
                self.note(role, ctx.backing);
                self.cycle(kind, data.to_le_bytes()[0]);
            }
            _ => {}
        }
    }

    fn opcode(&mut self, byte: u8, backing: Option<CycleBacking>) {
        let Some(open) = self.open.as_mut().filter(|open| open.opcode.is_none()) else {
            return;
        };
        let len = u8::try_from(mos6502::instruction_len(byte)).expect("at most three bytes");
        open.opcode = Some(byte);
        open.bytes[0] = byte;
        open.backing[0] = backing;
        open.len = len;
        open.got = 1;
        let address = open.address();
        // The predecessor now knows where control went.
        let interrupt = self.interrupt.take();
        if let (Some(done), Some(stage)) = (self.done.take(), &mut self.profile) {
            stage.push(Retired {
                address: done.address,
                ticks: done.ticks,
                flow: match mos6502::flow(done.opcode) {
                    Transfer::Call | Transfer::Break if interrupt.is_none() => Flow::Call(address),
                    Transfer::Return => Flow::Return,
                    _ => Flow::Plain,
                },
            });
        }
        if let Some(source) = interrupt
            && let Some(stage) = &mut self.profile
        {
            stage.interrupt(source, address);
        }
        if len == 1 {
            self.complete();
        }
    }

    fn operand(&mut self, byte: u8, backing: Option<CycleBacking>) {
        let Some(open) = self
            .open
            .as_mut()
            .filter(|open| open.opcode.is_some() && open.got < open.len)
        else {
            return;
        };
        let index = usize::from(open.got);
        open.bytes[index] = byte;
        open.backing[index] = backing;
        open.got += 1;
        if open.got == open.len {
            self.complete();
        }
    }

    /// The instruction in assembly has all its bytes.
    fn complete(&mut self) {
        let Some(open) = self.open.as_ref() else {
            return;
        };
        let len = usize::from(open.len);
        if let Some(cdl) = &mut self.cdl {
            for index in 0..len {
                cdl.instruction_byte(open.backing[index], index == 0);
            }
        }
        if let Some(feed) = &mut self.trace {
            let mut bytes = [0; MAX_TRACE_BYTES];
            bytes[..len].copy_from_slice(&open.bytes[..len]);
            feed.entries.push(TraceEntry {
                context: None,
                snes: None,
                seq: 0,
                cut: Time::md(open.at),
                source: M6507,
                pc: open.pc,
                bank: open.address().bank,
                bytes,
                len: open.len,
                registers: open
                    .regs
                    .filter(|_| feed.registers)
                    .map(|[_, a, x, y, s, p]| TraceRegisters::Mos6502 {
                        a: a.to_le_bytes()[0],
                        x: x.to_le_bytes()[0],
                        y: y.to_le_bytes()[0],
                        s: s.to_le_bytes()[0],
                        p: p.to_le_bytes()[0],
                    }),
            });
        }
    }

    pub(crate) fn mark(&self) -> Snapshot {
        Snapshot {
            open: self.open,
            done: self.done,
            regs: self.regs,
            note: self.note,
            interrupt: self.interrupt,
            trace: self.trace.as_ref().map_or(0, |feed| feed.entries.len()),
            cdl: self.cdl.as_ref().map(Cdl::mark),
            stage: self.profile.as_ref().map_or((0, 0), Stage::mark),
        }
    }

    pub(crate) fn rewind(&mut self, mark: &Snapshot) {
        self.open = mark.open;
        self.done = mark.done;
        self.regs = mark.regs;
        self.note = mark.note;
        self.interrupt = mark.interrupt;
        if let Some(feed) = &mut self.trace {
            feed.entries.truncate(mark.trace);
        }
        if let (Some(cdl), Some(cdl_mark)) = (&mut self.cdl, mark.cdl) {
            cdl.rewind(cdl_mark);
        }
        if let Some(stage) = &mut self.profile {
            stage.rewind(mark.stage);
        }
    }
}

/// The session's side of the collectors: the retained trace ring, the profiler totals and
/// the epochs. The observer holds what a pass is still allowed to withdraw.
#[derive(Default)]
pub(crate) struct Collected {
    trace: Option<TraceBuffer>,
    trace_seq: u64,
    trace_epoch: u64,
    profiler: Option<Profiler>,
    profiler_epoch: u64,
    cdl_epoch: u64,
}

impl Collected {
    /// Drop the collector when none of the three is on, so that the board stops
    /// reporting what nobody reads.
    fn release(collector: &mut Option<Box<Collector>>) {
        if collector.as_ref().is_some_and(|c| !c.active()) {
            *collector = None;
        }
    }

    pub(crate) fn trace_config(&self) -> Option<TraceConfig> {
        self.trace.as_ref().map(TraceBuffer::config)
    }

    pub(crate) fn trace_view(&self) -> TraceLogView {
        self.trace
            .as_ref()
            .map_or_else(TraceLogView::default, TraceBuffer::view)
    }

    pub(crate) fn set_trace(
        &mut self,
        collector: &mut Option<Box<Collector>>,
        config: Option<TraceConfig>,
        cpu: TraceCpuMask,
    ) -> Result<(), DebugError> {
        if let Some(config) = config {
            if !config.is_valid_for(cpu) {
                return Err(DebugError::InvalidTarget);
            }
            if self.trace_config() == Some(config) {
                return Ok(());
            }
            self.trace_epoch = self.trace_epoch.wrapping_add(1);
            let next = self
                .trace
                .as_ref()
                .map_or(self.trace_seq, TraceBuffer::next_seq);
            self.trace = Some(TraceBuffer::new(config, self.trace_epoch, next));
            collector.get_or_insert_with(Box::default).trace =
                Some(TraceFeed::new(config.capture_registers));
            return Ok(());
        }
        if let Some(buffer) = self.trace.take() {
            self.trace_seq = buffer.next_seq();
        }
        if let Some(collector) = collector {
            collector.trace = None;
        }
        Self::release(collector);
        Ok(())
    }

    pub(crate) fn clear_trace(&mut self) -> Result<(), DebugError> {
        self.trace_epoch = self.trace_epoch.wrapping_add(1);
        self.trace
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .clear(self.trace_epoch);
        Ok(())
    }

    pub(crate) fn cdl(collector: Option<&Collector>) -> Option<&Cdl> {
        collector?.cdl.as_ref()
    }

    pub(crate) fn set_cdl(
        &mut self,
        collector: &mut Option<Box<Collector>>,
        config: Option<CdlConfig>,
        rom_len: usize,
        cart_ram_len: usize,
    ) -> Result<(), DebugError> {
        self.configure_cdl(collector, config, TraceCpuMask::M6507, |config, epoch| {
            Cdl::new(config, rom_len, cart_ram_len, epoch)
        })
    }

    pub(crate) fn configure_cdl(
        &mut self,
        collector: &mut Option<Box<Collector>>,
        config: Option<CdlConfig>,
        cpu: TraceCpuMask,
        create: impl FnOnce(CdlConfig, u64) -> Cdl,
    ) -> Result<(), DebugError> {
        if let Some(config) = config {
            if config.cpus != cpu {
                return Err(DebugError::InvalidTarget);
            }
            if Self::cdl(collector.as_deref()).is_some_and(|cdl| cdl.config() == config) {
                return Ok(());
            }
            self.cdl_epoch = self.cdl_epoch.wrapping_add(1);
            collector.get_or_insert_with(Box::default).cdl = Some(create(config, self.cdl_epoch));
            return Ok(());
        }
        if let Some(collector) = collector {
            collector.cdl = None;
        }
        self.cdl_epoch = self.cdl_epoch.wrapping_add(1);
        Self::release(collector);
        Ok(())
    }

    pub(crate) fn clear_cdl(
        &mut self,
        collector: &mut Option<Box<Collector>>,
    ) -> Result<(), DebugError> {
        self.cdl_epoch = self.cdl_epoch.wrapping_add(1);
        collector
            .as_mut()
            .and_then(|c| c.cdl.as_mut())
            .ok_or(DebugError::Unavailable)?
            .clear(self.cdl_epoch);
        Ok(())
    }

    pub(crate) fn profiler_enabled(&self) -> bool {
        self.profiler.is_some()
    }

    pub(crate) fn set_profiler(&mut self, collector: &mut Option<Box<Collector>>, enabled: bool) {
        if enabled == self.profiler_enabled() {
            return;
        }
        if enabled {
            self.profiler_epoch = self.profiler_epoch.wrapping_add(1);
            self.profiler = Some(Profiler::new(self.profiler_epoch));
            collector.get_or_insert_with(Box::default).profile = Some(Stage::default());
        } else {
            self.profiler = None;
            if let Some(collector) = collector {
                collector.profile = None;
            }
            Self::release(collector);
        }
    }

    pub(crate) fn profiler_view(&self) -> Result<A2600ProfilerView, DebugError> {
        self.profiler
            .as_ref()
            .map(Profiler::view)
            .ok_or(DebugError::Unavailable)
    }

    pub(crate) fn interrupt_profile(
        &self,
    ) -> Result<Vec<top_host_api::A5200InterruptProfile>, DebugError> {
        self.profiler
            .as_ref()
            .map(Profiler::interrupts)
            .ok_or(DebugError::Unavailable)
    }

    pub(crate) fn clear_profiler(
        &mut self,
        collector: &mut Option<Box<Collector>>,
    ) -> Result<(), DebugError> {
        self.profiler
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .clear();
        if let Some(stage) = collector.as_mut().and_then(|c| c.profile.as_mut()) {
            stage.clear();
        }
        Ok(())
    }

    /// A run starts. One that does not follow the last observed one lost the
    /// instruction in flight and the stack context.
    pub(crate) fn begin(&mut self, collector: &mut Option<Box<Collector>>, continuous: bool) {
        let Some(collector) = collector else {
            return;
        };
        if !continuous {
            collector.forget();
            if let Some(profiler) = &mut self.profiler {
                profiler.gap();
            }
        }
        if let Some(feed) = &mut collector.trace {
            feed.clear();
        }
        if let Some(stage) = &mut collector.profile {
            stage.clear();
        }
    }

    /// A run ended at `cut`. A pass the machine kept publishes what it collected.
    pub(crate) fn end(
        &mut self,
        collector: &mut Option<Box<Collector>>,
        cut: Time,
        kept: bool,
        source: SourceId,
    ) {
        let Some(collector) = collector else {
            return;
        };
        if let Some(feed) = &mut collector.trace {
            let entries = feed.take();
            if let (true, Some(buffer)) = (kept, &mut self.trace) {
                for mut entry in entries {
                    entry.source = source;
                    buffer.record(entry);
                }
            }
        }
        if let Some(cdl) = &mut collector.cdl {
            if kept {
                cdl.commit();
            } else {
                cdl.abort();
            }
        }
        if let (Some(stage), Some(profiler)) = (&mut collector.profile, &mut self.profiler) {
            if kept {
                profiler.apply(stage);
                profiler.set_through(cut);
            } else {
                stage.clear();
            }
        }
    }

    /// A load, a rewind or a reset: what was collected describes another timeline.
    pub(crate) fn timeline_changed(&mut self, collector: &mut Option<Box<Collector>>) {
        if let Some(buffer) = &mut self.trace {
            self.trace_epoch = self.trace_epoch.wrapping_add(1);
            buffer.clear(self.trace_epoch);
        }
        if let Some(profiler) = &mut self.profiler {
            profiler.clear();
        }
        if let Some(cdl) = collector.as_mut().and_then(|c| c.cdl.as_mut()) {
            // The flags describe the program, which a load does not change, so they stay.
            self.cdl_epoch = self.cdl_epoch.wrapping_add(1);
            cdl.set_epoch(self.cdl_epoch);
        }
        if let Some(collector) = collector {
            collector.forget();
        }
    }

    /// Entering an integrity claim drops every collector.
    pub(crate) fn clear(&mut self, collector: &mut Option<Box<Collector>>) {
        self.trace = None;
        self.profiler = None;
        *collector = None;
    }
}
