//! One Mega Drive with a unit on each of its two edges (ADR-0041 §2.2).
//!
//! A [`Tower`] owns the console and what is plugged into it. Each unit owns its
//! devices and its side of the connector. Neither unit names the other: what
//! crosses between them is listed in the header of `attached`.
//!
//! | Machine | Cartridge edge | Expansion edge |
//! |---|---|---|
//! | `S32xMachine` | `x32::S32xUnit` | `NoExpansion` |
//! | `CdMachine` | `ConsoleSlot` | `mcd::MegaCdUnit` |
//! | `S32xCdMachine` | `x32::S32xUnit` | `mcd::MegaCdUnit` |
//!
//! The plain console is [`MdMachine`] itself, without a tower around it. The
//! cartridge of every machine is still in the chip block of the console.
//!
//! [`TowerOf`] is the composition of a pair of sides. It has the only
//! [`Composition`] implementation of the family. What a pair cannot derive
//! from its two sides is in its [`Shape`]: the resource tables, the admitted
//! profiles and the entry of its driver.

use core::{cmp::Ordering, marker::PhantomData};

use top_state::Stateful;
use top_time::{DomainId, DomainTimebase, Time};

use super::{ConsoleSlot, MdMachine, NoExpansion};
use crate::exec::{Composition, Exec, Execution, RunFault, TableKind};
use crate::{MachineOwner, ResourceTable, application_rank};

mod owner {
    /// Capability of the Mega Drive family to edit, run and recover its machines.
    pub struct Key(());
    pub(crate) const KEY: Key = Key(());
}
pub(crate) use owner::KEY;

/// A console, the unit on its cartridge edge and the unit on its expansion
/// edge. `C` is the power-on configuration of the whole assembly.
pub struct Tower<S, E, C> {
    pub(crate) md: MdMachine,
    pub(crate) slot: S,
    pub(crate) expansion: E,
    pub(crate) config: C,
}

/// A unit that can sit on the cartridge edge.
pub trait SlotSide: 'static {
    /// The unit has bus masters of its own on the console's clock tree. After
    /// one of them runs, an expansion that slices time takes its bounds again.
    const ADDS_MASTERS: bool;
}

/// A unit that can sit on the expansion edge.
pub trait ExpansionSide: 'static {
    /// The unit brings its own clock domain and its driver slices time, so
    /// the driver of the cartridge edge runs inside one of its slices.
    const SLICES_TIME: bool;
}

impl SlotSide for ConsoleSlot {
    const ADDS_MASTERS: bool = false;
}

impl ExpansionSide for NoExpansion {
    const SLICES_TIME: bool = false;
}

/// The composition of one console with a unit on each edge.
pub struct TowerOf<S, E>(PhantomData<fn() -> (S, E)>);

/// What only the pair of sides knows. Implemented for the four pairs that
/// exist and for nothing else. The defaults are those of [`Composition`].
pub trait Shape: 'static {
    type Machine: Stateful;
    const SINGLE_STEP: bool = false;
    const SECOND_DOMAIN: Option<DomainId> = None;

    fn console(machine: &Self::Machine) -> &MdMachine;
    fn table(kind: TableKind) -> &'static ResourceTable;
    fn scalar_seed(machine: &Self::Machine) -> <Self::Machine as Stateful>::Scalars;

    fn admits<X: Exec>(_machine: &Self::Machine, _exec: &X, _kind: TableKind) -> bool {
        true
    }
    fn state_refusal(_machine: &Self::Machine) -> Option<&'static str> {
        None
    }
    fn mark_private_recovery(_machine: &mut Self::Machine) -> bool {
        false
    }
    fn device_can_stop(_machine: &Self::Machine) -> bool {
        true
    }
    fn reference_bounds(_machine: &Self::Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        (from.domain == DomainId::Md && target.domain == DomainId::Md && from.edge <= target.edge)
            .then_some((from.edge, target.edge))
    }
    fn joint_order(_machine: &Self::Machine, _a: Time, _b: Time) -> Option<Ordering> {
        None
    }
    fn cd_observation_clock(_machine: &Self::Machine) -> Option<(DomainTimebase, bool)> {
        None
    }

    /// Run one host interval. It names the execution split and the variants
    /// of the two units; a combination not named here is never compiled.
    ///
    /// # Errors
    /// The fault of a unit, with the time at which it stopped the run.
    fn enter<X: Exec>(
        machine: &mut Self::Machine,
        exec: &mut Execution<'_, X>,
        from: u64,
        target: Time,
    ) -> Result<(), (Time, RunFault)>;
}

impl<S: SlotSide, E: ExpansionSide> Composition for TowerOf<S, E>
where
    (S, E): Shape,
{
    type Machine = <(S, E) as Shape>::Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Md;
    const SINGLE_STEP: bool = <(S, E) as Shape>::SINGLE_STEP;
    const SECOND_DOMAIN: Option<DomainId> = <(S, E) as Shape>::SECOND_DOMAIN;

    fn table(kind: TableKind) -> &'static ResourceTable {
        <(S, E) as Shape>::table(kind)
    }

    fn admits<X: Exec>(machine: &Self::Machine, exec: &X, kind: TableKind) -> bool {
        <(S, E) as Shape>::admits(machine, exec, kind)
    }

    fn state_refusal(machine: &Self::Machine) -> Option<&'static str> {
        <(S, E) as Shape>::state_refusal(machine)
    }

    fn mark_private_recovery(machine: &mut Self::Machine) -> bool {
        <(S, E) as Shape>::mark_private_recovery(machine)
    }

    fn master_rank(machine: &Self::Machine, master: u8) -> u8 {
        application_rank(master, <(S, E) as Shape>::console(machine).reverse_rank())
    }

    fn device_can_stop(machine: &Self::Machine) -> bool {
        <(S, E) as Shape>::device_can_stop(machine)
    }

    fn reference_bounds(machine: &Self::Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        <(S, E) as Shape>::reference_bounds(machine, from, target)
    }

    fn joint_order(machine: &Self::Machine, a: Time, b: Time) -> Option<Ordering> {
        <(S, E) as Shape>::joint_order(machine, a, b)
    }

    fn cd_observation_clock(machine: &Self::Machine) -> Option<(DomainTimebase, bool)> {
        <(S, E) as Shape>::cd_observation_clock(machine)
    }

    #[allow(clippy::inline_always)] // Every run passes here; it must not become a call.
    #[inline(always)]
    fn run_interval<X: Exec>(
        machine: &mut Self::Machine,
        exec: &mut Execution<'_, X>,
        from: u64,
        target: Time,
    ) -> Result<(), (Time, RunFault)> {
        <(S, E) as Shape>::enter(machine, exec, from, target)
    }

    fn scalar_seed(machine: &Self::Machine) -> <Self::Machine as Stateful>::Scalars {
        <(S, E) as Shape>::scalar_seed(machine)
    }

    #[allow(clippy::inline_always)] // As `run_interval`.
    #[inline(always)]
    fn run<X: Exec>(machine: &mut Self::Machine, exec: &mut Execution<'_, X>, from: u64) {
        let target = Time::md(exec.target);
        <(S, E) as Shape>::enter(machine, exec, from, target)
            .expect("use the domain-qualified entry of a tower with a Mega CD");
    }
}

impl<S: SlotSide, E: ExpansionSide> MachineOwner for TowerOf<S, E>
where
    (S, E): Shape,
{
    type Key = owner::Key;
}
