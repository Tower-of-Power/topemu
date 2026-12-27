// SPDX-License-Identifier: MPL-2.0
//! The processor's bus, DMA channel 1 and the order of events (notes 1, 2
//! and 9).

use top_bus::{
    Access, Apply, Bus, Class, CycleKind, CycleReq, CycleStatus, Event, Finish, Limit, Master,
    ProbeEvent, RecordPhase, Reservation, SampleAt, SourceId, Stop, Timing, Transaction,
    observe::{StackBoundary, StackFlow},
};
use top_core::{ArbiterId, Exec, Execution, Resource, ResourceTable};
use top_disc::MediaFault;
use top_m68000::Inputs;
use top_scc68070::{
    dma::{BusSide, Device},
    frame::{FORMAT_LONG, OFFSET_FORMAT, OFFSET_SSW, VECTOR_FORMAT_ERROR, format_of},
};
use top_state::xxh64;
use top_time::Time;

use crate::board::{Board, DmaCycle, Sink, Target};

/// Bus master index of the processor.
pub const CPU: u8 = 0;

const BUS_RESOURCE: u16 = 0;

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(seed, b"CDI1 SCC68070/MCD212/CDIC, tie revision 1")
    });

/// The one static table of this board.
#[must_use]
pub const fn resource_table() -> &'static ResourceTable {
    &TABLE
}

impl Board {
    /// Whether nobody occupies the external bus.
    fn bus_is_free(&self) -> bool {
        self.wires.transaction.phase() != RecordPhase::Granted
            && self.wires.dma_cycle.is_none()
            && !self.wires.locked
    }

    /// Gives the bus to DMA channel 1 when the CDIC asks and the channel is
    /// started. Nothing on this board asks channel 2 for anything.
    fn start_dma(&mut self, at: u64, sink: &mut impl Sink) {
        if self.wires.dma_request.is_none() || self.align(at) != at || !self.bus_is_free() {
            return;
        }
        let Some(operand) = self.chip.dma[0].operand(0) else {
            return;
        };
        self.sync_video(at, sink);
        let (target, _) = self.resolve_dma(operand.memory_address);
        self.wires.dma_cycle = Some(DmaCycle {
            end: self
                .cycle_clocks(target, false)
                .map(|clocks| at + u64::from(clocks) * self.clock()),
            fault: target == Target::Nobody,
        });
    }

    fn finish_dma(&mut self, at: u64, sink: &mut impl Sink) {
        let cycle = self.wires.dma_cycle.take();
        let operand = self.chip.dma[0].operand(0);
        // Consume this request before the memory access. It can write
        // DMACTL again, even with the same address (note 2).
        let (Some(cycle), Some(operand), Some(chip)) =
            (cycle, operand, self.wires.dma_request.take())
        else {
            return;
        };
        if cycle.fault {
            self.video.flag_bus_error();
            self.chip.dma_bus_error(0, BusSide::Memory);
            self.wires.dma_yields = false;
            return;
        }
        debug_assert_eq!(operand.device, Device::Acknowledged);
        let (target, address) = self.resolve_dma(operand.memory_address);
        let word = operand.word;
        let stored = self.cdic.memory_word(chip);
        let shift = if word || chip & 1 != 0 { 0 } else { 8 };
        if operand.to_memory {
            let data = u32::from(stored >> shift);
            self.write(target, address, word, data, at, sink);
        } else {
            let [.., high, low] = self.read(target, address, word, at, sink).to_be_bytes();
            let data = u16::from_be_bytes([high, low]);
            let mask = if word { 0xffff } else { 0x00ff << shift };
            self.cdic
                .set_memory_word(chip, (stored & !mask) | ((data << shift) & mask));
        }
        self.chip.dma_complete(0, false);
        let channel = &self.chip.dma[0];
        self.wires.dma_yields = channel.active() && channel.cycle_steal();
        if channel.active() {
            let next = (chip + if word { 2 } else { 1 }) & top_cdic::ADDRESS_MASK;
            self.wires.dma_request.get_or_insert(next);
        }
    }

    /// Tick at which the processor can go on, if it does not wait for the
    /// bus or for an interrupt. Everything before `floor` is done.
    fn processor_due(&self, now: u64, floor: u64) -> Option<u64> {
        let wires = &self.wires;
        let reset = Some(wires.reset.since).filter(|&at| wires.reset.level != 0 && at >= floor);
        let record = &wires.transaction;
        let own = match record.phase() {
            RecordPhase::Posted => None,
            RecordPhase::Granted if record.pending_effect().is_none() => None,
            _ if now >= floor => Some(now),
            // It sleeps. An interrupt wakes it at its next clock edge.
            _ => {
                Some(self.align(wires.ipl.since)).filter(|&at| wires.ipl.level != 0 && at >= floor)
            }
        };
        [reset, own].into_iter().flatten().min()
    }

    fn next_event(&self) -> u64 {
        let wires = &self.wires;
        let dma = wires.dma_cycle.and_then(|cycle| cycle.end);
        [wires.transaction.pending_effect(), dma]
            .into_iter()
            .flatten()
            .fold(self.next_device_event(), u64::min)
    }
}

struct Port<'a, 'e, X: Exec, S: Sink> {
    board: &'a mut Board,
    exec: &'a mut Execution<'e, X>,
    sink: &'a mut S,
    at: u64,
}

impl<X: Exec, S: Sink> Port<'_, '_, X, S> {
    fn apply_effect(&mut self) {
        let record = &self.board.wires.transaction;
        let req = *record.req();
        let target = Target::from_id(record.target()).expect("a target of this board");
        let abandoned = record.is_abandoned();
        let physical = self.board.wires.physical;
        let (data, status) = self.board.apply(target, physical, &req, self.at, self.sink);
        if req.kind == CycleKind::RmwRead && !abandoned {
            self.board.wires.locked = status == CycleStatus::Ok;
        }
        assert!(self.board.wires.transaction.apply_effect(data, status));
        if X::OBSERVED {
            self.exec.apply(
                target as u16,
                &Apply {
                    source: SourceId::Master(CPU),
                    class: if req.kind.is_write() {
                        Class::Change
                    } else {
                        Class::Sample
                    },
                    at: Time::cdi(self.at),
                    order: CPU,
                    addr: req.addr,
                    written: req.data,
                    sampled: data,
                    status,
                },
            );
            if self.exec.stopping() {
                self.exec.probe(&ProbeEvent::After {
                    master: CPU,
                    addr: req.addr,
                    size: req.size,
                    pc: None,
                    kind: req.kind,
                    data,
                    at: self.at,
                });
            }
        }
    }

    /// Leaves the board at a cut. The sound path has no event of its own, so
    /// it goes there now.
    fn end(&mut self, cut: u64) {
        self.board.sound.advance(cut);
        self.board.deliver_sound(self.sink);
    }

    fn run_processor(&mut self, processor: &mut impl Master<Inputs = Inputs>) {
        // A sleeping processor resumes at the edge that wakes it.
        if processor.now() < self.at {
            processor.skip_to(self.at);
        }
        let inputs = Inputs {
            ipl: self.board.wires.ipl,
            reset: self.board.wires.reset,
        };
        let limit = Limit {
            until: self.until(),
            steps: self.exec.steps(),
        };
        // A policy that counts steps gives one at a time.
        while processor.run(self, &inputs, limit) == Stop::Bound && processor.now() <= self.at {}
    }
}

impl<X: Exec, S: Sink> Bus for Port<'_, '_, X, S> {
    const OBSERVED: bool = X::OBSERVED;
    const COUNT_STEPS: bool = X::COUNTED;
    const STACK_BOUNDARIES: bool = true;

    fn cycle(&mut self, req: &CycleReq) -> Access {
        if self.board.wires.transaction.phase() == RecordPhase::Granted {
            return Access::Granted(self.board.wires.transaction.timing());
        }
        let mut record = Transaction::posted(*req);
        if self.board.wires.dma_cycle.is_some() {
            self.board.wires.transaction = record;
            return Access::Posted;
        }
        self.board.sync_video(self.at, self.sink);
        let (target, physical) = self.board.resolve(req);
        if target == Target::Refused {
            self.sink.mmu_fault(self.at, physical);
        }
        let clocks = self
            .board
            .cycle_clocks(target, true)
            .map(|clocks| clocks + u32::from(req.extra_clocks));
        let end = clocks.map(|clocks| self.at + u64::from(clocks) * self.board.clock());
        let timing = Timing {
            grant: self.at,
            sample: SampleAt::None,
            effect: end,
            end,
        };
        assert!(record.grant(target as u16, timing, clocks.unwrap_or(1)));
        let wires = &mut self.board.wires;
        wires.transaction = record;
        wires.physical = physical;
        wires.dma_yields = false;
        // The second half of an indivisible cycle ends the lock with it.
        wires.locked = false;
        self.exec.reserve(
            BUS_RESOURCE,
            &Reservation {
                master: CPU,
                seq: req.seq,
                grant: Time::cdi(timing.grant),
                end: timing.end.map(Time::cdi),
            },
        );
        self.exec.count(|counters| {
            counters.masters[usize::from(CPU)].cycles += 1;
            counters.masters[usize::from(CPU)].grants += 1;
            counters.buses[ArbiterId::Main as usize].grants += 1;
        });
        Access::Granted(timing)
    }

    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        let record = &mut self.board.wires.transaction;
        if !record.granted(master, seq) {
            return Finish::Pending;
        }
        let req = *record.req();
        let target = record.target();
        let Some(cycle) = record.retire() else {
            return Finish::Pending;
        };
        if X::OBSERVED {
            self.exec.event(
                CPU,
                &Event::Cycle {
                    seq,
                    target,
                    kind: req.kind,
                    addr: req.addr,
                    data: cycle.data,
                    status: cycle.status,
                    request: req.request.edge,
                    grant: cycle.grant,
                    effect: cycle.effect,
                    end: cycle.end,
                },
            );
        }
        Finish::Done(cycle)
    }

    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        let wires = &mut self.board.wires;
        wires.locked = false;
        wires.transaction.abandon().unwrap_or(at).max(at)
    }

    fn dismiss(&mut self, _: u8, _: u64) {}

    fn granted(&self, master: u8, seq: u32) -> bool {
        self.board.wires.transaction.granted(master, seq)
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }

    /// Finds the return that the profile cannot do yet (note 20).
    fn stack_boundary(&mut self, event: StackBoundary) {
        let StackFlow::Exception {
            vector: VECTOR_FORMAT_ERROR,
            return_pc,
            caller,
        } = event.flow
        else {
            return;
        };
        let word = |offset| self.board.peek_dram(caller.sp.wrapping_add(offset));
        if word(OFFSET_FORMAT).map(format_of) == Some(FORMAT_LONG)
            && let Some(special) = word(OFFSET_SSW)
        {
            self.sink.refused_rerun(event.at, return_pc, special);
        }
    }

    fn until(&self) -> u64 {
        self.at + 1
    }

    fn step(&mut self) {
        self.exec
            .count(|counters| counters.masters[usize::from(CPU)].steps += 1);
    }

    fn interrupt_at(&mut self, accepted: Option<u64>) {
        self.exec.set_interrupt_acceptance(CPU, accepted);
    }

    fn committed(&mut self, at: u64) {
        self.exec.note_commit(CPU, at);
    }

    fn boundary_horizon(&self) -> u64 {
        self.exec.target()
    }

    fn retain_boundary(&mut self, _: u8, at: u64, handler_pc: Option<u32>) {
        self.exec.announce_boundary(CPU, at, handler_pc);
    }

    fn probe(&mut self, event: &ProbeEvent) {
        // `apply_effect` reports accesses itself when a rule can stop.
        if X::OBSERVED
            && (!self.exec.stopping()
                || !matches!(
                    event,
                    ProbeEvent::After { .. } | ProbeEvent::AfterWithStatus { .. }
                ))
        {
            self.exec.probe(event);
        }
    }

    fn probe_boundary(&mut self, event: &ProbeEvent, commit: u64) {
        self.exec.probe_committed(event, Some(commit));
    }
}

/// Runs the board and its processor from a cut to the exclusive target of
/// the pass.
///
/// The processor is the seam of this crate: any bus master with the inputs
/// of the 68000 family fits. The machine runs `Cpu<Scc68070>`, the tests of
/// the board a plain 68000 and scripted masters.
///
/// # Errors
///
/// Stops when the host cannot read a sector, and gives the tick. The board
/// and the processor stand at the cut of that tick, so the run can go on from
/// there.
pub fn advance<X: Exec, S: Sink>(
    board: &mut Board,
    processor: &mut impl Master<Inputs = Inputs>,
    exec: &mut Execution<'_, X>,
    from: u64,
    sink: &mut S,
) -> Result<(), (u64, MediaFault)> {
    let target = exec.target();
    let mut floor = from;
    let mut port = Port {
        board,
        exec,
        sink,
        at: from,
    };
    loop {
        let due = port.board.processor_due(processor.now(), floor);
        let next = port.board.next_event().min(due.unwrap_or(u64::MAX));
        if next >= target {
            port.end(target);
            return Ok(());
        }
        // Before anything changes on this tick: the host may fail.
        let sector = if port.board.next_sector() == next {
            match port.board.read_disc() {
                Ok(sector) => sector,
                Err(fault) => {
                    port.end(next);
                    return Err((next, fault));
                }
            }
        } else {
            None
        };
        port.at = next;
        port.board.run_devices(next, sector.as_deref(), port.sink);
        port.board.deliver_sound(port.sink);
        if port.board.wires.transaction.pending_effect() == Some(next) {
            port.apply_effect();
        }
        if port.board.wires.dma_cycle.and_then(|cycle| cycle.end) == Some(next) {
            port.board.finish_dma(next, port.sink);
        }
        port.board.settle(next);
        if !port.board.wires.dma_yields {
            port.board.start_dma(next, port.sink);
        }
        let wires = &port.board.wires;
        let posted = wires.transaction.phase() == RecordPhase::Posted
            && wires.dma_cycle.is_none()
            && wires.reset.level == 0;
        let reset = wires.reset.since == next || wires.reset.released == Some(next);
        if posted || reset || port.board.processor_due(processor.now(), floor) == Some(next) {
            port.run_processor(processor);
        }
        // A channel that steals cycles goes on when the processor did not
        // take the bus.
        port.board.start_dma(next, port.sink);
        floor = next + 1;
    }
}
