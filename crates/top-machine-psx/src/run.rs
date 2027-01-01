// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: composition, power on and host access at a cut.

use alloc::{boxed::Box, vec::Vec};
use core::num::NonZeroU64;

use top_bus::av::{Field, FieldWriter, FrameSink, Retain};
use top_core::{
    Composition, Exec, Execution, Inspect, MachineOwner, Observer, Resource, ResourceTable, Rewind,
    RuleMatch, RunFault, RunOutcome, System, TableKind,
    run::{StopWorkspace, run_stoppable},
};
use top_disc::{DiscSet, LidAction, LidError, MediaFault};
use top_psx::{ConsoleProfile, DigitalPad, card::CARD_LEN};
use top_state::{
    Scratch, Slot, StateError, Synced,
    file::{self, Directory, LoadReport, MediaPolicy},
    xxh64,
};
use top_time::{DomainId, Time};

use crate::{
    debug::{CPU, CdEvent, Register, Sinks, Space, Stops},
    machine::{BuildError, Halt, Machine},
    output,
    state::Scalars,
};

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(seed, b"PSX1 R3000, tie revision 1")
    });

/// The static PlayStation composition.
pub struct Psx;

/// Construction failed before the machine reached its first edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerOnError {
    Build(BuildError),
    State(StateError),
}

impl Psx {
    /// Powers a console on at tick zero, with nothing plugged in. The first
    /// disc of the set is in the drive; the empty set leaves it empty.
    ///
    /// # Errors
    /// Refuses a firmware image of another size, or a state layout the kernel
    /// cannot represent.
    pub fn power_on(
        profile: ConsoleProfile,
        firmware: Box<[u8]>,
        discs: DiscSet,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        let machine = Machine::new(profile, firmware, discs).map_err(PowerOnError::Build)?;
        Self::start(machine, instance).map_err(PowerOnError::State)
    }

    /// Switches the console off and on (crate note 20). The new one starts at
    /// tick zero.
    ///
    /// # Errors
    /// Returns the error of a state layout the kernel cannot represent.
    pub fn power_cycle(
        system: &System<Self>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, StateError> {
        Self::start(system.machine().switched_on(), instance)
    }

    fn start(machine: Machine, instance: NonZeroU64) -> Result<System<Self>, StateError> {
        let identity = machine.identity();
        let mut synced = Synced::new(machine, instance, &identity)?;
        synced.set_cut(Time::psx(0));
        Ok(System::from_synced(synced))
    }
}

/// Whether a tick is before the end of emulated time.
pub(crate) fn is_live(machine: &Machine, time: Time) -> bool {
    machine.params.time().is_live(time)
}

/// Runs the machine to the exclusive target of the pass, to a stop that the
/// observer asks for, or to where the host cannot read the disc (crate
/// note 18).
pub(crate) fn execute<X: Exec>(
    machine: &mut Machine,
    exec: &mut Execution<'_, X>,
    sink: &mut impl FrameSink,
    sinks: &Sinks<X::Obs>,
) -> Result<(), (Time, MediaFault)> {
    let cd = sinks.cd;
    machine.board.endpoint.cd_events = cd.filter(|_| X::OBSERVED).map(|_| Vec::new());
    machine.board.picture.wanted = sink.wants_pixels();
    let mut result = Ok(());
    // A stop inside a step brings the target nearer.
    while machine.board.edge() < exec.target() {
        let parts = match machine.observed_part(exec, sinks) {
            Ok(Some(parts)) => parts,
            Ok(None) => break,
            Err(Halt::Media(fault)) => {
                result = Err((machine.now(), fault));
                break;
            }
            Err(Halt::Horizon) => unreachable!("a target is before the end of emulated time"),
        };
        exec.count(|counters| counters.masters[usize::from(CPU)].steps += u64::from(parts));
        if let (Some(record), Some(events)) = (cd, &mut machine.board.endpoint.cd_events)
            && !events.is_empty()
        {
            exec.observe(|obs| {
                for event in &*events {
                    record(obs, event);
                }
            });
            events.clear();
        }
        machine.deliver(sink);
    }
    machine.board.endpoint.cd_events = None;
    machine.board.picture.wanted = false;
    result
}

impl Composition for Psx {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Psx;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    /// Only a disc can fail a run (crate note 18).
    fn device_can_stop(machine: &Machine) -> bool {
        !machine.board.endpoint.discs.discs().is_empty()
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    fn reference_bounds(machine: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        let time = machine.params.time();
        time.reference_bounds(time.profile(), from, target)
    }

    fn run_interval<X: Exec>(
        machine: &mut Machine,
        exec: &mut Execution<'_, X>,
        _: u64,
        _: Time,
    ) -> Result<(), (Time, RunFault)> {
        execute(
            machine,
            exec,
            &mut (),
            &Sinks {
                cd: None,
                tty: None,
            },
        )
        .map_err(|(cut, fault)| (cut, RunFault::Media(fault)))
    }

    fn run<X: Exec>(_: &mut Machine, _: &mut Execution<'_, X>, _: u64) {
        unreachable!("this composition runs through run_interval")
    }
}

pub(crate) mod owner {
    pub struct Key(());
    pub(crate) const KEY: Key = Key(());
}

impl MachineOwner for Psx {
    type Key = owner::Key;
}

impl Machine {
    /// The one static table of this board.
    #[must_use]
    pub const fn resource_table() -> &'static ResourceTable {
        &TABLE
    }
}

/// Host access to a PlayStation system at its published cut.
pub trait PsxExt {
    /// Plugs a digital pad into connector 0 or 1, or unplugs it.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn psx_set_pad(&mut self, connector: usize, plugged: bool) -> Result<(), StateError>;

    /// Sets the pressed buttons of a pad, as [`top_psx::pad::button`] bits.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn psx_set_buttons(&mut self, connector: usize, pressed: u16) -> Result<(), StateError>;

    /// Puts a memory card with these contents into slot 0 or 1, or takes the
    /// card out.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn psx_set_card(
        &mut self,
        slot: usize,
        contents: Option<&[u8; CARD_LEN]>,
    ) -> Result<(), StateError>;

    /// Puts the memory card with this tag into slot 0 or 1. The machine keeps
    /// the tag, and a state file is taken only with the same cards in the slots
    /// (crate note 17).
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn psx_insert_card(
        &mut self,
        slot: usize,
        unit: [u8; 32],
        contents: &[u8; CARD_LEN],
    ) -> Result<(), StateError>;

    /// The contents of the card in slot 0 or 1 at this cut, if there is one.
    fn psx_card(&self, slot: usize) -> Option<&[u8]>;

    /// Presses the reset button (crate note 16) and tells `output` that the
    /// picture starts again.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn psx_reset(&mut self, output: &mut impl FrameSink) -> Result<(), StateError>;

    /// Moves the reset button, which acts as it goes down (crate note 16), and
    /// tells `output` if the picture starts again.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn psx_set_reset_button(
        &mut self,
        down: bool,
        output: &mut impl FrameSink,
    ) -> Result<(), StateError>;

    /// Does one thing to the lid and the disc under it (crate note 19).
    ///
    /// # Errors
    /// Refuses a provisional machine. The inner error is the refusal of the
    /// lid, which leaves the machine as it is.
    fn psx_move_lid(&mut self, action: LidAction) -> Result<Result<(), LidError>, StateError>;

    /// Runs to the exclusive target and gives picture and sound to `output`
    /// (crate notes 13 to 15). What the machine makes beyond the target,
    /// before it stops, comes with it. A frame of the disc that the host
    /// cannot read ends the run early, at a cut (crate note 18).
    fn run_psx_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        self.run_psx_with_output_observed(exec, target, recovery, output, None)
    }

    /// As [`Self::run_psx_with_output`], with an optional CD event sink.
    fn run_psx_with_output_observed<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
        cd: Option<fn(&mut X::Obs, &CdEvent)>,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        self.run_psx_with_sinks(exec, target, recovery, output, &Sinks { cd, tty: None })
    }

    /// As [`Self::run_psx_with_output_observed`], with selectable observation sinks.
    fn run_psx_with_sinks<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
        sinks: &Sinks<X::Obs>,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// The same, to an earlier stop that the observer asks for if there is one
    /// ([`crate::debug`]). `output` gets the interval that is kept.
    fn run_psx_stoppable<O, R, S>(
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
        self.run_psx_stoppable_observed(inspect, target, workspace, output, None)
    }

    /// As [`Self::run_psx_stoppable`], with an optional CD event sink.
    fn run_psx_stoppable_observed<O, R, S>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        workspace: StopWorkspace<'_, Machine>,
        output: &mut S,
        cd: Option<fn(&mut O, &CdEvent)>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        S: Retain,
    {
        self.run_psx_stoppable_with_sinks(
            inspect,
            target,
            workspace,
            output,
            &Sinks { cd, tty: None },
        )
    }

    /// As [`Self::run_psx_stoppable_observed`], with selectable observation sinks.
    fn run_psx_stoppable_with_sinks<O, R, S>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        workspace: StopWorkspace<'_, Machine>,
        output: &mut S,
        sinks: &Sinks<O>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        S: Retain;

    /// Writes bytes of a memory, for a debugger. No access is made: the
    /// instruction cache keeps the words it holds.
    ///
    /// # Errors
    /// Refuses the firmware, a range outside the memory and a provisional
    /// machine. Nothing is written then.
    fn psx_write_memory(
        &mut self,
        space: Space,
        offset: usize,
        bytes: &[u8],
    ) -> Result<(), StateError>;

    /// Replaces registers of the processor, for a debugger.
    ///
    /// # Errors
    /// Refuses the whole list if it has a register that does not exist or
    /// register 0, and a provisional machine. Read-only bits of the status and
    /// cause registers keep their value.
    fn psx_write_registers(&mut self, edits: &[(Register, u32)]) -> Result<(), StateError>;

    /// Install a homebrew `PS-X EXE` as one debugger edit at the current cut.
    ///
    /// # Errors
    /// Refuses a provisional machine, malformed image or inaccessible RAM
    /// without changing memory, registers or debugger history.
    fn psx_load_executable(&mut self, file: &[u8]) -> Result<(), StateError>;

    /// The cut at which the present field ends if the display mode stays as
    /// it is. A run to it may leave the field unfinished if the mode changes.
    /// `None` at the end of emulated time.
    fn psx_field_candidate(&self) -> Option<Time>;

    /// Index of the next 48 kHz sound frame.
    fn psx_audio_position(&self) -> u64;

    /// Fields that have ended since power on.
    fn psx_fields_completed(&self) -> u64;

    /// The field that ended last, with the lines that `writer` has captured
    /// since the one before it ended. `None` before the first has ended, and
    /// after a reset until the next one has.
    fn psx_finish_field<'a>(&self, writer: FieldWriter<'a>) -> Option<Field<'a>>;

    /// Buffer length and directory entries of a state file.
    ///
    /// # Errors
    /// Returns the file codec's capacity or layout error.
    fn psx_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// Writes a state file and returns its length.
    ///
    /// # Errors
    /// Refuses a short buffer or a provisional machine.
    fn psx_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error>;

    /// Replaces the machine's state with a state file.
    ///
    /// # Errors
    /// Refuses an incompatible or invalid state and leaves the machine
    /// alone. [`OTHER_CARD`](crate::OTHER_CARD) says that other cards are in the
    /// slots; [`Scalars::cards`] of the scratch then has those of the file.
    fn psx_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;
}

impl PsxExt for System<Psx> {
    fn psx_set_pad(&mut self, connector: usize, plugged: bool) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.set_pad(connector, plugged.then(DigitalPad::new));
            Ok(())
        })
    }

    fn psx_set_buttons(&mut self, connector: usize, pressed: u16) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.set_buttons(connector, pressed);
            Ok(())
        })
    }

    fn psx_set_card(
        &mut self,
        slot: usize,
        contents: Option<&[u8; CARD_LEN]>,
    ) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.set_card(slot, contents);
            Ok(())
        })
    }

    fn psx_insert_card(
        &mut self,
        slot: usize,
        unit: [u8; 32],
        contents: &[u8; CARD_LEN],
    ) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.insert_card(slot, unit, contents);
            Ok(())
        })
    }

    fn psx_card(&self, slot: usize) -> Option<&[u8]> {
        self.machine().card(slot)
    }

    fn psx_reset(&mut self, output: &mut impl FrameSink) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.reset();
            Ok(())
        })?;
        output.field_restart(self.machine().board.edge());
        Ok(())
    }

    fn psx_set_reset_button(
        &mut self,
        down: bool,
        output: &mut impl FrameSink,
    ) -> Result<(), StateError> {
        let pressed = self
            .access(&owner::KEY)
            .admit(|machine| Ok(machine.set_reset_button(down)))?;
        if pressed {
            output.field_restart(self.machine().board.edge());
        }
        Ok(())
    }

    fn psx_move_lid(&mut self, action: LidAction) -> Result<Result<(), LidError>, StateError> {
        self.access(&owner::KEY)
            .admit(|machine| Ok(machine.move_lid(action)))
    }

    fn run_psx_with_sinks<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
        sinks: &Sinks<X::Obs>,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        let from = self.cut();
        if Psx::reference_bounds(self.machine(), from, target).is_none() {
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
        if let Err(error) = self.save(recovery) {
            return RunOutcome::StateError(error);
        }
        let mut access = self.access(&owner::KEY);
        let mut pass = access.begin_pass();
        let mut run = Execution::new_reference(exec, target, &TABLE);
        match execute(pass.machine_mut(), &mut run, output, sinks) {
            Ok(()) => {
                pass.commit(target);
                RunOutcome::Reached(target)
            }
            // Every part before it is whole, so nothing has to be undone.
            Err((cut, fault)) => {
                pass.commit(cut);
                RunOutcome::MediaFault { cut, fault }
            }
        }
    }

    fn run_psx_stoppable_with_sinks<O, R, S>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        workspace: StopWorkspace<'_, Machine>,
        output: &mut S,
        sinks: &Sinks<O>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        S: Retain,
    {
        let StopWorkspace {
            recovery,
            equality,
            mut receipts,
        } = workspace;
        let mut goal = target;
        let mut lost = None;
        loop {
            let workspace = StopWorkspace {
                recovery: &mut *recovery,
                equality: &mut *equality,
                receipts: receipts.as_deref_mut(),
            };
            let mut stops = Stops {
                sink: output,
                sinks,
            };
            match run_stoppable(self, &owner::KEY, inspect, goal, workspace, &mut stops) {
                // The driver went back to the start. Everything before the
                // frame that cannot be read is whole, so it runs again.
                RunOutcome::MediaFault { cut, fault }
                    if cut.edge > self.cut().edge && cut.edge < goal.edge =>
                {
                    goal = cut;
                    lost = Some(fault);
                }
                RunOutcome::Reached(cut) => {
                    return match lost {
                        Some(fault) => RunOutcome::MediaFault { cut, fault },
                        None => RunOutcome::Reached(cut),
                    };
                }
                RunOutcome::MediaFault { fault, .. } => {
                    let cut = self.cut();
                    return RunOutcome::MediaFault { cut, fault };
                }
                outcome => return outcome,
            }
        }
    }

    fn psx_write_memory(
        &mut self,
        space: Space,
        offset: usize,
        bytes: &[u8],
    ) -> Result<(), StateError> {
        self.access(&owner::KEY)
            .admit(|machine| machine.write_memory(space, offset, bytes))
    }

    fn psx_write_registers(&mut self, edits: &[(Register, u32)]) -> Result<(), StateError> {
        self.access(&owner::KEY)
            .admit(|machine| machine.write_registers(edits))
    }

    fn psx_load_executable(&mut self, file: &[u8]) -> Result<(), StateError> {
        self.access(&owner::KEY)
            .edit(|machine| Ok(((), machine.load_executable(file)?)))
    }

    fn psx_field_candidate(&self) -> Option<Time> {
        output::field_candidate(self)
    }

    fn psx_audio_position(&self) -> u64 {
        self.machine().board.sound.next()
    }

    fn psx_fields_completed(&self) -> u64 {
        output::fields_completed(self)
    }

    fn psx_finish_field<'a>(&self, writer: FieldWriter<'a>) -> Option<Field<'a>> {
        output::finish_field(self, writer)
    }

    fn psx_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn psx_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::encode(self.state(), id, output, scratch))
    }

    fn psx_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error> {
        let params = self.machine().params.detached();
        params.with_file_identity(|id| {
            self.access(&owner::KEY).replace_state(|state| {
                file::decode(state, id, input, scratch, directory, MediaPolicy::Require)
            })
        })
    }
}
