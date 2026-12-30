// SPDX-License-Identifier: MPL-2.0
//! Shared non-generic MD observer multiplexer (`ADR-0004` #8, #96). Debug
//! collector combinations route through `SharedObserver` for both
//! `Inspect` and the stoppable fast pass (`FastInspect`), leaving
//! `Play` and the plain `Mux` breakpoint path unshared and untouched.
use alloc::{boxed::Box, vec::Vec};
use core::any::Any;
use top_core::{
    Flow, MdRamWrite, Observer, ProbeEvent, Rewind, RuleMatch, Time, bus_probes,
    observe::{InstructionStart, MdLatches, ObservationFact, RegisterSample, StackBoundary},
};
use top_probe::MdDebugReason;

type Matches = Vec<RuleMatch<MdDebugReason>>;
type Stop<'a> = dyn FnMut(u16, Time, u64, u16, Matches) + 'a;

// These collectors use MD-specific facts and probes. A rewind mark belongs to
// the same collector stack for the lifetime of a single run.
enum Target<'a> {
    Md(&'a mut dyn Collectors),
    Snes(&'a mut dyn top_core::snes::DebugObserver),
}

pub(super) struct SharedObserver<'a>(Target<'a>, bool, Option<super::svp::Rules<'a>>);

impl<'a> SharedObserver<'a> {
    pub(super) fn new(base: &'a mut dyn Collectors) -> Self {
        let raster = base.wants_vdp_raster();
        Self(Target::Md(base), raster, None)
    }

    pub(super) fn with_svp(base: &'a mut dyn Collectors, rules: super::svp::Rules<'a>) -> Self {
        let mut observer = Self::new(base);
        observer.2 = Some(rules);
        observer
    }

    pub(super) fn snes(obs: &'a mut dyn top_core::snes::DebugObserver) -> Self {
        Self(Target::Snes(obs), false, None)
    }
}

pub(super) trait Collectors {
    fn mark(&mut self) -> Box<dyn Any>;
    fn rewind(&mut self, mark: &dyn Any);
    fn finish(&mut self, from: Time, until: Time, stop: &mut Stop<'_>) -> Time;
    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Matches>;
    fn stack(&mut self, master: u8, event: StackBoundary, bank: u16);
    fn wants_origins(&self) -> bool;
    fn origin(&mut self, origin: top_core::observe::MdOrigin);
    fn latches(&mut self, latches: MdLatches);
    fn ram_write(&mut self, write: MdRamWrite);
    fn instruction(&self, master: u8, start: InstructionStart);
    fn bytes(&self, master: u8, address: u32, bytes: &[u8]);
    fn announced_handler(&self, fact: &ObservationFact);
    fn fact(&self, fact: &ObservationFact);
    fn wants_registers(&self, master: u8, pc: u32) -> bool;
    fn registers(&mut self, regs: Option<RegisterSample>);
    fn wants_vdp_fifo(&self) -> bool;
    fn vdp_fifo(&self, event: top_core::VdpFifoEvent);
    fn wants_vdp_raster(&self) -> bool;
    fn vdp_raster(&self, event: top_core::av::md_raster::MdRasterEvent);
    fn wants_bus_irq(&self) -> bool;
    fn bus_irq(&self, event: top_core::BusIrqEvent);
}

impl<O> Collectors for O
where
    O: Observer<Reason = Matches> + Rewind,
    O::Mark: 'static,
{
    fn mark(&mut self) -> Box<dyn Any> {
        Box::new(Rewind::mark(self))
    }
    fn rewind(&mut self, mark: &dyn Any) {
        Rewind::rewind(
            self,
            mark.downcast_ref().expect("mark belongs to this observer"),
        );
    }
    fn finish(&mut self, from: Time, until: Time, stop: &mut Stop<'_>) -> Time {
        self.md_finish(from, until, stop)
    }
    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Matches> {
        if O::BUS_PROBES & bus_probes::READ == 0
            && let ProbeEvent::AfterWithStatus {
                master,
                addr,
                size,
                pc,
                data,
                kind,
                at,
                ..
            } = *event
        {
            if O::BUS_PROBES == bus_probes::NONE || !kind.is_write() {
                return Flow::Continue;
            }
            return Observer::probe(
                self,
                &ProbeEvent::After {
                    master,
                    addr,
                    size,
                    pc,
                    data,
                    kind,
                    at,
                },
                resumed,
            );
        }
        Observer::probe(self, event, resumed)
    }
    fn stack(&mut self, master: u8, event: StackBoundary, bank: u16) {
        self.md_stack(master, event, bank);
    }
    fn wants_origins(&self) -> bool {
        O::ENABLED && O::PHYSICAL_EVIDENCE && self.wants_physical_evidence()
    }
    fn origin(&mut self, origin: top_core::observe::MdOrigin) {
        self.md_origin(origin);
    }
    fn latches(&mut self, latches: MdLatches) {
        self.md_latches(latches);
    }
    fn ram_write(&mut self, write: MdRamWrite) {
        self.md_ram_write(write);
    }
    fn instruction(&self, master: u8, start: InstructionStart) {
        self.md_instruction(master, start);
    }
    fn bytes(&self, master: u8, address: u32, bytes: &[u8]) {
        self.md_bytes(master, address, bytes);
    }
    fn announced_handler(&self, fact: &ObservationFact) {
        self.md_announced_handler(fact);
    }
    fn fact(&self, fact: &ObservationFact) {
        self.md_fact(*fact);
    }
    fn wants_registers(&self, master: u8, pc: u32) -> bool {
        self.wants_pc_registers(master, pc)
    }
    fn registers(&mut self, regs: Option<RegisterSample>) {
        self.md_registers(regs);
    }
    fn wants_vdp_fifo(&self) -> bool {
        Observer::wants_vdp_fifo(self)
    }
    fn vdp_fifo(&self, event: top_core::VdpFifoEvent) {
        self.md_vdp_fifo(event);
    }
    fn wants_vdp_raster(&self) -> bool {
        O::VDP_RASTER && Observer::wants_vdp_raster(self)
    }
    fn vdp_raster(&self, event: top_core::av::md_raster::MdRasterEvent) {
        self.md_vdp_raster(event);
    }
    fn wants_bus_irq(&self) -> bool {
        Observer::wants_bus_irq(self)
    }
    fn bus_irq(&self, event: top_core::BusIrqEvent) {
        self.md_bus_irq(event);
    }
}

impl Rewind for SharedObserver<'_> {
    type Mark = Box<dyn Any>;
    fn mark(&mut self) -> Self::Mark {
        match &mut self.0 {
            Target::Md(base) => base.mark(),
            Target::Snes(_) => Box::new(()),
        }
    }
    fn rewind(&mut self, mark: &Self::Mark) {
        if let Target::Md(base) = &mut self.0 {
            base.rewind(mark.as_ref());
        }
    }
}

impl Observer for SharedObserver<'_> {
    type Reason = Matches;
    const ENABLED: bool = true;
    const BUS_PROBES: u8 = bus_probes::WRITE | bus_probes::READ | bus_probes::RMW_WRITE;
    const BUS_STREAMS: bool = false;
    // Shared debug paths only (never Play): keep one monomorphized scheduler
    // instantiation across CDL and M4 telemetry collectors while
    // `wants_vdp_fifo()` gates per-dot FIFO tracking at runtime.
    const VDP_DMA_FIFO: bool = true;
    const STACK_BOUNDARIES: bool = true;
    const PHYSICAL_EVIDENCE: bool = true;
    // Use the shared storage callbacks for physical Work and Sound RAM.
    const MARS_ORIGINS: bool = true;
    fn wants_physical_evidence(&self) -> bool {
        matches!(&self.0, Target::Md(base) if base.wants_origins())
    }
    fn md_origin(&mut self, origin: top_core::observe::MdOrigin) {
        if let Target::Md(base) = &mut self.0 {
            base.origin(origin);
        }
    }
    const MD_LATCHES: bool = true;
    const MD_RAM_WRITES: bool = true;
    const MD_EVENTS: bool = true;
    const RULE_EVENTS: bool = true;

    fn wants_vdp_fifo(&self) -> bool {
        match &self.0 {
            Target::Md(base) => base.wants_vdp_fifo(),
            Target::Snes(_) => false,
        }
    }

    fn md_vdp_fifo(&self, event: top_core::VdpFifoEvent) {
        if let Target::Md(base) = &self.0 {
            base.vdp_fifo(event);
        }
    }

    const VDP_RASTER: bool = true;
    fn wants_vdp_raster(&self) -> bool {
        self.1
    }
    fn md_vdp_raster(&self, event: top_core::av::md_raster::MdRasterEvent) {
        if let Target::Md(base) = &self.0 {
            base.vdp_raster(event);
        }
    }

    const BUS_IRQ_TELEMETRY: bool = true;
    fn wants_bus_irq(&self) -> bool {
        match &self.0 {
            Target::Md(base) => base.wants_bus_irq(),
            Target::Snes(_) => false,
        }
    }
    fn md_bus_irq(&self, event: top_core::BusIrqEvent) {
        if let Target::Md(base) = &self.0 {
            base.bus_irq(event);
        }
    }

    fn apply(&mut self, _: u16, _: &top_core::Apply) {}
    fn event(&mut self, _: u8, _: &top_core::Event) {}
    fn wants_svp_probes(&self) -> bool {
        self.2.is_some()
    }
    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Matches> {
        if let Some(matches) = self.2.and_then(|rules| {
            rules.probe(event, |detail| match detail {
                top_host_api::StopDetail::Instruction { .. } => MdDebugReason::Breakpoint,
                _ => MdDebugReason::InstructionStep,
            })
        }) {
            return matches;
        }
        match &mut self.0 {
            Target::Md(base) => base.probe(event, resumed),
            Target::Snes(_) => Flow::Continue,
        }
    }
    fn md_finish(
        &mut self,
        from: Time,
        until: Time,
        mut stop: impl FnMut(u16, Time, u64, u16, Matches),
    ) -> Time {
        match &mut self.0 {
            Target::Md(base) => base.finish(from, until, &mut stop),
            Target::Snes(_) => until,
        }
    }
    fn md_stack(&mut self, master: u8, event: StackBoundary, bank: u16) {
        if let Target::Md(base) = &mut self.0 {
            base.stack(master, event, bank);
        }
    }
    fn md_latches(&mut self, latches: MdLatches) {
        if let Target::Md(base) = &mut self.0 {
            base.latches(latches);
        }
    }
    fn md_ram_write(&mut self, write: MdRamWrite) {
        if let Target::Md(base) = &mut self.0 {
            base.ram_write(write);
        }
    }
    fn md_instruction(&self, master: u8, start: InstructionStart) {
        if let Target::Md(base) = &self.0 {
            base.instruction(master, start);
        }
    }
    fn md_bytes(&self, master: u8, address: u32, bytes: &[u8]) {
        if let Target::Md(base) = &self.0 {
            base.bytes(master, address, bytes);
        }
    }
    fn md_announced_handler(&self, fact: &ObservationFact) {
        if let Target::Md(base) = &self.0 {
            base.announced_handler(fact);
        }
    }
    fn md_fact(&self, fact: ObservationFact) {
        if let Target::Md(base) = &self.0 {
            base.fact(&fact);
        }
    }
    fn wants_pc_registers(&self, master: u8, pc: u32) -> bool {
        match &self.0 {
            Target::Md(base) => base.wants_registers(master, pc),
            Target::Snes(_) => false,
        }
    }
    fn md_registers(&mut self, regs: Option<RegisterSample>) {
        if let Target::Md(base) = &mut self.0 {
            base.registers(regs);
        }
    }
}

impl top_core::snes::DebugObserver for SharedObserver<'_> {
    fn wants_raster_events(&self) -> bool {
        matches!(&self.0, Target::Snes(obs) if obs.wants_raster_events())
    }

    fn raster_event(&mut self, event: top_core::snes::RasterEvent) {
        if let Target::Snes(obs) = &mut self.0 {
            obs.raster_event(event);
        }
    }

    fn edge(&mut self, at: Time) {
        if let Target::Snes(obs) = &mut self.0 {
            obs.edge(at);
        }
    }

    fn bus(&mut self, beat: top_core::snes::BusBeat) {
        if let Target::Snes(obs) = &mut self.0 {
            obs.bus(beat);
        }
    }

    fn fault(&mut self, event: top_core::snes::FaultEvent) {
        if let Target::Snes(obs) = &mut self.0 {
            obs.fault(event);
        }
    }

    fn apu_cycle(&mut self, at: Time, cycle: top_core::snes::SpcCycle) {
        if let Target::Snes(obs) = &mut self.0 {
            obs.apu_cycle(at, cycle);
        }
    }

    fn wants_echo_writes(&self) -> bool {
        match &self.0 {
            Target::Md(_) => false,
            Target::Snes(obs) => obs.wants_echo_writes(),
        }
    }

    fn echo_write(&mut self, at: Time, address: u16, value: u8) {
        if let Target::Snes(obs) = &mut self.0 {
            obs.echo_write(at, address, value);
        }
    }

    fn apu_sample(&mut self, at: Time, stems: top_core::snes::SampleStems) {
        if let Target::Snes(obs) = &mut self.0 {
            obs.apu_sample(at, stems);
        }
    }

    fn audio_voice_mask(&self) -> u8 {
        match &self.0 {
            Target::Md(_) => u8::MAX,
            Target::Snes(obs) => obs.audio_voice_mask(),
        }
    }

    fn monitor_pcm(&mut self, sample: top_core::snes::SnesSample) {
        if let Target::Snes(obs) = &mut self.0 {
            obs.monitor_pcm(sample);
        }
    }

    fn wants_spc_capture(&self) -> bool {
        matches!(&self.0, Target::Snes(obs) if obs.wants_spc_capture())
    }

    fn spc_capture(&mut self, snapshot: top_core::snes::SpcSnapshot<'_>) {
        if let Target::Snes(obs) = &mut self.0 {
            obs.spc_capture(snapshot);
        }
    }

    fn pcm(&mut self, sample: top_core::snes::SnesSample) {
        if let Target::Snes(obs) = &mut self.0 {
            obs.pcm(sample);
        }
    }

    fn cpu_access(&mut self, beat: top_core::snes::BusBeat) -> bool {
        match &mut self.0 {
            Target::Md(base) => top_core::snes::logical_access(beat)
                .is_some_and(|event| matches!(base.probe(&event, false), Flow::Stop(_))),
            Target::Snes(obs) => obs.cpu_access(beat),
        }
    }

    fn wants_trace(&self) -> bool {
        match &self.0 {
            Target::Md(_) => false,
            Target::Snes(obs) => obs.wants_trace(),
        }
    }

    fn cpu_execute(&self, pc: u32) -> bool {
        match &self.0 {
            Target::Md(_) => false,
            Target::Snes(obs) => obs.cpu_execute(pc),
        }
    }

    fn sa1_execute(&self, pc: u32) -> bool {
        match &self.0 {
            Target::Md(_) => false,
            Target::Snes(obs) => obs.sa1_execute(pc),
        }
    }

    fn sa1_cycle(&mut self, at: Time, cycle: top_core::snes::Sa1Cycle) {
        if let Target::Snes(obs) = &mut self.0 {
            obs.sa1_cycle(at, cycle);
        }
    }

    fn apu_execute(&self, pc: u16) -> bool {
        match &self.0 {
            Target::Md(_) => false,
            Target::Snes(obs) => obs.apu_execute(pc),
        }
    }

    fn gsu_execute(&self, pc: u32) -> bool {
        match &self.0 {
            Target::Md(_) => false,
            Target::Snes(obs) => obs.gsu_execute(pc),
        }
    }

    fn cpu_fetch(
        &mut self,
        at: Time,
        pc: u32,
        opcode: u8,
        pins: top_core::snes::CpuCycleProposal,
        pre_regs: top_core::snes::CpuRegisters,
    ) {
        if let Target::Snes(obs) = &mut self.0 {
            obs.cpu_fetch(at, pc, opcode, pins, pre_regs);
        }
    }

    fn cpu_interrupt_start(&mut self, pre_pc: u32, pre_s: u16) {
        if let Target::Snes(obs) = &mut self.0 {
            obs.cpu_interrupt_start(pre_pc, pre_s);
        }
    }

    fn cpu_retired(
        &mut self,
        at: Time,
        next_pc: u32,
        regs: top_core::snes::CpuRegisters,
        dormant: top_core::snes::CpuDormant,
    ) -> bool {
        match &mut self.0 {
            Target::Md(_) => false,
            Target::Snes(obs) => obs.cpu_retired(at, next_pc, regs, dormant),
        }
    }

    fn cpu_interrupt(
        &mut self,
        at: Time,
        vector: u16,
        handler_pc: u32,
        regs: top_core::snes::CpuRegisters,
    ) -> bool {
        match &mut self.0 {
            Target::Md(_) => false,
            Target::Snes(obs) => obs.cpu_interrupt(at, vector, handler_pc, regs),
        }
    }

    fn cpu_wake(&mut self, at: Time, next_pc: u32, regs: top_core::snes::CpuRegisters) -> bool {
        match &mut self.0 {
            Target::Md(_) => false,
            Target::Snes(obs) => obs.cpu_wake(at, next_pc, regs),
        }
    }

    fn apu_access(
        &mut self,
        at: Time,
        cycle: top_core::snes::SpcCycle,
        role: top_core::snes::SpcCycleRole,
        ipl_enabled: bool,
        aram_writable: bool,
        pre_regs: top_core::snes::SpcRegisters,
    ) -> bool {
        match &mut self.0 {
            Target::Md(_) => false,
            Target::Snes(obs) => {
                obs.apu_access(at, cycle, role, ipl_enabled, aram_writable, pre_regs)
            }
        }
    }

    fn apu_retired(
        &mut self,
        at: Time,
        regs: top_core::snes::SpcRegisters,
        halted: Option<top_core::snes::SpcHalt>,
    ) -> bool {
        match &mut self.0 {
            Target::Md(_) => false,
            Target::Snes(obs) => obs.apu_retired(at, regs, halted),
        }
    }

    fn apu_reset(&mut self, at: Time) {
        if let Target::Snes(obs) = &mut self.0 {
            obs.apu_reset(at);
        }
    }

    fn nec_execute(&self, pc: u16) -> bool {
        match &self.0 {
            Target::Md(_) => false,
            Target::Snes(obs) => obs.nec_execute(pc),
        }
    }

    fn nec_retired(&mut self, at: Time, pc: u16, regs: top_core::snes::NecRegisters) -> bool {
        match &mut self.0 {
            Target::Md(_) => false,
            Target::Snes(obs) => obs.nec_retired(at, pc, regs),
        }
    }

    fn st018_execute(&self, pc: u32) -> bool {
        match &self.0 {
            Target::Md(_) => false,
            Target::Snes(obs) => obs.st018_execute(pc),
        }
    }

    fn st018_retired(&mut self, at: Time, pc: u32, regs: &top_core::snes::St018Registers) -> bool {
        match &mut self.0 {
            Target::Md(_) => false,
            Target::Snes(obs) => obs.st018_retired(at, pc, regs),
        }
    }

    fn cx4_execute(&self, pc: u32) -> bool {
        match &self.0 {
            Target::Md(_) => false,
            Target::Snes(obs) => obs.cx4_execute(pc),
        }
    }

    fn cx4_retired(&mut self, at: Time, pc: u32, regs: top_core::snes::Cx4Registers) -> bool {
        match &mut self.0 {
            Target::Md(_) => false,
            Target::Snes(obs) => obs.cx4_retired(at, pc, regs),
        }
    }
}
