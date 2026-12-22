// SPDX-License-Identifier: MPL-2.0

use alloc::vec::Vec;

use top_6502::{AccessKind, Direction, Lines, Proposal, Timing};
use top_antic::Beam;
use top_bus::{
    CycleKind, Observer, ProbeEvent, Size,
    av::{Aperture, FieldCut, FieldInfo, Parity, VideoStandard},
};
use top_state::Slot;
use top_time::Time;

use super::board::{Select, select};
use super::controller::since_input_clock;
use super::state::{Scalars, SlotPhase};
use super::{A5200, COLOUR_TICKS, DOMAIN, LINE_TICKS, Machine, SLOT_TICKS};
use crate::{
    Exec, Inspect, Rewind, RuleMatch, RunOutcome, System, TableKind,
    exec::{
        Composition, DebugHistory, Execution, Hit, Pass, Resource, ResourceTable, RunMark, flatten,
        site_order, take_ties,
    },
};

const SALLY: u8 = 0;
pub(super) static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        top_state::xxh64(seed, b"A520 opening/colour/finish, tie revision 1")
    });

impl Composition for A5200 {
    type Machine = Machine;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    fn reference_bounds(_: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        (from.domain == DOMAIN
            && target.domain == DOMAIN
            && (from.edge..=u64::MAX - SLOT_TICKS).contains(&target.edge))
        .then_some((from.edge, target.edge))
    }

    fn run<X: Exec>(machine: &mut Machine, run: &mut Execution<'_, X>, _: u64) {
        while machine.board.next_half.min(machine.board.next_input()) < run.stop_at {
            let at = machine.board.next_half.min(machine.board.next_input());
            let mut pot_inputs_changed = false;
            while machine.board.next_input() == at {
                if machine.board.pop_input().apply(&mut machine.board) {
                    machine.update_triggers();
                    pot_inputs_changed = true;
                }
            }
            let clock_due = machine.board.next_half == at;
            if clock_due && at % SLOT_TICKS != 0 {
                machine.transfer(run, at, pot_inputs_changed);
            } else {
                if pot_inputs_changed {
                    machine.drive_pots(since_input_clock(at));
                }
                if clock_due {
                    machine.open_slot(run, at);
                }
            }
            if clock_due {
                machine.board.next_half += COLOUR_TICKS;
            }
        }
    }
}

impl Machine {
    fn lines(&self) -> Lines {
        Lines {
            nmi_low: self.antic.nmi(),
            irq_low: self.pokey.irq_asserted(),
            so_low: false,
        }
    }

    fn dma_read(&mut self, address: u16) {
        if let Some(byte) = self.bus_read(address) {
            self.board.shared_bus = byte;
        }
    }

    fn open_slot<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64) {
        if let Some((request, _, _)) = self.cpu.in_flight() {
            self.cpu
                .complete(request.id, at)
                .expect("previous phi2 sample is due");
        }
        if self.board.reset_pending {
            self.antic.warm_reset();
            self.cpu.reset(true);
            self.board.held_read = None;
            self.board.reset_pending = false;
            self.board.reset_held = true;
            self.board.retime = self.board.retime.wrapping_add(1);
        } else if self.board.reset_held {
            self.cpu.reset(false);
            self.board.reset_held = false;
        }
        let beam = self.antic.beam();
        let start = self.antic.begin_slot(self.board.shared_bus);
        if let Some(address) = start.special_address {
            self.dma_read(address);
        }
        let pre = self.antic.complete_pre_cpu(self.board.shared_bus);
        #[cfg(test)]
        {
            self.probe.slot = Some(start);
            self.probe.pm = pre.pm;
        }
        let proposal = self.cpu.proposal();
        if start.halt
            && let Some(request) = proposal
        {
            // ANTIC can raise an NMI that SALLY retains even with the bus
            // released. On a granted cycle recognition belongs to phi2.
            self.cpu
                .hold(request.id, self.lines())
                .expect("SALLY holds writes under HALT");
        }
        self.gtia_clock(beam, false, pre.even_an, pre.pm);
        self.clock_pokey();
        self.board.phase = match proposal {
            _ if start.halt => SlotPhase::Dma,
            None => SlotPhase::Reset,
            Some(request) if !start.rdy && request.would_read_now() => SlotPhase::Rdy,
            Some(request) => {
                if request.kind == AccessKind::Opcode && X::OBSERVED {
                    run.probe(&ProbeEvent::Insn {
                        master: SALLY,
                        pc: u32::from(request.logical_address),
                        at,
                    });
                }
                let effect = at + COLOUR_TICKS;
                self.cpu
                    .grant(
                        request.id,
                        at,
                        Timing::timed(effect, effect, at + SLOT_TICKS),
                    )
                    .expect("SALLY grant follows its proposal");
                self.board.held_read = None;
                SlotPhase::Granted
            }
        };
    }

    fn transfer<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64, pot_inputs_changed: bool) {
        // The key scan sees newly accepted pins. The charge increment ends
        // at this edge with the old drive, before changing the POT inputs.
        self.clock_pokey();
        if pot_inputs_changed {
            self.drive_pots(since_input_clock(at));
        }
        let grant = self.cpu.in_flight().map(|(request, _, _)| request);
        if let Some(request) = grant
            && X::OBSERVED
        {
            run.probe(&ProbeEvent::Before {
                master: SALLY,
                addr: u32::from(request.pin_address),
                kind: cycle_kind(request),
                at,
            });
        }
        let gtia_read = grant.is_some_and(|request| {
            request.direction == Direction::Read && select(request.pin_address) == Select::Gtia
        });
        if gtia_read {
            self.odd_clock();
        }
        let transfer = grant.map(|request| {
            let byte = self.cpu_bus(request);
            self.cpu
                .effect(request.id, at, |_| byte)
                .expect("SALLY effect follows grant once")
        });
        if !gtia_read {
            self.odd_clock();
        }
        if let Some(address) = self.antic.playfield_address() {
            self.dma_read(address);
        } else if self.board.phase == SlotPhase::Rdy
            && let Some(request) = self.cpu.proposal()
        {
            // RDY leaves the address driven. Latch it once without asserting
            // the selected device's read strobe, even across intervening DMA.
            if self.board.held_read.is_none() {
                self.board.held_read = self.bus_peek(request.pin_address);
            }
            if let Some(byte) = self.board.held_read {
                self.board.shared_bus = byte;
            }
        }
        let lines = self.lines();
        self.antic.finish_slot(self.board.shared_bus);
        if self.antic.beam().frame_cut() {
            self.board.fields = self.board.fields.wrapping_add(1);
        }
        if let Some(transfer) = transfer {
            let request = transfer.proposal;
            self.cpu
                .sample(request.id, at, lines)
                .expect("sample follows the phi2 effect");
            if X::OBSERVED {
                run.probe(&ProbeEvent::After {
                    master: SALLY,
                    addr: u32::from(request.pin_address),
                    size: Size::Byte,
                    pc: None,
                    data: u32::from(transfer.data),
                    kind: cycle_kind(request),
                    at,
                });
            }
        } else if let Some(request) = self.cpu.proposal() {
            // RDY waits still see phi2 pin levels. HALT may already have
            // latched the opening NMI edge and this sample preserves it.
            self.cpu
                .hold(request.id, lines)
                .expect("denied SALLY transfer is hold eligible");
        }
        self.board.phase = SlotPhase::Closed;
    }

    fn odd_clock(&mut self) {
        let an = self.antic.odd_an();
        self.gtia_clock(self.antic.beam(), true, an, None);
    }

    fn cpu_bus(&mut self, request: Proposal) -> u8 {
        let address = request.pin_address;
        let driven = match request.direction {
            Direction::Read => self.bus_read(address),
            Direction::Write(byte) => {
                self.bus_write(address, byte);
                Some(byte)
            }
        };
        if let Some(byte) = driven {
            self.board.cpu_bus = byte;
            self.board.shared_bus = byte;
        }
        self.board.cpu_bus
    }
}

const fn cycle_kind(request: Proposal) -> CycleKind {
    match (request.kind, request.direction) {
        (AccessKind::Opcode | AccessKind::DiscardedOpcode, _) => CycleKind::Fetch,
        (_, Direction::Read) => CycleKind::Read,
        (_, Direction::Write(_)) => CycleKind::Write,
    }
}

/// The retained field prediction for one run, possibly across debugger stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct A5200Field {
    pub start: Time,
    pub target: Time,
    opened_on_edge: bool,
    retime: u64,
    index: u64,
    start_cut: Option<FieldCut>,
}

impl System<A5200> {
    /// Beam coordinate containing the current exclusive cut.
    #[must_use]
    pub fn a5200_beam(&self) -> Beam {
        let machine = &self.machine.sys;
        let beam = machine.antic.beam();
        let next = machine.board.next_half;
        let opening = next - next % SLOT_TICKS;
        if self.cut().edge < opening {
            previous(beam)
        } else {
            beam
        }
    }

    /// Predict the next exclusive (248,0) cut from the current beam.
    #[must_use]
    pub fn a5200_predict_field(&self) -> Option<A5200Field> {
        let start = self.cut();
        let machine = &self.machine.sys;
        let next = machine.board.next_half;
        let beam = machine.antic.beam();
        let opening = next - next % SLOT_TICKS;
        let opened_on_edge = beam.frame_cut() && start.edge == opening;
        let target = if beam.frame_cut() && start.edge < opening {
            opening
        } else {
            opening.checked_add(u64::from(machine.antic.slots_to_frame_cut()) * SLOT_TICKS)?
        };
        A5200::reference_bounds(machine, start, Time::md(target))?;
        let raster = self.a5200_beam();
        let offset = u64::from(raster.cycle) * SLOT_TICKS
            + if start.edge < opening {
                SLOT_TICKS - (opening - start.edge)
            } else {
                start.edge - opening
            };
        Some(A5200Field {
            start,
            target: Time::md(target),
            opened_on_edge,
            retime: machine.board.retime,
            index: machine
                .board
                .fields
                .wrapping_sub(u64::from(beam.frame_cut() && start.edge < opening)),
            start_cut: (!opened_on_edge).then_some(FieldCut {
                raster: raster.line,
                offset,
                line_ticks: LINE_TICKS,
            }),
        })
    }

    /// Report alignment against the retained prediction after reaching its target.
    #[must_use]
    pub fn a5200_field_info(&self, field: A5200Field) -> Option<FieldInfo> {
        let machine = &self.machine.sys;
        (self.cut() == field.target).then_some(FieldInfo {
            index: field.index,
            complete: true,
            aperture: Aperture::FullRaster,
            standard: VideoStandard::Ntsc,
            start: field.start.edge,
            end: field.target.edge,
            parity: Parity::Progressive,
            aligned: field.opened_on_edge
                && machine.board.retime == field.retime
                && machine.board.next_half == field.target.edge
                && machine.antic.beam().frame_cut(),
            start_cut: field.start_cut,
        })
    }

    /// Run with exclusive debugger stops and reusable rollback slots.
    /// Pass the resulting cut back unchanged when resuming a retained field.
    pub fn run_a5200_stoppable<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        let from = self.cut();
        if A5200::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if !inspect.stopping {
            return RunOutcome::InvalidPolicy;
        }
        if from == target {
            return RunOutcome::Reached(from);
        }
        if let Err(error) = endpoint
            .check(&self.machine)
            .and_then(|()| self.save(recovery))
        {
            return RunOutcome::StateError(error);
        }
        if let Some(history) = inspect.history {
            if history.instance != self.machine.instance()
                || history.epoch != self.debug_epoch
                || history.cut != from
            {
                inspect.invalidate_history();
            } else if history.admissions != self.debug_admissions {
                inspect.resume.clear();
            }
        }
        let entry = RunMark::take(inspect);
        let (cut, mut ties) = self.a5200_pass(inspect, Pass::Armed, from, target);
        entry.restore(inspect);
        if let Err(error) = top_state::load(&mut self.machine, recovery) {
            return RunOutcome::StateError(error);
        }
        let (_, retained_ties) = self.a5200_pass(inspect, Pass::Retain, from, cut);
        ties.extend(retained_ties);
        self.machine.set_cut(cut);
        if let Err(error) = top_state::save(&mut self.machine, endpoint) {
            return RunOutcome::StateError(error);
        }
        if cut.edge < u64::MAX - SLOT_TICKS {
            let mark = RunMark::take(inspect);
            let (_, frontier_ties) =
                self.a5200_pass(inspect, Pass::Ties, cut, Time::md(cut.edge + 1));
            ties.extend(frontier_ties);
            mark.restore(inspect);
            if let Err(error) = top_state::load(&mut self.machine, endpoint) {
                return RunOutcome::StateError(error);
            }
        }
        inspect.history = Some(DebugHistory {
            instance: self.machine.instance(),
            epoch: self.debug_epoch,
            admissions: self.debug_admissions,
            cut,
        });
        if from != cut {
            inspect.resume.clear();
        }
        let mut stops = flatten(ties, |_| None);
        stops.sort_by_key(|s| (s.at.edge, site_order(s.site), s.occurrence, s.rule_id));
        stops.dedup_by_key(|s| (s.at, s.site, s.occurrence, s.rule_id));
        if stops.is_empty() {
            RunOutcome::Reached(cut)
        } else {
            RunOutcome::Stopped { cut, stops }
        }
    }

    fn a5200_pass<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        pass: Pass,
        from: Time,
        target: Time,
    ) -> (Time, Vec<Hit<Vec<RuleMatch<R>>>>)
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.machine.begin_provisional();
        let mut run = Execution::new_reference(inspect, target, &TABLE);
        run.pass = pass;
        run.from = from.edge;
        run.with_exact_matches();
        A5200::run(&mut self.machine.sys, &mut run, from.edge);
        let edge = if pass == Pass::Ties {
            from.edge
        } else {
            run.stop_at
        };
        let mut ties = Vec::new();
        take_ties(&mut run.requests, edge, &mut ties);
        (Time::md(edge), ties)
    }
}

const fn previous(beam: Beam) -> Beam {
    if beam.cycle != 0 {
        Beam {
            line: beam.line,
            cycle: beam.cycle - 1,
        }
    } else {
        Beam {
            line: if beam.line == 0 { 261 } else { beam.line - 1 },
            cycle: 113,
        }
    }
}
