// SPDX-License-Identifier: MPL-2.0
//! The general access observer runs directly. When extra collectors are armed,
//! their callbacks share one MD scheduler instantiation.
use super::{Book, WriterObserver, Writers, cdl, dma_fifo, kdebug, run_armed, trace};
use alloc::{boxed::Box, vec::Vec};
use core::any::Any;
use top_core::{
    Flow, Inspect, Md, MdMachine, MdRamWrite, Observer, ProbeEvent, Rewind, RuleMatch, RunOutcome,
    Slot, System, Time,
    av::{AudioSink, FrameSink},
    bus_probes,
    observe::{InstructionStart, ObservationFact, RegisterSample, StackBoundary},
};
use top_probe::{MdDebugReason, access::AccessObserver};

#[allow(clippy::type_complexity)] // Fixed observer-layer tuple, as in debug.rs.
pub(super) fn run_access_rules(
    (exec, writers): (&mut Inspect<AccessObserver<'_>>, Option<&mut Writers>),
    book: &mut Book,
    observation: (
        Option<&mut crate::Observation>,
        Option<&mut kdebug::Console>,
        Option<&mut trace::TraceLog>,
        Option<&mut cdl::CdlLog>,
        Option<&mut dma_fifo::DmaFifoLog>,
    ),
    system: &mut System<Md>,
    target: Time,
    (recovery, ceiling): (&mut Slot<MdMachine>, &mut Slot<MdMachine>),
    (video, audio): (&mut impl FrameSink, &mut impl AudioSink),
) -> RunOutcome<MdDebugReason> {
    if let Some(writers) = writers {
        exec.with_observer(
            |base| WriterObserver { base, writers },
            |exec| {
                run_armed::<_, true>(
                    exec,
                    book,
                    observation,
                    system,
                    target,
                    (recovery, ceiling),
                    (video, audio),
                )
            },
        )
    } else if observation.0.is_some()
        || observation.1.is_some()
        || observation.2.is_some()
        || observation.3.is_some()
        || observation.4.is_some()
        || !book.is_empty()
    {
        run_armed::<_, true>(
            exec,
            book,
            observation,
            system,
            target,
            (recovery, ceiling),
            (video, audio),
        )
    } else {
        system.run_stoppable(exec, target, recovery, ceiling, video, audio)
    }
}

type Matches = Vec<RuleMatch<MdDebugReason>>;
type Stop<'a> = dyn FnMut(u16, Time, u64, u16, Matches) + 'a;

// These collectors use MD-specific facts and probes. A rewind mark belongs to
// the same collector stack for the lifetime of a single run.
pub(super) struct SharedObserver<'a, const VDP_DMA_FIFO: bool>(pub(super) &'a mut dyn Collectors);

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
    fn vdp_fifo(&self, event: top_core::VdpFifoEvent);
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
    fn vdp_fifo(&self, event: top_core::VdpFifoEvent) {
        self.md_vdp_fifo(event);
    }
}

impl<const VDP_DMA_FIFO: bool> Rewind for SharedObserver<'_, VDP_DMA_FIFO> {
    type Mark = Box<dyn Any>;
    fn mark(&mut self) -> Self::Mark {
        self.0.mark()
    }
    fn rewind(&mut self, mark: &Self::Mark) {
        self.0.rewind(mark.as_ref());
    }
}

impl<const VDP_DMA_FIFO: bool> Observer for SharedObserver<'_, VDP_DMA_FIFO> {
    type Reason = Matches;
    const ENABLED: bool = true;
    const BUS_PROBES: u8 = bus_probes::WRITE | bus_probes::READ | bus_probes::RMW_WRITE;
    const BUS_STREAMS: bool = false;
    // Shared debug paths only (never Play): opt-in `VDP_DMA_FIFO` is enabled
    // only when a DMA/FIFO collector is active in this run.
    const VDP_DMA_FIFO: bool = VDP_DMA_FIFO;
    const STACK_BOUNDARIES: bool = true;
    const MD_RAM_WRITES: bool = true;
    const MD_EVENTS: bool = true;
    const RULE_EVENTS: bool = true;

    fn md_vdp_fifo(&self, event: top_core::VdpFifoEvent) {
        self.0.vdp_fifo(event);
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
