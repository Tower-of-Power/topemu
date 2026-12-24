// SPDX-License-Identifier: MPL-2.0
//! Run loop and composition of the Odyssey.
//!
//! The one master of the resource table is the line stepper. It stands for
//! no part of the console, which has no processor and no bus master
//! (ADR-0047 §4). One step is one scan line, evaluated whole at the tick
//! where it starts.

use core::num::NonZeroU64;

use top_bus::{Observer, av::FrameSink};
use top_core::{
    Composition, Exec, Execution, MachineOwner, Resource, ResourceTable, Rewind, RunOutcome,
    System, TableKind,
};
use top_state::{Slot, StateError, Synced, xxh64};
use top_time::{DomainId, Time};

use crate::{
    Config, LaunchError,
    machine::Machine,
    output::{Interval, deliver},
    state::Scalars,
};

/// The nominal master: one step is one scan line.
pub const LINE_STEPPER: u8 = 0;

/// Room kept after the last cut for the longest delay a field can start.
const MAX_CUT: u64 = u64::MAX - 0x100_0000;

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(seed, b"ODY1 line stepper, tie revision 1")
    });

impl Machine {
    /// The one static table of this board.
    #[must_use]
    pub const fn resource_table() -> &'static ResourceTable {
        &TABLE
    }
}

/// The static Odyssey composition.
pub struct Odyssey;

/// Construction failed before the machine reached its first line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerOnError {
    Launch(LaunchError),
    State(StateError),
}

impl Odyssey {
    /// Power a console on at tick zero.
    ///
    /// # Errors
    ///
    /// Refuses a board run without parameters, or a state layout the kernel
    /// cannot represent.
    pub fn power_on(config: Config, instance: NonZeroU64) -> Result<System<Self>, PowerOnError> {
        let machine = Machine::new(config).map_err(PowerOnError::Launch)?;
        let identity = machine.identity();
        let mut synced = Synced::new(machine, instance, &identity).map_err(PowerOnError::State)?;
        synced.set_cut(Time::md(0));
        Ok(System::from_synced(synced))
    }
}

impl Composition for Odyssey {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Md;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    fn reference_bounds(_: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        (valid_cut(from) && valid_cut(target) && from.edge <= target.edge)
            .then_some((from.edge, target.edge))
    }

    fn run<X: Exec>(machine: &mut Machine, exec: &mut Execution<'_, X>, _: u64) {
        machine.advance(exec, |_| {});
    }
}

impl Machine {
    /// Evaluate every line that starts before the target. The target is
    /// exclusive: a line that starts there belongs to the next pass, after
    /// the host's changes at that tick.
    fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, mut line: impl FnMut(&Self)) {
        loop {
            let start = self.board.beam.line_start;
            if start >= exec.target() {
                break;
            }
            self.step_line();
            line(self);
            exec.note_commit(LINE_STEPPER, start);
            exec.count(|counters| {
                counters.masters[usize::from(LINE_STEPPER)].steps += 1;
            });
        }
    }
}

/// Run to an exclusive target and deliver the picture of the interval.
pub(crate) fn run_with_output<X: Exec>(
    system: &mut System<Odyssey>,
    exec: &mut X,
    target: Time,
    recovery: &mut Slot<Machine>,
    sink: &mut impl FrameSink,
) -> RunOutcome<<X::Obs as Observer>::Reason>
where
    X::Obs: Rewind,
{
    let from = system.cut();
    if Odyssey::reference_bounds(system.machine(), from, target).is_none() {
        return RunOutcome::InvalidTarget;
    }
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
    let interval = Interval {
        from: from.edge,
        target: target.edge,
    };
    let mut access = system.access(&owner::KEY);
    let mut pass = access.begin_pass();
    let mut run = Execution::new_reference(exec, target, &TABLE);
    // The rest of the line that the last run stopped in.
    deliver(pass.machine_mut(), interval, sink);
    pass.machine_mut()
        .advance(&mut run, |machine| deliver(machine, interval, sink));
    let cut = Time::md(run.stop_at());
    pass.commit(cut);
    RunOutcome::Reached(cut)
}

pub(crate) mod owner {
    pub struct Key(());
    pub(crate) const KEY: Key = Key(());
}

impl MachineOwner for Odyssey {
    type Key = owner::Key;
}

/// Whether a cut leaves room for every window of the board.
pub(crate) const fn valid_cut(cut: Time) -> bool {
    matches!(cut.domain, DomainId::Md) && cut.edge <= MAX_CUT
}
