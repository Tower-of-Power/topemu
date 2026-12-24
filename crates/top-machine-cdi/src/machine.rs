// SPDX-License-Identifier: MPL-2.0
//! The player on the kernel: the board and its processor, launch identity,
//! power on and runs to a cut (note 13 of the crate header).

extern crate alloc;

use alloc::sync::Arc;
use core::{marker::PhantomData, num::NonZeroU64};

use sha2::{Digest, Sha256};
use top_bus::Observer;
use top_core::{
    Composition, Exec, Execution, MachineOwner, ResourceTable, Rewind, RunOutcome, System,
    TableKind,
};
use top_m48t08::SIZE as BATTERY_BYTES;
use top_m68000::{Config as CpuConfig, Cpu, Profile, Registers, Scalars as CpuScalars};
use top_state::{MachineIdentity, Slot, StateError, Stateful, Synced};
use top_time::{CdiStandard, CdiTimebase, ClockDef, DomainId, Ratio, Time, civil::CivilTime};

use crate::{
    BEHAVIOUR_EPOCH, MACHINE_TAG,
    board::{Board, Config, LaunchError, PointerPort, Sink},
    run::{CPU, advance, resource_table},
    state::Scalars,
};

pub(crate) const POSITIONAL_REVISION: u16 = 1;
const WIRING: &[u8] = b"CD-i Mono-I: SCC68070, MCD212 with 1 MiB, CDIC without a disc, SLAVE messages, 8 KiB battery RAM";

/// What a player is powered on with.
pub struct Launch<'a> {
    pub config: Config,
    /// The user's image. There is no substitute for it.
    pub system_rom: Option<Arc<[u8]>>,
    /// Contents of the battery RAM. A new one is clear.
    pub battery: Option<&'a [u8; BATTERY_BYTES]>,
    /// Date and time at tick zero, for a clock that does not go on from the
    /// battery RAM (ADR-0069 §3).
    pub now: CivilTime,
    /// Seconds that the clock of `battery` ran since it was saved. With
    /// `None` it takes `now` instead. Means nothing without `battery`.
    pub away: Option<u64>,
    /// The sockets that have a pointing device.
    pub pointers: [bool; 2],
}

/// Launch inputs that a state must agree with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Parameters {
    pub(crate) config: Config,
    fingerprint: [u8; 16],
}

impl Parameters {
    fn new(config: Config, system_rom: &[u8], processor: [u8; 4]) -> Self {
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(WIRING);
        hash.update(processor);
        hash.update([match config.standard {
            CdiStandard::Hz50 => 0,
            CdiStandard::Hz60 => 1,
        }]);
        hash.update(CdiTimebase::TICKS_PER_SECOND.to_be_bytes());
        hash.update(resource_table().fingerprint().to_be_bytes());
        hash.update(BEHAVIOUR_EPOCH.to_be_bytes());
        hash.update(POSITIONAL_REVISION.to_be_bytes());
        hash.update(Sha256::digest(system_rom));
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        Self {
            config,
            fingerprint,
        }
    }
}

/// The processor configuration of a board.
pub(crate) fn processor(config: Config) -> CpuConfig {
    let period = CdiTimebase::new(config.standard).processor_clock();
    CpuConfig {
        master: CPU,
        clock: ClockDef {
            domain: DomainId::Cdi,
            period: NonZeroU64::new(period).expect("a clock has a period"),
            phase: 0,
            cost: Ratio::IDENTITY,
        },
    }
}

/// What the registers hold at power on. The reset sequence replaces the
/// supervisor stack pointer and the program counter.
pub(crate) const REGISTERS: Registers = Registers {
    d: [0; 8],
    a: [0; 7],
    usp: 0,
    ssp: 0,
    sr: 0x2700,
    au: 0,
    ird: 0,
    irc: 0,
};

/// A CD-i player with a processor of the 68000 family. The board has a
/// `Cpu<Scc68070>`. Its profile (#3384) is not on main yet, and takes the
/// place of `P` when it is: with another one, this is a test bench.
pub struct Machine<P: Profile> {
    pub(crate) params: Parameters,
    pub(crate) cpu: Cpu<P>,
    pub(crate) board: Board,
}

impl<P: Profile> Machine<P>
where
    Cpu<P>: Stateful<Scalars = CpuScalars, Config = CpuConfig>,
{
    /// Assembles a player that stands at tick zero.
    ///
    /// # Errors
    ///
    /// Refuses a missing system ROM and one of the wrong size.
    pub fn new(launch: Launch<'_>) -> Result<Self, LaunchError> {
        let config = launch.config;
        let mut board = Board::new(config, launch.system_rom)?;
        let battery = board.battery_mut();
        match (launch.battery, launch.away) {
            (Some(contents), Some(away)) => {
                battery.restore(contents);
                battery.advance(away);
            }
            (Some(contents), None) => {
                battery.restore(contents);
                battery.set_date(launch.now);
            }
            (None, _) => {
                battery.set_date(launch.now);
                battery.start();
            }
        }
        for (port, connected) in [PointerPort::One, PointerPort::Two]
            .into_iter()
            .zip(launch.pointers)
        {
            board.connect_pointer(port, connected);
        }
        Ok(Self {
            params: Parameters::new(config, board.system_rom(), Cpu::<P>::CHUNK),
            cpu: Cpu::power_on(processor(config), REGISTERS, 0),
            board,
        })
    }

    #[must_use]
    pub const fn processor(&self) -> &Cpu<P> {
        &self.cpu
    }

    #[must_use]
    pub const fn board(&self) -> &Board {
        &self.board
    }

    /// Identity of this launch for the kernel's state envelope.
    #[must_use]
    pub fn identity(&self) -> MachineIdentity<'static> {
        MachineIdentity {
            fingerprint: self.params.fingerprint,
            behaviour_epoch: u32::from(BEHAVIOUR_EPOCH),
            tables: resource_table().fingerprint(),
            continuations: &[],
            host_event_capacity: 0,
        }
    }
}

/// The static CD-i composition over its processor.
pub struct Cdi<P>(PhantomData<P>);

impl<P: Profile> Cdi<P>
where
    Cpu<P>: Stateful<Scalars = CpuScalars, Config = CpuConfig>,
{
    /// Powers a player on at tick zero.
    ///
    /// # Errors
    ///
    /// Returns the kernel's error for a state layout it cannot represent.
    pub fn power_on(machine: Machine<P>, instance: NonZeroU64) -> Result<System<Self>, StateError> {
        let identity = machine.identity();
        let mut synced = Synced::new(machine, instance, &identity)?;
        synced.set_cut(Time::cdi(0));
        Ok(System::from_synced(synced))
    }
}

impl<P: Profile> Composition for Cdi<P>
where
    Cpu<P>: Stateful<Scalars = CpuScalars, Config = CpuConfig>,
{
    type Machine = Machine<P>;
    const REFERENCE_DOMAIN: DomainId = DomainId::Cdi;

    fn table(_: TableKind) -> &'static ResourceTable {
        resource_table()
    }

    fn scalar_seed(machine: &Machine<P>) -> Scalars {
        machine.scalars()
    }

    /// Any tick of the grid is a cut (note 9 of the crate header).
    fn normalize_target(machine: &Machine<P>, target: Time) -> Option<Time> {
        let live = target.domain == DomainId::Cdi && machine.board.timebase().is_live(target);
        live.then_some(target)
    }

    fn run<X: Exec>(machine: &mut Machine<P>, exec: &mut Execution<'_, X>, from: u64) {
        advance(&mut machine.board, &mut machine.cpu, exec, from, &mut ());
    }
}

mod owner {
    pub struct Key(());
    pub(super) const KEY: Key = Key(());
}

impl<P: Profile> MachineOwner for Cdi<P>
where
    Cpu<P>: Stateful<Scalars = CpuScalars, Config = CpuConfig>,
{
    type Key = owner::Key;
}

/// Runs of a CD-i system that deliver what the board shows.
pub trait CdiExt<P: Profile>
where
    Cpu<P>: Stateful<Scalars = CpuScalars, Config = CpuConfig>,
{
    /// Runs to the cut `target`. Stops of a debugger are not supported yet.
    fn run_cdi_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine<P>>,
        output: &mut impl Sink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;
}

impl<P: Profile> CdiExt<P> for System<Cdi<P>>
where
    Cpu<P>: Stateful<Scalars = CpuScalars, Config = CpuConfig>,
{
    fn run_cdi_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine<P>>,
        output: &mut impl Sink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        let from = self.cut();
        let target = match Cdi::normalize_target(self.machine(), target) {
            Some(target) if target.edge >= from.edge => target,
            _ => return RunOutcome::InvalidTarget,
        };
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
        let mut run = Execution::new_reference(exec, target, resource_table());
        let machine = pass.machine_mut();
        advance(
            &mut machine.board,
            &mut machine.cpu,
            &mut run,
            from.edge,
            output,
        );
        let cut = Time::cdi(run.stop_at());
        pass.commit(cut);
        RunOutcome::Reached(cut)
    }
}
