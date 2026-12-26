// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS execution on the shared SALLY/ANTIC arbiter (ADR-0039 §2).
//!
//! Proved shortcut for unobserved CPU and DMA reads. The arbiter only
//! needs the fixed GTIA and POKEY pages before the strobe. Settling those
//! chips cannot publish PORTB or cartridge claims, so the full decode can
//! wait until the strobe. A successful `Board::read_memory` drives both
//! latches and cannot change pins. Observed transfers and misses use the
//! full `Board::decode` and `Machine::read_bus` model.

extern crate alloc;

use alloc::vec::Vec;
use core::num::NonZeroU64;

use top_6502::{AccessKind, Cpu, Direction, Lines, Proposal, Sally};
use top_a8::profile::ResetCircuit;
use top_antic::{Antic, Beam, DmaKind};
use top_audio::a5200::RATE;
use top_bus::{
    CycleKind, Observer, ProbeEvent, Size,
    a5200::{Detail, Interrupt, Owner},
    av::{
        Aperture, Field, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity, PixelCode, Retain,
        VideoStandard as RasterStandard,
    },
};
use top_core::{
    Composition, Exec, Execution, Inspect, MachineOwner, ResourceTable, Rewind, RuleMatch,
    RunFault, RunOutcome, System, TableKind,
    atari8_bus::{self, Board, LINE_CLOCKS, Output, Phase},
    run::{Pass, StopPlan, StopWorkspace, run_stoppable},
};
use top_gtia::{ColourClock, Gtia, Resolved};
use top_pokey::Pokey;
use top_state::{Slot, StateError, Synced};
use top_time::{DomainId, Time};

use crate::{
    Config, ConsoleInput, ControllerInput, InputError, KeyboardInput, LaunchError, Machine,
    RomImages, Scalars, VideoStandard,
    debug::{Facts, dma_owner},
    input::PanelInput,
    machine::{COLOUR_TICKS, LINE_TICKS, MAX_CUT, SLOT_TICKS, changes_pins, grid, previous},
    state::SlotPhase,
    video,
};

const SALLY: u8 = 0;

/// The static Atari XEGS composition.
pub struct A8;

/// Construction failed before the machine reached its first edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerOnError {
    Launch(LaunchError),
    State(StateError),
    InstanceExhausted,
}

impl A8 {
    /// Power on a resolved Atari XEGS machine at local tick zero.
    ///
    /// # Errors
    ///
    /// Refuses incompatible firmware, unsupported boards, or a state layout
    /// that cannot be represented by the kernel.
    pub fn power_on(
        config: Config,
        rom: RomImages,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        Self::from_machine(Machine::new(config, rom), instance)
    }

    /// Power on a resolved cartridge launch at local tick zero.
    ///
    /// # Errors
    /// Refuses incompatible firmware or cartridge geometry, or a state layout
    /// the kernel cannot represent.
    pub fn power_on_with_cartridge(
        config: Config,
        rom: RomImages,
        cartridge: &top_cart::a8::Resolution<'_>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        Self::from_machine(Machine::with_cartridge(config, rom, cartridge), instance)
    }

    fn from_machine(
        machine: Result<Machine, LaunchError>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        let machine = machine.map_err(PowerOnError::Launch)?;
        let identity = machine.identity();
        let mut synced = Synced::new(machine, instance, &identity).map_err(PowerOnError::State)?;
        synced.set_cut(Time::md(0));
        Ok(System::from_synced(synced))
    }
}

impl Composition for A8 {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Md;

    fn table(_: TableKind) -> &'static ResourceTable {
        Machine::resource_table()
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    fn reference_bounds(_: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        (from.domain == DomainId::Md
            && target.domain == DomainId::Md
            && (from.edge..=MAX_CUT).contains(&target.edge))
        .then_some((from.edge, target.edge))
    }

    fn run<X: Exec>(machine: &mut Machine, run: &mut Execution<'_, X>, _: u64) {
        execute(machine, run, &mut ());
    }
}

pub(super) mod owner {
    pub struct Key(());
    pub(crate) const KEY: Key = Key(());
}

impl MachineOwner for A8 {
    type Key = owner::Key;
}

fn execute<X: Exec>(machine: &mut Machine, run: &mut Execution<'_, X>, sink: &mut impl FrameSink) {
    atari8_bus::run_output(machine, run, sink);
    run.check_frontier(run.stop_at());
}

impl Machine {
    #[cold]
    fn reset_at_opening(&mut self, at: u64) {
        let circuit = self.board.reset_button(at);
        // The currently supported boards use hardware reset. See U-3306 for
        // qualification of the contact at the slot opening.
        debug_assert_eq!(circuit, ResetCircuit::HardwareReset);
        self.antic.warm_reset();
        self.cpu.reset(true);
        self.bus.held_read = None;
        self.bus.reset_held = true;
        self.inputs.reset_pending = false;
        // The raster restarts, and the light guns with it.
        self.controllers.begin_field();
        self.schedule_guns(at);
        self.output.retime = self.output.retime.wrapping_add(1);
    }
}

impl Board for Machine {
    const COLOUR_TICKS: u64 = COLOUR_TICKS;
    const PCM_RATE: u32 = RATE;
    const CPU_MASTER: u8 = SALLY;

    type Select = u8;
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

    #[inline]
    fn lines(&self) -> Lines {
        debug_assert!(
            !self.publish_pins,
            "sample CPU lines after publishing the pins"
        );
        Lines {
            nmi_low: self.antic.nmi(),
            irq_low: self.board.irq_asserted(self.pokey.irq_asserted()),
            so_low: false,
        }
    }

    #[inline]
    fn next_half(&self) -> u64 {
        self.bus.next_half
    }

    #[inline]
    fn set_next_half(&mut self, at: u64) {
        self.bus.next_half = at;
    }

    #[inline]
    fn phase(&self) -> Phase {
        match self.bus.phase {
            SlotPhase::Closed => Phase::Closed,
            SlotPhase::Dma => Phase::Dma,
            SlotPhase::Rdy => Phase::Rdy,
            SlotPhase::Granted => Phase::Granted,
            SlotPhase::Reset => Phase::Reset,
        }
    }

    #[inline]
    fn set_phase(&mut self, phase: Phase) {
        self.bus.phase = match phase {
            Phase::Closed => SlotPhase::Closed,
            Phase::Dma => SlotPhase::Dma,
            Phase::Rdy => SlotPhase::Rdy,
            Phase::Granted => SlotPhase::Granted,
            Phase::Reset => SlotPhase::Reset,
        };
    }

    #[inline]
    fn shared_bus(&self) -> u8 {
        self.bus.shared
    }

    #[inline]
    fn clear_held_read(&mut self) {
        self.bus.held_read = None;
    }

    #[inline]
    fn has_held_read(&self) -> bool {
        self.bus.held_read.is_some()
    }

    fn peek_held_read(&mut self, address: u16) {
        self.bus.held_read = Some(self.peek(self.bus.next_half, address).value);
    }

    #[inline]
    fn drive_held_read(&mut self) {
        if let Some(value) = self.bus.held_read {
            self.bus.shared = value;
        }
    }

    #[inline]
    fn next_input(&self) -> u64 {
        self.inputs.next().min(self.controllers.next())
    }

    fn next_pin_edge(&self) -> u64 {
        self.gun_edge
    }

    fn service_pins(&mut self, at: u64, _: &mut Output<'_, impl FrameSink + ?Sized>) {
        self.service_guns(at);
    }

    #[inline]
    fn before_pokey(&mut self, at: u64, _: &mut Output<'_, impl FrameSink + ?Sized>) {
        if self.gun_edge == at {
            self.service_guns(at);
        }
    }

    fn apply_input(&mut self) -> bool {
        // At equal ticks the panel goes first. The two share no wire.
        if self.controllers.next() < self.inputs.next() {
            return self.apply_controller();
        }
        match self.inputs.pop() {
            PanelInput::Console(input) => {
                self.inputs.reset_pending |= self.console.set_key(input.key, input.pressed);
                self.publish_console();
            }
            PanelInput::Keyboard(KeyboardInput::Connected(present)) => {
                self.keyboard.set_connected(present);
                self.publish_triggers();
            }
            PanelInput::Keyboard(KeyboardInput::Key { key, pressed }) => {
                self.keyboard.set_key(key, pressed);
            }
            PanelInput::Keyboard(KeyboardInput::Modifier { modifier, pressed }) => {
                self.keyboard.set_modifier(modifier, pressed);
            }
        }
        false
    }

    fn drive_pots(&mut self, _: u64) {
        Machine::drive_pots(self);
    }

    #[inline]
    fn after_transfer(&mut self, _: u64, _: &mut Output<'_, impl FrameSink + ?Sized>) {
        if core::mem::take(&mut self.publish_pins) {
            self.publish_mapping();
        }
    }

    fn can_coalesce(&self) -> bool {
        // The arbiter excludes host inputs and gun deadlines through phi2.
        // Only opening-edge reset wiring can still require the split path.
        !self.inputs.reset_pending && !self.bus.reset_held
    }

    #[inline]
    fn reset_pending(&self) -> bool {
        self.inputs.reset_pending
    }

    #[inline]
    fn step_reset(&mut self, at: u64) {
        if self.inputs.reset_pending {
            self.reset_at_opening(at);
        } else if self.bus.reset_held {
            self.cpu.reset(false);
            self.bus.reset_held = false;
        }
    }

    #[inline]
    fn cpu_select(&self, address: u16, _: Direction) -> Self::Select {
        address.to_be_bytes()[0]
    }

    #[inline]
    fn antic_select(&self, address: u16) -> Self::Select {
        address.to_be_bytes()[0]
    }

    #[inline]
    fn is_gtia(page: Self::Select) -> bool {
        page == 0xd0
    }

    #[inline]
    fn is_pokey(page: Self::Select) -> bool {
        page == 0xd2
    }

    #[inline]
    fn needs_eager_audio(page: Self::Select, address: u16, direction: Direction) -> bool {
        Self::is_pokey(page)
            || (Self::is_gtia(page)
                && address & 0x1f == 0x1f
                && matches!(direction, Direction::Write(_)))
    }

    #[inline]
    fn cpu_bus(&mut self, at: u64, _: Self::Select, address: u16, direction: Direction) -> u8 {
        if direction == Direction::Read
            && let Some(value) = self.board.read_memory(address)
        {
            self.bus.shared = value;
            return value;
        }
        self.cpu_transfer(at, self.board.decode(address), address, direction)
    }

    fn observed_cpu_bus<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        beam: Beam,
        _: Self::Select,
        request: Proposal,
    ) -> u8 {
        // Cartridge strobes may change the map used by the next transfer.
        let selected = self.board.decode(request.pin_address);
        let backing = if X::OBSERVED {
            self.request_backing(request)
        } else {
            None
        };
        let byte = self.cpu_transfer(at, selected, request.pin_address, request.direction);
        if X::OBSERVED {
            let event = ProbeEvent::After {
                master: SALLY,
                addr: u32::from(request.pin_address),
                size: Size::Byte,
                pc: None,
                data: u32::from(byte),
                kind: cycle_kind(request),
                at,
            };
            let ignored_write = match request.direction {
                Direction::Read => None,
                Direction::Write(_) => self.ignored_write(selected),
            };
            self.probe_request(run, &event, (at, beam), request, backing, ignored_write);
            if let Direction::Write(value) = request.direction {
                let address = request.pin_address;
                let detail = Detail::Write {
                    address,
                    value,
                    register: Self::chip_register(selected),
                };
                self.observe_event(run, at, beam, detail);
            }
        }
        byte
    }

    #[inline]
    fn dma_read<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        _: Self::Select,
        address: u16,
        kind: Option<DmaKind>,
    ) {
        if !X::OBSERVED
            && let Some(value) = self.board.read_memory(address)
        {
            self.bus.shared = value;
            return;
        }
        let selected = self.board.decode(address);
        let value = self.read_bus(at, selected, address);
        self.bus.shared = value;
        if X::OBSERVED {
            let detail = Detail::Read {
                owner: kind.map_or(Owner::Idle, dma_owner),
                address,
                value,
            };
            self.observe_event(run, at, self.antic.beam(), detail);
        }
        if changes_pins(selected) {
            if at % SLOT_TICKS == 0 {
                // A P/M or display-list opening strobe belongs to this edge.
                self.publish_mapping();
            } else {
                self.publish_pins = true;
            }
        }
    }

    #[inline]
    fn refresh(&mut self, _: u64) {
        self.bus.shared = self.board.refresh_sample();
    }

    #[inline]
    fn field_cut(&mut self) {
        self.output.fields = self.output.fields.wrapping_add(1);
        self.controllers.begin_field();
    }

    #[inline]
    fn clock_pokey(&mut self) {
        self.pokey.clock_half(|code| self.keyboard.scan(code));
    }

    fn can_defer_audio(&self) -> bool {
        // POKEY's span ends before a keyboard tap. POT inputs change on
        // settled scheduler edges and the external serial pins are fixed.
        true
    }

    fn audio_edge(&mut self, at: u64, output: &mut Output<'_, impl FrameSink + ?Sized>) {
        self.output.audio.clock_at_rate(
            grid(self.profile().video()),
            at,
            self.pokey.audio().mixed,
            |index, pcm| output.pcm(index, pcm),
        );
    }

    fn audio_batch(
        &mut self,
        first: u64,
        clocks: u16,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
    ) {
        self.output.audio.clock_constant_at_rate(
            grid(self.profile().video()),
            first,
            COLOUR_TICKS,
            clocks,
            self.pokey.audio().mixed,
            |index, pcm| output.pcm(index, pcm),
        );
    }

    fn pack_colour(colour: ColourClock) -> PixelCode {
        video::pack(colour)
    }

    fn video_clock(
        &mut self,
        beam: Beam,
        x: u8,
        resolved: Resolved,
        output: &mut Output<'_, impl FrameSink + ?Sized>,
    ) {
        let at = self.bus.next_half;
        let origin = at - u64::from(x) * COLOUR_TICKS;
        let word = resolved.current.map_or(PixelCode(0), video::pack);
        self.sense_light(origin, beam.line, x, &[word], resolved.held);
        self.output
            .video
            .clock(origin, beam.line, at, resolved, output);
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
        // A line has 228 color clocks.
        let [first, ..] = ((at - origin) / COLOUR_TICKS).to_le_bytes();
        self.sense_light(origin, raster, first, words, held);
        self.output
            .video
            .clocks(origin, raster, at, words, held, output);
    }

    fn finish_output(&mut self, cut: u64, output: &mut Output<'_, impl FrameSink + ?Sized>) {
        self.output.video.finish(cut, output);
        self.output
            .audio
            .finish_at_rate(grid(self.profile().video()), cut, |index, pcm| {
                output.pcm(index, pcm);
            });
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
        (vector, instruction, returning, nmi_selected): Self::Completion,
    ) {
        if !X::OBSERVED {
            return;
        }
        if !nmi_selected && self.cpu.debug_nmi_selected() {
            self.observe_event(run, at, beam, Detail::NmiAccepted);
        }
        if let Some(vector) = vector
            && !self.inputs.reset_pending
        {
            let pc = self.cpu.registers().pc;
            let event = ProbeEvent::HandlerEntry {
                master: SALLY,
                pc: u32::from(pc),
                at,
            };
            let source = if vector == 0xfffa {
                Interrupt::Nmi
            } else {
                Interrupt::Pokey
            };
            let facts = Facts {
                interrupt: Some(source),
                ..Facts::default()
            };
            self.probe(run, &event, (at, beam), Some(pc), facts);
            self.observe_event(run, at, beam, Detail::InterruptEntry { source, pc });
        } else if instruction && self.cpu.debug_at_dispatch() {
            let event = ProbeEvent::InsnEnd { master: SALLY, at };
            let facts = Facts {
                returning,
                ..Facts::default()
            };
            self.probe(run, &event, (at, beam), None, facts);
        }
    }

    fn observe_timing<X: Exec>(&self, _: &mut Execution<'_, X>, _: u64, _: Beam, _: bool, _: bool) {
    }

    fn observe_reset<X: Exec>(&self, run: &mut Execution<'_, X>, at: u64) {
        self.observe_event(run, at, self.antic.beam(), Detail::Reset);
    }

    fn observe_opening<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        at: u64,
        beam: Beam,
        nmi: bool,
        kind: Option<DmaKind>,
    ) {
        if nmi {
            let source = if beam.line == 248 {
                Interrupt::Vbi
            } else {
                Interrupt::Dli
            };
            let already_pending = self.nmi_pending();
            self.observe_event(
                run,
                at,
                beam,
                Detail::NmiEdge {
                    source,
                    already_pending,
                },
            );
        }
        if let Some(kind) = kind {
            let owner = dma_owner(kind);
            self.observe_event(run, at, beam, Detail::Slot { owner });
        }
    }

    fn observe_slot_owner<X: Exec>(&self, run: &mut Execution<'_, X>, at: u64, beam: Beam) {
        let owner = self.slot_owner();
        self.observe_event(run, at, beam, Detail::Slot { owner });
    }

    fn observe_colour<X: Exec>(&self, run: &mut Execution<'_, X>, beam: Beam, x: u8, signals: u32) {
        run.observe(|observer| Observer::a5200_colour_clock(observer, beam.line, x, signals));
    }

    fn observe_audio<X: Exec>(&self, run: &mut Execution<'_, X>, at: u64) {
        run.observe(|observer| {
            Observer::a5200_audio(
                observer,
                Time::md(at),
                self.pokey.audio().stems,
                self.output.audio.speaker(),
            );
        });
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
        let event = ProbeEvent::Insn {
            master: SALLY,
            pc: u32::from(request.pin_address),
            at,
        };
        self.probe_request(
            run,
            &event,
            (at, beam),
            request,
            self.request_backing(request),
            None,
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
        let event = ProbeEvent::Before {
            master: SALLY,
            addr: u32::from(request.pin_address),
            kind: cycle_kind(request),
            at,
        };
        self.probe_request(
            run,
            &event,
            (at, beam),
            request,
            self.request_backing(request),
            None,
        );
    }
}

const fn cycle_kind(request: Proposal) -> CycleKind {
    match request.direction {
        Direction::Write(_) => CycleKind::Write,
        Direction::Read if matches!(request.kind, AccessKind::Opcode) => CycleKind::Fetch,
        Direction::Read => CycleKind::Read,
    }
}

/// A retained field prediction. Keep the token and its output prefix across stops.
#[derive(Clone, Copy, Debug)]
pub struct FieldTarget {
    pub target: Time,
    start: Time,
    retime: u64,
    index: u64,
    start_cut: Option<FieldCut>,
}

/// Execution and timestamped panel and controller input for an A8 system.
pub trait A8Ext {
    /// Queue a console contact at a local edge. Equal edges keep admission order.
    ///
    /// # Errors
    ///
    /// Rejects past or foreign ticks, a full queue, or provisional state.
    fn a8_console(&mut self, at: Time, input: ConsoleInput) -> Result<(), InputError>;

    /// Queue a device swap or new controller levels at a local edge. Equal
    /// edges keep admission order.
    ///
    /// # Errors
    ///
    /// Rejects past or foreign ticks, an unfitted jack, a full queue, or
    /// provisional state.
    fn a8_controller(&mut self, at: Time, input: ControllerInput) -> Result<(), InputError>;

    /// Queue a keyboard event, sharing admission order with console contacts.
    ///
    /// # Errors
    ///
    /// Rejects past or foreign ticks, a full queue, or provisional state.
    fn a8_keyboard(&mut self, at: Time, input: KeyboardInput) -> Result<(), InputError>;

    /// Cold boot with the same firmware, cartridge and seed. The panel and
    /// controller levels stay as they are, with the same devices plugged in.
    ///
    /// The new instance starts at tick zero with no pending input.
    ///
    /// # Errors
    ///
    /// Refuses a provisional system, an exhausted instance counter, or a
    /// failed cold boot.
    fn a8_power_cycle(&mut self) -> Result<(), PowerOnError>;

    /// Execute to the exclusive target, appending native GTIA and 48 kHz PCM.
    fn run_a8_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Run with stops and retain the same output prefix as uninterrupted execution.
    fn run_a8_stoppable<O, R, S>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        workspace: StopWorkspace<'_, Machine>,
        output: &mut S,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        S: Retain;

    /// Predict the next exclusive (248,0) cut from the current ANTIC beam.
    fn a8_field_target(&self) -> Option<FieldTarget>;

    /// Report actual alignment after attempting the retained prediction.
    fn a8_field_info(&self, field: FieldTarget) -> Option<FieldInfo>;

    /// Finish the native A8 raster. A gap or a short arena marks it incomplete.
    fn a8_finish_field<'a>(&self, field: FieldTarget, writer: FieldWriter<'a>)
    -> Option<Field<'a>>;
}

fn admit_panel(system: &mut System<A8>, at: Time, input: PanelInput) -> Result<(), InputError> {
    if A8::reference_bounds(system.machine(), system.cut(), at).is_none() {
        return Err(InputError::Time);
    }
    system
        .access(&owner::KEY)
        .admit(|machine| machine.inputs.insert(at.edge, input))
}

impl A8Ext for System<A8> {
    fn a8_console(&mut self, at: Time, input: ConsoleInput) -> Result<(), InputError> {
        admit_panel(self, at, PanelInput::Console(input))
    }

    fn a8_keyboard(&mut self, at: Time, input: KeyboardInput) -> Result<(), InputError> {
        admit_panel(self, at, PanelInput::Keyboard(input))
    }

    fn a8_power_cycle(&mut self) -> Result<(), PowerOnError> {
        self.state().canonical().map_err(PowerOnError::State)?;
        let instance = NonZeroU64::new(self.state().instance())
            .and_then(|instance| instance.checked_add(1))
            .ok_or(PowerOnError::InstanceExhausted)?;
        let old = self.machine();
        let mut fresh = A8::from_machine(old.cold_boot(), instance)?;
        fresh.access(&owner::KEY).drive(|machine| {
            machine.console = old.console;
            machine.keyboard = old.keyboard;
            machine.controllers = old.controllers.cold_boot();
            machine.ports = machine.controllers.devices();
            machine.publish_console();
            machine.publish_triggers();
            machine.drive_pots();
            machine.schedule_guns(0);
        });
        *self = fresh;
        Ok(())
    }

    fn a8_controller(&mut self, at: Time, input: ControllerInput) -> Result<(), InputError> {
        if A8::reference_bounds(self.machine(), self.cut(), at).is_none() {
            return Err(InputError::Time);
        }
        self.access(&owner::KEY)
            .admit(|machine| machine.controllers.insert(at.edge, input))
    }

    fn run_a8_with_output<X: Exec>(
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
        if A8::reference_bounds(self.machine(), from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if exec.stopping() {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = self
            .state()
            .canonical()
            .and_then(|()| recovery.check(self.state()))
        {
            return RunOutcome::StateError(error);
        }
        if from == target {
            return RunOutcome::Reached(from);
        }
        let mut access = self.access(&owner::KEY);
        let mut pass = access.begin_pass();
        let mut run = Execution::new_reference(exec, target, Machine::resource_table());
        execute(pass.machine_mut(), &mut run, output);
        let cut = Time::md(run.stop_at());
        pass.commit(cut);
        RunOutcome::Reached(cut)
    }

    fn run_a8_stoppable<O, R, S>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        workspace: StopWorkspace<'_, Machine>,
        output: &mut S,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        S: Retain,
    {
        run_stoppable(
            self,
            &owner::KEY,
            inspect,
            target,
            workspace,
            &mut A8StopPlan { output },
        )
    }

    fn a8_field_target(&self) -> Option<FieldTarget> {
        let machine = self.machine();
        let start = self.cut();
        let next = machine.bus.next_half;
        let beam = machine.beam();
        let opening = next - next % SLOT_TICKS;
        let approaching = beam.frame_cut() && start.edge < opening;
        let target = if approaching {
            opening
        } else {
            opening.checked_add(u64::from(machine.antic.slots_to_frame_cut()) * SLOT_TICKS)?
        };
        let target = Time::md(target);
        A8::reference_bounds(machine, start, target)?;
        let raster = if start.edge < opening {
            previous(beam, machine.profile().video())
        } else {
            beam
        };
        let offset =
            u64::from(raster.cycle) * SLOT_TICKS + (start.edge + SLOT_TICKS - opening) % SLOT_TICKS;
        Some(FieldTarget {
            target,
            start,
            retime: machine.output.retime,
            index: machine.output.fields.wrapping_sub(u64::from(approaching)),
            start_cut: (!(beam.frame_cut() && start.edge == opening)).then_some(FieldCut {
                raster: raster.line,
                offset,
                line_ticks: LINE_TICKS,
            }),
        })
    }

    fn a8_field_info(&self, field: FieldTarget) -> Option<FieldInfo> {
        let machine = self.machine();
        let aligned_end = machine.output.retime == field.retime
            && machine.bus.next_half == field.target.edge
            && machine.beam().frame_cut();
        (self.cut() == field.target).then_some(FieldInfo {
            index: field.index,
            complete: aligned_end && (field.start.edge == 0 || field.start_cut.is_none()),
            aperture: Aperture::FullRaster,
            standard: match machine.profile().video() {
                VideoStandard::Ntsc => RasterStandard::Ntsc,
                VideoStandard::Pal => RasterStandard::Pal,
            },
            start: field.start.edge,
            end: field.target.edge,
            parity: Parity::Progressive,
            aligned: field.start_cut.is_none() && aligned_end,
            start_cut: field.start_cut,
        })
    }

    fn a8_finish_field<'a>(
        &self,
        field: FieldTarget,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>> {
        let info = self.a8_field_info(field)?;
        let mut captured = writer.finish(info);
        captured.source = video::SOURCE;
        let mut raster = info.start_cut.map_or(248, |start| start.raster);
        let mut origin = info.start;
        let lines = self.machine().profile().video().field_ticks() / LINE_TICKS;
        captured.info.complete &= captured.lines.iter().all(|line| {
            let complete = line.raster == raster
                && line.origin == origin
                && line.span_count == 1
                && captured
                    .spans
                    .get(line.first_span as usize)
                    .is_some_and(|span| {
                        span.start == 0
                            && span.period == COLOUR_TICKS
                            && usize::from(span.count) == LINE_CLOCKS
                    });
            raster = if u64::from(raster) + 1 == lines {
                0
            } else {
                raster + 1
            };
            origin = origin.saturating_add(LINE_TICKS);
            complete
        }) && origin == info.end;
        Some(captured)
    }
}

struct A8StopPlan<'a, S> {
    output: &'a mut S,
}

impl<O, R, S> StopPlan<A8, O, R> for A8StopPlan<'_, S>
where
    O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    S: Retain,
{
    type OutputMark = S::Mark;

    fn mark_output(&mut self) -> S::Mark {
        self.output.mark()
    }

    fn rewind_output(&mut self, mark: &S::Mark) {
        self.output.resume(*mark);
    }

    fn execute(
        &mut self,
        machine: &mut Machine,
        run: &mut Execution<'_, Inspect<O>>,
        _: Time,
        _: Time,
    ) -> Result<(), (Time, RunFault)> {
        if run.pass() == Pass::Ties {
            execute(machine, run, &mut ());
        } else {
            execute(machine, run, self.output);
        }
        Ok(())
    }

    fn equality_target(&self, _: &Machine, cut: Time) -> Option<Time> {
        (cut.edge < MAX_CUT).then(|| Time::md(cut.edge + 1))
    }
}
