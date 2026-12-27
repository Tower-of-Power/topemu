// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: composition, power-on and host access at a
//! cut (lib.rs notes 2 and 3).

use core::num::NonZeroU64;

use top_bus::av::{Field, FieldWriter, FrameSink};
use top_cart::channelf::Image;
use top_channelf::{
    Model,
    ports::{PORT0_BUTTONS, Panel, button},
};
use top_core::{
    Composition, Exec, Execution, MachineOwner, Observer, Resource, ResourceTable, Rewind,
    RunOutcome, Slot, System, TableKind,
};
use top_state::{
    Scratch, StateError, Synced,
    file::{self, Directory, LoadReport, MediaPolicy},
    xxh64,
};
use top_time::{DomainId, Time};

use crate::{
    Firmware, LaunchError, Machine,
    output::{self, Batches, BoardSink, FieldTarget},
    state::Scalars,
};

const _: () = {
    assert!(crate::Timing::FIRST_NTSC.tick_rate == top_time::md_ticks_per_second(false));
    assert!(crate::Timing::PAL.tick_rate == top_time::LynxTimebase::TICKS_PER_SECOND);
};

pub(crate) const fn domain(model: Model) -> DomainId {
    match model {
        Model::FirstNtsc | Model::SecondNtsc => DomainId::Md,
        Model::FirstPal | Model::SecondPal => DomainId::Lynx,
    }
}

/// Room kept after the last cut, so that no tick of a machine cycle
/// overflows.
const MAX_CUT: u64 = u64::MAX - 0x40_0000;

const CPU: u8 = 0;

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(
            seed,
            b"CHNF 3850/3851/3853, line before cycle end, revision 1",
        )
    });

/// Whether a cut leaves room for a machine cycle.
pub(crate) fn valid_cut(model: Model, cut: Time) -> bool {
    cut.domain == domain(model) && cut.edge <= MAX_CUT
}

/// Why a console could not be powered on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerOnError {
    /// The board refused the launch.
    Launch(LaunchError),
    /// The kernel cannot represent the state.
    State(StateError),
}

impl Machine {
    /// The one static table of this board.
    #[must_use]
    pub const fn resource_table() -> &'static ResourceTable {
        &TABLE
    }

    /// Runs from the published cut to the exclusive target of the pass.
    fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, sink: &mut impl BoardSink) {
        let cycles = self.run_until(exec.target(), sink);
        exec.count(|counters| {
            let cpu = &mut counters.masters[usize::from(CPU)];
            cpu.steps += cycles;
            cpu.cycles += cycles;
        });
    }
}

/// The static Channel F composition.
pub struct ChannelF;

impl ChannelF {
    /// Powers a console on at tick zero, at the start of the reset sequence.
    ///
    /// # Errors
    /// Refuses incompatible firmware and a state layout the kernel
    /// cannot represent.
    pub fn power_on(
        model: Model,
        firmware: Firmware,
        cartridge: Option<Image>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        let machine =
            Machine::power_on(model, firmware, cartridge).map_err(PowerOnError::Launch)?;
        let identity = machine.identity();
        let mut synced = Synced::new(machine, instance, &identity).map_err(PowerOnError::State)?;
        synced.set_cut(Time {
            domain: domain(model),
            edge: 0,
        });
        Ok(System::from_synced(synced))
    }

    /// A new console with the firmware and the cartridge of `system`, powered
    /// on at tick zero.
    ///
    /// # Errors
    /// See [`Self::power_on`].
    pub fn power_cycle(
        system: &System<Self>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        let machine = system.machine();
        Self::power_on(
            machine.params().model(),
            machine.firmware().clone(),
            machine.cartridge().cloned(),
            instance,
        )
    }
}

impl Composition for ChannelF {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Md;

    fn reference_domain(machine: &Machine) -> DomainId {
        domain(machine.model())
    }

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    /// A cut is the first CPU clock at or after the tick the host asks for.
    fn normalize_target(machine: &Machine, target: Time) -> Option<Time> {
        if !valid_cut(machine.model(), target) {
            return None;
        }
        let period = u64::from(machine.timing().ticks_per_phi);
        let cut = Time {
            edge: target.edge.next_multiple_of(period),
            ..target
        };
        valid_cut(machine.model(), cut).then_some(cut)
    }

    fn run<X: Exec>(machine: &mut Machine, exec: &mut Execution<'_, X>, _: u64) {
        machine.advance(exec, &mut ());
    }
}

/// Runs to an exclusive target and delivers the output of the interval.
fn run_with_output<X: Exec>(
    system: &mut System<ChannelF>,
    exec: &mut X,
    target: Time,
    recovery: &mut Slot<Machine>,
    sink: &mut impl FrameSink,
) -> RunOutcome<<X::Obs as Observer>::Reason>
where
    X::Obs: Rewind,
{
    let from = system.cut();
    let Some(target) = ChannelF::normalize_target(system.machine(), target)
        .filter(|target| target.edge >= from.edge)
    else {
        return RunOutcome::InvalidTarget;
    };
    if exec.stopping() {
        return RunOutcome::InvalidPolicy;
    }
    if let Err(error) = system
        .state()
        .canonical()
        .and_then(|()| recovery.check(system.state()))
    {
        return RunOutcome::StateError(error);
    }
    if from == target {
        return RunOutcome::Reached(from);
    }
    let mut access = system.access(&owner::KEY);
    let mut pass = access.begin_pass();
    let mut run = Execution::new_reference(exec, target, &TABLE);
    let mut batches = Batches::new(sink);
    pass.machine_mut().advance(&mut run, &mut batches);
    batches.finish();
    pass.commit(target);
    RunOutcome::Reached(target)
}

pub(crate) mod owner {
    pub struct Key(());
    pub(crate) const KEY: Key = Key(());
}

impl MachineOwner for ChannelF {
    type Key = owner::Key;
}

/// Host access to a Channel F system at its published cut.
pub trait ChannelFExt {
    /// Sets the buttons and hand controller switches held from the cut on.
    /// Reset acts when it goes from released to pressed.
    ///
    /// # Errors
    /// Refuses a button that does not exist and a provisional machine.
    fn channelf_set_panel(&mut self, panel: Panel) -> Result<(), StateError>;

    /// Write one byte at a cut. `cartridge` selects physical cartridge RAM
    /// (one byte per bit on the 2102) instead of the processor scratchpad.
    ///
    /// # Errors
    /// Refuses a provisional machine, absent RAM, invalid offset or non-bit
    /// value on a 2102 board.
    fn channelf_write_ram(
        &mut self,
        cartridge: bool,
        offset: usize,
        value: u8,
    ) -> Result<(), StateError>;

    /// The reset button.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    fn channelf_reset(&mut self) -> Result<(), StateError>;

    /// Runs to the first processor clock at or after `target` and delivers
    /// the picture and sound of the interval (lib.rs notes 6 and 7).
    fn run_channelf_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        sink: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// Index of the next frame of the 48 kHz grid.
    fn channelf_audio_position(&self) -> u64;

    /// The interval from the cut to the end of the picture frame. None when
    /// no representable end is left.
    fn channelf_field_target(&self) -> Option<FieldTarget>;

    /// The field a writer captured over the runs since `field` was taken.
    /// None before the machine reached its target.
    fn channelf_finish_field<'a>(
        &self,
        field: FieldTarget,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>>;

    /// Buffer length and directory entries of a state file.
    ///
    /// # Errors
    /// Returns the file codec's capacity or layout error.
    fn channelf_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// Writes a state file and returns its length.
    ///
    /// # Errors
    /// Refuses a short buffer or a provisional machine.
    fn channelf_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error>;

    /// Replaces the machine's state with a state file.
    ///
    /// # Errors
    /// Refuses an incompatible or invalid state and leaves the machine alone.
    fn channelf_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;
}

/// The console has five buttons.
pub(crate) const fn valid_panel(panel: Panel) -> bool {
    panel.buttons & !(PORT0_BUTTONS | button::RESET) == 0
}

impl ChannelFExt for System<ChannelF> {
    fn channelf_set_panel(&mut self, panel: Panel) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            if !valid_panel(panel) {
                return Err(StateError::InvalidScalar);
            }
            if panel.buttons & !machine.panel.buttons & button::RESET != 0 {
                machine.board.press_reset();
            }
            machine.panel = panel;
            Ok(())
        })
    }

    fn channelf_write_ram(
        &mut self,
        cartridge: bool,
        offset: usize,
        value: u8,
    ) -> Result<(), StateError> {
        self.access(&owner::KEY).edit(|machine| {
            if cartridge {
                if machine.slot.smi().is_none() && value > 1 {
                    return Err(StateError::InvalidScalar);
                }
                let ram = machine.slot.ram_mut().ok_or(StateError::InvalidScalar)?;
                if !ram.set(offset, value) {
                    return Err(StateError::InvalidScalar);
                }
            } else {
                let ram = &mut machine.board.cpu_mut().registers_mut().scratchpad;
                *ram.get_mut(offset).ok_or(StateError::InvalidScalar)? = value;
            }
            Ok(((), true))
        })
    }

    fn channelf_reset(&mut self) -> Result<(), StateError> {
        self.access(&owner::KEY).admit(|machine| {
            machine.board.press_reset();
            Ok(())
        })
    }

    fn run_channelf_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        sink: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        run_with_output(self, exec, target, recovery, sink)
    }

    fn channelf_audio_position(&self) -> u64 {
        self.machine().sound.mixer().index()
    }

    fn channelf_field_target(&self) -> Option<FieldTarget> {
        output::field_target(self)
    }

    fn channelf_finish_field<'a>(
        &self,
        field: FieldTarget,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>> {
        output::finish_field(self, field, writer)
    }

    fn channelf_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .params()
            .with_file_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn channelf_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<usize, file::Error> {
        self.machine()
            .params()
            .with_file_identity(|id| file::encode(self.state(), id, output, scratch))
    }

    fn channelf_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error> {
        let params = self.machine().params().clone();
        params.with_file_identity(|id| {
            self.access(&owner::KEY).replace_state(|state| {
                file::decode(state, id, input, scratch, directory, MediaPolicy::Require)
            })
        })
    }
}

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;
