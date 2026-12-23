// SPDX-License-Identifier: MPL-2.0

use alloc::vec::Vec;

use top_6502::{AccessKind, Cpu, Direction, Lines, Proposal, Sally};
use top_antic::{Antic, Beam, DmaKind};
#[cfg(test)]
use top_antic::{PmDelivery, SlotStart};
use top_bus::{
    CycleKind, Observer, ProbeEvent,
    a5200::{Detail, Interrupt, Owner},
    av::{Aperture, FieldCut, FieldInfo, FrameSink, Parity, PixelCode, VideoStandard},
};
use top_gtia::{ColourClock, Gtia, Resolved};
use top_pokey::Pokey;
use top_state::Slot;
use top_time::Time;

use super::board::{Select, select};
use super::controller::since_input_clock;
use super::debug::{A5200Observe, ProbePhase, owner};
use super::output::A5200ArmedOutput;
use super::state::{Scalars, SlotPhase};
use super::{A5200, COLOUR_TICKS, DOMAIN, LINE_TICKS, Machine, SLOT_TICKS};
use crate::{
    Exec, Inspect, Rewind, RuleMatch, RunOutcome, System, TableKind,
    atari8_bus::{self, Board, Output, Phase},
    exec::{
        Composition, DebugHistory, Execution, Hit, Pass, Resource, ResourceTable, RunMark, flatten,
        site_order, take_ties,
    },
};

pub(super) const SALLY: u8 = 0;
pub(super) static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        top_state::xxh64(seed, b"A520 opening/colour/finish, tie revision 1")
    });

impl Composition for A5200 {
    type Machine = Machine;
    const REFERENCE_DOMAIN: top_time::DomainId = top_time::DomainId::Md;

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
        atari8_bus::run_output(machine, run, &mut () as &mut dyn FrameSink);
    }
}

impl Board for Machine {
    const COLOUR_TICKS: u64 = COLOUR_TICKS;
    const PCM_RATE: u32 = top_audio::a5200::RATE;
    const CPU_MASTER: u8 = SALLY;

    type Select = Select;
    type Completion = (Option<u16>, bool, bool, bool);

    #[inline]
    fn cpu(&mut self) -> &mut Cpu<Sally> {
        &mut self.cpu
    }

    #[inline]
    fn antic(&mut self) -> &mut Antic {
        &mut self.antic
    }

    #[inline]
    fn gtia(&mut self) -> &mut Gtia {
        &mut self.gtia
    }

    #[inline]
    fn pokey(&mut self) -> &mut Pokey {
        &mut self.pokey
    }

    fn lines(&self) -> Lines {
        // Deferred clocks fit inside the bound that preserves the IRQ level.
        Lines {
            nmi_low: self.antic.nmi(),
            irq_low: self.pokey.irq_asserted(),
            so_low: false,
        }
    }

    #[inline]
    fn next_half(&self) -> u64 {
        self.board.next_half
    }

    #[inline]
    fn set_next_half(&mut self, at: u64) {
        self.board.next_half = at;
    }

    #[inline]
    fn phase(&self) -> Phase {
        match self.board.phase {
            SlotPhase::Closed => Phase::Closed,
            SlotPhase::Dma => Phase::Dma,
            SlotPhase::Rdy => Phase::Rdy,
            SlotPhase::Granted => Phase::Granted,
            SlotPhase::Reset => Phase::Reset,
        }
    }

    #[inline]
    fn set_phase(&mut self, phase: Phase) {
        self.board.phase = match phase {
            Phase::Closed => SlotPhase::Closed,
            Phase::Dma => SlotPhase::Dma,
            Phase::Rdy => SlotPhase::Rdy,
            Phase::Granted => SlotPhase::Granted,
            Phase::Reset => SlotPhase::Reset,
        };
    }

    #[inline]
    fn shared_bus(&self) -> u8 {
        self.board.shared_bus
    }

    #[inline]
    fn clear_held_read(&mut self) {
        self.board.held_read = None;
    }

    fn has_held_read(&self) -> bool {
        self.board.held_read.is_some()
    }

    fn peek_held_read(&mut self, address: u16) {
        self.board.held_read = self.bus_peek(address);
    }

    fn drive_held_read(&mut self) {
        if let Some(byte) = self.board.held_read {
            self.board.shared_bus = byte;
        }
    }

    #[inline]
    fn next_input(&self) -> u64 {
        self.board.next_input()
    }

    fn apply_input(&mut self) -> bool {
        let changed = self.board.pop_input().apply(&mut self.board);
        if changed {
            self.update_triggers();
        }
        changed
    }

    fn drive_pots(&mut self, at: u64) {
        Machine::drive_pots(self, since_input_clock(at));
    }

    #[inline]
    fn can_coalesce(&self) -> bool {
        !self.board.reset_pending && !self.board.reset_held
    }

    #[inline]
    fn reset_pending(&self) -> bool {
        self.board.reset_pending
    }

    #[inline]
    fn step_reset(&mut self, _at: u64) {
        if self.board.reset_pending {
            self.assert_warm_reset();
        } else if self.board.reset_held {
            self.cpu.reset(false);
            self.board.reset_held = false;
        }
    }

    #[inline]
    fn cpu_select(&self, address: u16, _direction: Direction) -> Select {
        select(address)
    }

    fn antic_select(&self, address: u16) -> Select {
        select(address)
    }

    #[inline]
    fn is_gtia(selected: Select) -> bool {
        selected == Select::Gtia
    }

    fn is_pokey(selected: Select) -> bool {
        selected == Select::Pokey
    }

    #[inline]
    fn needs_eager_audio(selected: Select, address: u16, direction: Direction) -> bool {
        // CONSOL writes can change both pot drive and the mixer speaker input.
        selected == Select::Pokey
            || selected == Select::Gtia
                && address & 0x1f == 0x1f
                && matches!(direction, Direction::Write(_))
    }

    #[inline]
    fn cpu_bus(&mut self, _at: u64, selected: Select, address: u16, direction: Direction) -> u8 {
        let driven = match direction {
            Direction::Read => {
                let Some(byte) = self.read_selected(selected, address) else {
                    return self.board.cpu_bus;
                };
                byte
            }
            Direction::Write(byte) => {
                self.write_selected(selected, address, byte);
                byte
            }
        };
        self.board.cpu_bus = driven;
        self.board.shared_bus = driven;
        driven
    }

    fn observed_cpu_bus<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        beam: Beam,
        selected: Select,
        request: Proposal,
    ) -> u8 {
        let banks = self.cart.banks();
        let window = self.debug_cart_window(request);
        let byte = self.cpu_bus(at, selected, request.pin_address, request.direction);
        self.observe_cpu_effect(run, at, beam, request, byte, (banks, window));
        byte
    }

    fn dma_read<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        selected: Select,
        address: u16,
        kind: Option<DmaKind>,
    ) {
        let banks = if X::OBSERVED {
            self.cart.banks()
        } else {
            [0; 2]
        };
        if let Some(byte) = self.read_selected(selected, address) {
            self.board.shared_bus = byte;
        }
        if X::OBSERVED {
            self.observe(
                run,
                at,
                self.antic.beam(),
                Detail::Read {
                    owner: kind.map_or(Owner::Idle, owner),
                    address,
                    value: self.board.shared_bus,
                },
            );
            self.observe_bank(run, at, self.antic.beam(), address, banks);
        }
    }

    #[inline]
    fn field_cut(&mut self) {
        self.board.fields = self.board.fields.wrapping_add(1);
    }

    #[inline]
    fn clock_pokey(&mut self) {
        Machine::clock_pokey(self);
    }

    #[inline]
    fn can_defer_audio(&self) -> bool {
        !self.board.drive.has_split()
    }

    fn audio_edge(&mut self, at: u64, output: &mut Output<'_, impl FrameSink + ?Sized>) {
        self.audio
            .clock(at, self.pokey.audio().mixed, |index, pcm| {
                output.pcm(index, pcm);
            });
    }

    fn audio_batch(
        &mut self,
        first: u64,
        clocks: u16,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
    ) {
        self.audio.clock_constant(
            first,
            COLOUR_TICKS,
            clocks,
            self.pokey.audio().mixed,
            |index, pcm| {
                output.pcm(index, pcm);
            },
        );
    }

    fn pack_colour(colour: ColourClock) -> PixelCode {
        PixelCode(super::video::pack(colour))
    }

    fn video_clock(
        &mut self,
        beam: Beam,
        x: u8,
        resolved: Resolved,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
    ) {
        self.video.clock(
            self.board.next_half,
            beam,
            x,
            resolved,
            |raster, origin, at, code| {
                output.pixel(raster, origin, at, code);
            },
        );
    }

    fn video_clocks(
        &mut self,
        origin: u64,
        raster: u16,
        at: u64,
        words: &[PixelCode],
        held: Option<ColourClock>,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
    ) {
        self.video.clocks(origin, raster, at, words, held, output);
    }

    fn finish_output(&mut self, cut: u64, output: &mut Output<'_, impl FrameSink + ?Sized>) {
        self.video.finish(cut, |raster, origin, at, code| {
            output.pixel(raster, origin, at, code);
        });
        self.audio.finish(cut, |index, pcm| output.pcm(index, pcm));
    }

    #[cfg(test)]
    fn capture_opening(&mut self, start: SlotStart, pm: Option<PmDelivery>) {
        self.probe.slot = Some(start);
        self.probe.pm = pm;
    }

    #[cfg(test)]
    fn capture_an(&mut self, an: u8) {
        self.probe.an = an;
    }

    fn before_cpu_complete(&self) -> Self::Completion {
        (
            self.cpu.debug_interrupt_vector(),
            self.cpu.debug_completing_instruction(),
            self.cpu.debug_completing_return(),
            self.cpu.debug_nmi_selected(),
        )
    }

    fn after_cpu_complete<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        beam: Beam,
        (interrupt, instruction, returning, nmi_selected): Self::Completion,
    ) {
        if !X::OBSERVED {
            return;
        }
        if !nmi_selected && self.cpu.debug_nmi_selected() {
            self.observe(run, at, beam, Detail::NmiAccepted);
        }
        if !self.board.reset_pending
            && let Some(vector) = interrupt
        {
            let source = if vector == 0xfffa {
                Interrupt::Nmi
            } else {
                Interrupt::Pokey
            };
            let pc = self.cpu.registers().pc;
            self.debug_probe(
                run,
                ProbeEvent::HandlerEntry {
                    master: SALLY,
                    pc: u32::from(pc),
                    at,
                },
                beam,
                Some(source),
                ProbePhase::Other,
            );
            self.observe(run, at, beam, Detail::InterruptEntry { source, pc });
        } else if instruction && self.cpu.debug_at_dispatch() {
            self.debug_probe(
                run,
                ProbeEvent::InsnEnd { master: SALLY, at },
                beam,
                None,
                ProbePhase::End { returning },
            );
        }
    }

    fn observe_timing<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        at: u64,
        beam: Beam,
        odd: bool,
        reset: bool,
    ) {
        run.a5200_timing(self.debug_position(beam), odd, at, reset);
    }

    fn observe_reset<X: Exec>(&self, run: &mut Execution<'_, X>, at: u64) {
        self.observe(run, at, self.antic.beam(), Detail::Reset);
    }

    fn observe_opening<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        at: u64,
        beam: Beam,
        nmi: bool,
        kind: Option<DmaKind>,
    ) {
        Machine::observe_opening(self, run, at, beam, nmi, kind.map(owner));
    }

    fn observe_slot_owner<X: Exec>(&self, run: &mut Execution<'_, X>, at: u64, beam: Beam) {
        Machine::observe_slot_owner(self, run, at, beam);
    }

    fn observe_insn<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        at: u64,
        beam: Beam,
        request: Proposal,
    ) {
        if !X::OBSERVED {
            return;
        }
        self.debug_probe(
            run,
            ProbeEvent::Insn {
                master: SALLY,
                pc: u32::from(request.logical_address),
                at,
            },
            beam,
            None,
            ProbePhase::Other,
        );
    }

    fn observe_before<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        at: u64,
        beam: Beam,
        request: Proposal,
    ) {
        if !X::OBSERVED {
            return;
        }
        self.debug_probe(
            run,
            ProbeEvent::Before {
                master: SALLY,
                addr: u32::from(request.pin_address),
                kind: cycle_kind(request),
                at,
            },
            beam,
            None,
            ProbePhase::Other,
        );
    }

    fn observe_colour<X: Exec>(&self, run: &mut Execution<'_, X>, beam: Beam, x: u8, signals: u32) {
        Self::observe_colour_clock(run, beam, x, signals);
    }

    fn observe_audio<X: Exec>(&self, run: &mut Execution<'_, X>, at: u64) {
        Machine::observe_audio(self, run, at);
    }
}

impl Machine {
    #[cold]
    fn assert_warm_reset(&mut self) {
        self.antic.warm_reset();
        self.cpu.reset(true);
        self.board.held_read = None;
        self.board.reset_pending = false;
        self.board.reset_held = true;
        self.board.retime = self.board.retime.wrapping_add(1);
    }
}

pub(super) const fn cycle_kind(request: Proposal) -> CycleKind {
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
    pub(super) retime: u64,
    index: u64,
    start_cut: Option<FieldCut>,
}

impl System<A5200> {
    /// SALLY's pending bus effect, when the opening edge already granted it.
    #[must_use]
    pub fn a5200_cpu_access(&self) -> Option<(u16, CycleKind)> {
        let (request, _, timing) = self.machine.sys.cpu.in_flight()?;
        timing.effect.filter(|&effect| effect >= self.cut().edge)?;
        Some((request.pin_address, cycle_kind(request)))
    }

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
            complete: machine.board.retime == field.retime
                && (field.start.edge == 0 || field.opened_on_edge),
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

    /// Advance to an exclusive target and deliver native video and canonical PCM.
    /// Append to the same sink across sub-intervals of a retained field.
    pub fn run_a5200_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        let from = self.cut();
        if A5200::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if exec.stopping() {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| recovery.check(&self.machine))
        {
            return RunOutcome::StateError(error);
        }
        if from == target {
            return RunOutcome::Reached(from);
        }
        self.machine.begin_provisional();
        let mut run = Execution::new_reference(exec, target, &TABLE);
        run.from = from.edge;
        atari8_bus::run_output(
            &mut self.machine.sys,
            &mut run,
            output as &mut dyn FrameSink,
        );
        let cut = Time::md(run.stop_at);
        self.machine.set_cut(cut);
        RunOutcome::Reached(cut)
    }

    /// Restore the pending receipt waivers from a same-instance session
    /// checkpoint after restoring its machine and observer journal.
    pub fn a5200_restore_inspect_resume<O: Observer>(
        &self,
        inspect: &mut Inspect<O>,
        resume: &crate::ResumeSet,
    ) {
        inspect.invalidate_history();
        inspect.resume.clone_from(resume);
        inspect.history = Some(DebugHistory {
            instance: self.machine.instance(),
            epoch: self.debug_epoch,
            admissions: self.debug_admissions,
            cut: self.cut(),
        });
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
        self.run_a5200_stoppable_with_output(inspect, target, recovery, endpoint, &mut ())
    }

    /// Deliver only the retained prefix of a stop or replay pass.
    pub fn run_a5200_stoppable_with_output<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.a5200_stoppable(inspect, target, recovery, endpoint, output, None)
    }

    /// Retain the first pass when its last completed phase precedes the cut.
    /// The caller lends reusable storage for the unpublished output suffix.
    pub fn run_a5200_staged<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        output: &mut impl FrameSink,
        staging: &mut A5200ArmedOutput,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.a5200_stoppable(inspect, target, recovery, endpoint, output, Some(staging))
    }

    fn a5200_stoppable<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        output: &mut dyn FrameSink,
        mut staging: Option<&mut A5200ArmedOutput>,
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
        let pixels = output.wants_pixels();
        let discovery = if let Some(stage) = staging.as_deref_mut() {
            stage.begin(pixels);
            self.a5200_pass(inspect, Pass::Armed, from, target, stage)
        } else {
            self.a5200_pass(inspect, Pass::Armed, from, target, &mut ())
        };
        let cut = discovery.cut;
        let mut ties = discovery.ties;
        let keep = staging.is_some() && discovery.through.is_none_or(|at| at < cut.edge);
        if !keep {
            entry.restore(inspect);
            if let Err(error) = top_state::load(&mut self.machine, recovery) {
                return RunOutcome::StateError(error);
            }
            let sink = if let Some(stage) = staging.as_deref_mut() {
                stage.begin(pixels);
                stage as &mut dyn FrameSink
            } else {
                &mut *output
            };
            let retained = self.a5200_pass(inspect, Pass::Retain, from, cut, sink);
            ties.extend(retained.ties);
        }
        self.machine.set_cut(cut);
        let board = &self.machine.sys.board;
        if board.next_half.min(board.next_input()) == cut.edge
            && cut.edge < u64::MAX - SLOT_TICKS
            && let Err(error) = self.a5200_frontier(inspect, cut, endpoint, &mut ties)
        {
            entry.restore(inspect);
            return RunOutcome::StateError(
                top_state::load(&mut self.machine, recovery)
                    .err()
                    .unwrap_or(error),
            );
        }
        if let Some(stage) = staging {
            stage.publish(output);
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

    fn a5200_frontier<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        cut: Time,
        endpoint: &mut Slot<Machine>,
        ties: &mut Vec<Hit<Vec<RuleMatch<R>>>>,
    ) -> Result<(), crate::StateError>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        top_state::save(&mut self.machine, endpoint)?;
        let mark = RunMark::take(inspect);
        let frontier = self.a5200_pass(inspect, Pass::Ties, cut, Time::md(cut.edge + 1), &mut ());
        ties.extend(frontier.ties);
        mark.restore(inspect);
        top_state::load(&mut self.machine, endpoint)
    }

    fn a5200_pass<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        pass: Pass,
        from: Time,
        target: Time,
        output: &mut dyn FrameSink,
    ) -> A5200Pass<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.machine.begin_provisional();
        let mut run = Execution::new_reference(inspect, target, &TABLE);
        run.pass = pass;
        run.from = from.edge;
        run.with_matches();
        atari8_bus::run_output(&mut self.machine.sys, &mut run, output);
        let edge = if pass == Pass::Ties {
            from.edge
        } else {
            run.stop_at
        };
        let mut ties = Vec::new();
        take_ties(&mut run.requests, edge, &mut ties);
        A5200Pass {
            cut: Time::md(edge),
            through: run.through,
            ties,
        }
    }
}

struct A5200Pass<R> {
    cut: Time,
    through: Option<u64>,
    ties: Vec<Hit<Vec<RuleMatch<R>>>>,
}

pub(super) const fn previous(beam: Beam) -> Beam {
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
