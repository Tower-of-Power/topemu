// SPDX-License-Identifier: MPL-2.0
#[cfg(feature = "md-bench")]
use top_bus::{AsyncIn, Bus, Limit, Stop};

use crate::exec::{Composition, static_table};

use super::{
    Board, Box, EXACT, Execution, FAST, M68000, MdIsland, NonZeroU64, RESETS, ResourceTable,
    System, TableKind, board, initial_main,
};

#[cfg(feature = "md-bench")]
use super::{
    MdExt, Receiver,
    scheduler::{Devices, Mode},
};

#[cfg(feature = "md-bench")]
const FAST_THREE: ResourceTable = ResourceTable {
    touchers: &[7, 3, 3, 3, 3, 0],
    influencers: [6, 5, 3, 0, 0, 0, 0, 0],
    ..FAST
};
#[cfg(feature = "md-bench")]
const AUDIT_THREE: ResourceTable = ResourceTable {
    global: true,
    audit: true,
    ..FAST_THREE
};
#[cfg(feature = "md-bench")]
const EXACT_THREE: ResourceTable = ResourceTable {
    touchers: &[7; 6],
    influencers: [7; 8],
    ..EXACT
};
#[cfg(feature = "md-bench")]
const _: () = assert!(FAST_THREE.closed(3) && AUDIT_THREE.closed(3) && EXACT_THREE.closed(3));

/// Scheduler benchmark with only the CPU masters and board storage.
pub struct MdCpuOnly;

impl MdCpuOnly {
    /// # Panics
    /// Panics if the fixed benchmark board profile cannot initialize.
    #[must_use]
    pub fn machine(rom: &[u8], instance: NonZeroU64) -> System<Self> {
        System::new(
            MdIsland::power_on(
                Board::EARLY_NTSC,
                rom.into(),
                Box::new([]),
                instance,
                &RESETS,
            )
            .expect("valid fixed benchmark board"),
        )
    }
}

impl Composition for MdCpuOnly {
    type Machine = MdIsland;
    const REFERENCE_DOMAIN: top_time::DomainId = top_time::DomainId::Md;

    fn table(kind: TableKind) -> &'static ResourceTable {
        match kind {
            TableKind::Fast => static_table!(FAST),
            TableKind::Exact => static_table!(EXACT),
            TableKind::Audit => static_table!(super::BARE_AUDIT),
        }
    }

    fn scalar_seed(machine: &Self::Machine) -> board::IslandScalars<2> {
        board::IslandScalars {
            main: M68000::scalar_seed(initial_main(), 0),
            sound: *machine.sound.state(),
            board: machine.board.state,
        }
    }

    fn run<X: crate::Exec>(machine: &mut Self::Machine, exec: &mut Execution<'_, X>, from: u64) {
        machine.run(&mut (), exec, from);
    }
}

/// Benchmark composition with a third master that issues no bus requests.
#[cfg(feature = "md-bench")]
pub struct MdWithDormantMaster;

#[cfg(feature = "md-bench")]
impl MdWithDormantMaster {
    /// Powers on the fixed early NTSC benchmark board.
    ///
    /// # Panics
    /// Panics if the fixed board profile fails to initialise.
    #[must_use]
    pub fn machine(rom: &[u8], instance: NonZeroU64) -> System<Self> {
        let mut machine = MdIsland::power_on(
            Board::EARLY_NTSC,
            rom.into(),
            Box::new([]),
            instance,
            &DormantMaster::RECEIVERS,
        )
        .expect("the benchmark uses a valid board profile");
        machine.sys.board.state.mode[2] = Mode::Dormant;
        System::new(machine)
    }
}

#[cfg(feature = "md-bench")]
impl Composition for MdWithDormantMaster {
    type Machine = MdIsland<3>;
    const REFERENCE_DOMAIN: top_time::DomainId = top_time::DomainId::Md;

    fn table(kind: TableKind) -> &'static ResourceTable {
        match kind {
            TableKind::Fast => static_table!(FAST_THREE),
            TableKind::Exact => static_table!(EXACT_THREE),
            TableKind::Audit => static_table!(AUDIT_THREE),
        }
    }

    fn scalar_seed(machine: &Self::Machine) -> board::IslandScalars<3> {
        board::IslandScalars {
            main: M68000::scalar_seed(initial_main(), 0),
            sound: *machine.sound.state(),
            board: machine.board.state,
        }
    }

    fn run<X: crate::Exec>(machine: &mut Self::Machine, exec: &mut Execution<'_, X>, from: u64) {
        machine.run(&mut DormantMaster, exec, from);
    }
}

#[cfg(feature = "md-bench")]
struct DormantMaster;

#[cfg(feature = "md-bench")]
impl MdExt for DormantMaster {}

#[cfg(feature = "md-bench")]
impl Devices<3> for DormantMaster {
    const RECEIVERS: [Receiver; 3] = [RESETS[0], RESETS[1], RESETS[0]];
    const HAS_CHANGES: bool = false;
    const RESET_SOURCE_IS_BOARD_ONLY: bool = true;

    fn now(&self, _: usize) -> u64 {
        0
    }

    fn skip(&mut self, _: usize, _: u64) {}

    fn run<B: Bus>(&mut self, _: usize, _: &mut B, _: AsyncIn, _: Limit) -> Stop {
        unreachable!("the benchmark never wakes the third master")
    }
}
