// SPDX-License-Identifier: MPL-2.0
//! Shared non-generic MD observer multiplexer (`ADR-0004` #8, #96). Debug
//! collector combinations route through `SharedObserver` for both
//! `Inspect` and the stoppable fast pass (`FastInspect`), leaving
//! `Play` and the plain `Mux` breakpoint path unshared and untouched.
use alloc::{boxed::Box, vec::Vec};
use core::any::Any;
use top_core::{
    Flow, MdRamWrite, Observer, ProbeEvent, Rewind, RuleMatch, Time, bus_probes,
    observe::{InstructionStart, ObservationFact, RegisterSample, StackBoundary},
};
use top_probe::MdDebugReason;

type Matches = Vec<RuleMatch<MdDebugReason>>;
type Stop<'a> = dyn FnMut(u16, Time, u64, u16, Matches) + 'a;

// These collectors use MD-specific facts and probes. A rewind mark belongs to
// the same collector stack for the lifetime of a single run.
pub(super) struct SharedObserver<'a>(&'a mut dyn Collectors, bool);

impl<'a> SharedObserver<'a> {
    pub(super) fn new(base: &'a mut dyn Collectors) -> Self {
        let raster = base.wants_vdp_raster();
        Self(base, raster)
    }
}

pub(super) trait Collectors {
    fn mark(&mut self) -> Box<dyn Any>;
    fn rewind(&mut self, mark: &dyn Any);
    fn finish(&mut self, from: Time, until: Time, stop: &mut Stop<'_>) -> Time;
    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Matches>;
    fn stack(&mut self, master: u8, event: StackBoundary, bank: u16);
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
        self.0.mark()
    }
    fn rewind(&mut self, mark: &Self::Mark) {
        self.0.rewind(mark.as_ref());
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
    const MD_RAM_WRITES: bool = true;
    const MD_EVENTS: bool = true;
    const RULE_EVENTS: bool = true;

    fn wants_vdp_fifo(&self) -> bool {
        self.0.wants_vdp_fifo()
    }

    fn md_vdp_fifo(&self, event: top_core::VdpFifoEvent) {
        self.0.vdp_fifo(event);
    }

    const VDP_RASTER: bool = true;
    fn wants_vdp_raster(&self) -> bool {
        self.1
    }
    fn md_vdp_raster(&self, event: top_core::av::md_raster::MdRasterEvent) {
        self.0.vdp_raster(event);
    }

    const BUS_IRQ_TELEMETRY: bool = true;
    fn wants_bus_irq(&self) -> bool {
        self.0.wants_bus_irq()
    }
    fn md_bus_irq(&self, event: top_core::BusIrqEvent) {
        self.0.bus_irq(event);
    }

    fn apply(&mut self, _: u16, _: &top_core::Apply) {}
    fn event(&mut self, _: u8, _: &top_core::Event) {}
    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Matches> {
        self.0.probe(event, resumed)
    }
    fn md_finish(
        &mut self,
        from: Time,
        until: Time,
        mut stop: impl FnMut(u16, Time, u64, u16, Matches),
    ) -> Time {
        self.0.finish(from, until, &mut stop)
    }
    fn md_stack(&mut self, master: u8, event: StackBoundary, bank: u16) {
        self.0.stack(master, event, bank);
    }
    fn md_ram_write(&mut self, write: MdRamWrite) {
        self.0.ram_write(write);
    }
    fn md_instruction(&self, master: u8, start: InstructionStart) {
        self.0.instruction(master, start);
    }
    fn md_bytes(&self, master: u8, address: u32, bytes: &[u8]) {
        self.0.bytes(master, address, bytes);
    }
    fn md_announced_handler(&self, fact: &ObservationFact) {
        self.0.announced_handler(fact);
    }
    fn md_fact(&self, fact: ObservationFact) {
        self.0.fact(&fact);
    }
    fn wants_pc_registers(&self, master: u8, pc: u32) -> bool {
        self.0.wants_registers(master, pc)
    }
    fn md_registers(&mut self, regs: Option<RegisterSample>) {
        self.0.registers(regs);
    }
}

impl top_core::snes::DebugObserver for SharedObserver<'_> {
    fn cpu_access(&mut self, beat: top_core::snes::BusBeat) -> bool {
        top_core::snes::logical_access(beat)
            .is_some_and(|event| matches!(self.0.probe(&event, false), Flow::Stop(_)))
    }
}
