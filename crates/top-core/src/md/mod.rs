// SPDX-License-Identifier: MPL-2.0
//! Mega Drive / Genesis assembly: scheduled buses, state wiring and `System<Md>`.
//!
//! The hardware notes live with each unit: board, arbitration and TMSS in
//! `crates/top-core/src/md/board.rs`, address decode in
//! `crates/top-md/src/decode.rs`, the cartridge connector in
//! `crates/top-cart/src/lib.rs`, controller ports in `crates/top-io/src/lib.rs`
//! and the VDP in `crates/top-vdp/src/lib.rs`.
//!
//! # Physical units
//!
//! | Physical unit | Implementation | Needs the kernel? |
//! | --- | --- | --- |
//! | Console board straps, refresh profile, TMSS firmware image | `top_md::board` | No |
//! | Address decode of the board and system ASIC | `top_md::decode`; resource masks in `decode` | No; masks yes |
//! | Bus arbiter, Z80 bridge, TMSS latches, work and sound RAM | `board::BoardState`, `scheduler`, `play`, `effects` | Yes |
//! | 68000 and Z80 | `top_m68000`, `top_z80`; clocks and entry state in this module | Chips no; wiring yes |
//! | VDP and its DMA bus master | `top_vdp`; `chips::Dma`, `chips::Dots` | Chip no; bus master and output yes |
//! | YM2612 / YM3438, PSG and analogue mix | `top_opn2`, `top_psg`, `top_audio::md`; mix cursor in `chips`, expansion stems and staged frames in `chips::av` | Devices no; cursor yes |
//! | I/O controller and its UARTs | `top_io::{Io, uart}` | No |
//! | Pads, mice, taps, keyboards, light guns, XBAND keyboard | `top_io` (`pad`, `nibble`, `keyboard`, `gun`, `xband`) | No |
//! | Cartridge boards, mappers, saves and flash cartridges | `top_cart` (`board`, `mapper`, `eeprom`, `flash`, `transport`, `megasd`) | No |
//! | Sega Virtua Processor cartridge | `top_svp`; its bus grants in `chips` and `scheduler`; the chip is held by `chips::slot::SlotContents` | Chip no; grants yes |
//! | Sonic & Knuckles lock-on cartridge | `top_cart` (`lock_on`), a unit with its own cartridge edge; `Mapper::LockOn` is the superseded one-image form | No |
//! | XBAND modem cartridge | `top_cart` (`xband`, `xband_asic`) | No |
//! | Mega Net cartridge | `top_cart` (`meganet`); its host modem is in `top-runtime` | No |
//! | Power Base Converter | `top_md::pbc`; Z80-only run profile in `scheduler` | Unit no; run profile yes |
//!
//! `guest` (guest diagnostics), `debugger`, `benchmark` and the file schema in
//! `machine::file` are host tooling over the assembly, not physical units.
//!
//! # Connectors
//!
//! | Connector | What plugs in | Selected by |
//! | --- | --- | --- |
//! | Cartridge slot | Native cartridge or Power Base Converter | `pbc::Media` |
//! | Cartridge slot | 32X adapter, `crate::x32` | `adapter::AdapterWindow` and the `S32x` composition |
//! | 32X cartridge slot (pass-through) | Native cartridge, Mega `EverDrive` PRO, paged RAM board, or nothing | `crate::x32::map::CartridgeSlot`; the medium is held by `chips::slot::SlotContents` (`cart`, `pro`, `pcb_ram_cart`) |
//! | XBAND cartridge slot (pass-through) | One native game cartridge | `top_cart::Cartridge::new_xband` |
//! | Lock-on slot (pass-through) | One native cartridge | `top_cart::Cartridge::new_lock_on` |
//! | Power Base Converter slots (pass-through) | One SMS cartridge or Sega Card | `top_md::pbc::PbcMedia` |
//! | Expansion port | Mega CD, `crate::mcd`; `crate::mld` adds the Sega PAC to it | `CdPort` (`crates/top-core/src/mcd/adapter.rs`) and the `MdCd` composition; the PAC sound tracks cross as `crate::mld::{Tracks, Levels}` |
//! | Expansion port and cartridge slot together | Mega CD plus 32X, `crate::x32cd` | `attached` with both `CdPort` and `AdapterWindow` |
//! | Controller ports 1 and 2 | `top_io::Accessory` through `top_io::Attachment` | `top_io::PortId::{One, Two}`; the XBAND keyboard fits port 2 only |
//! | Team Player sockets | `top_io::Socket` | `top_io::Attachment::sockets` |
//! | EXT port | The same `top_io` port model; no EXT-only unit is implemented | `top_io::PortId::Ext` |
//!
//! The `Md` composition covers the console with a native cartridge or the
//! Power Base Converter. `S32x`, `MdCd` and `S32xCd` add the units. All four
//! are a `tower::TowerOf` a unit per edge, and each has its own `tower::Shape`.
//! The machine of the last three is a `tower::Tower`.

mod adapter;
mod attached;
#[cfg(any(test, feature = "md-bench"))]
pub(super) mod benchmark;
#[path = "../mcd/adapter.rs"]
mod cd_adapter;
mod tower;
pub(crate) use adapter::AdapterWindow;
pub(crate) use attached::{ConsoleSlot, NoExpansion};
pub(crate) use cd_adapter::CdPort;
pub(crate) use tower::KEY as OWNER_KEY;
pub(crate) use tower::{ExpansionSide, Shape, SlotSide, Tower, TowerOf};
mod board;
mod chips;
pub(crate) use crate::cpu_identity::{continuation_identity, initial_main};
#[cfg(test)]
pub(crate) use chips::BURSTS_STARTED;
mod debugger;
pub use debugger::{
    DebugMemoryChange, DebugMemorySpace, DebugMemoryWrite, DebugRegisterChange, DebugRegisterId,
    DebugRegisterPoke, DebugRegisterPokeError, DebugWriteMemoryError, PeekError,
};
pub(crate) use debugger::{M68kPhaseRegisters, announce_handlers};
mod decode;

pub(crate) const VDP_FAULT_SOURCE: top_bus::SourceId =
    top_bus::SourceId::Device(decode::Target::VdpData as u16);

/// Starts a pass on the Mega Drive grid from a bare edge. Every Sega machine
/// in the kernel runs on this grid.
pub(crate) trait MdPass<'a, X> {
    fn new(exec: &'a mut X, target: u64, table: &'static ResourceTable) -> Self;
}

impl<'a, X: crate::Exec> MdPass<'a, X> for Execution<'a, X> {
    #[inline]
    fn new(exec: &'a mut X, target: u64, table: &'static ResourceTable) -> Self {
        Self::new_reference(exec, Time::md(target), table)
    }
}

mod effects;
mod guest;
mod machine;
mod overclock;
mod pbc;
pub use machine::{
    FieldInterval, HackId, MdFileTools, MdLoadError, MdMachine, MdMedium, MdMediumRole,
    MdMemoryRegion, MdOptions, MdOutput, MdScalars, RamImport, RamImportError, RenderError,
    SvpClockMultiplier, VideoHackDefaults, VideoHackFirings, VideoHacks, VideoObservations,
    cartridge_ticks_per_ms,
};
pub use overclock::MainClock;
pub use pbc::{PBC_VIDEO_ACCURACY, PbcHost, PbcLoadError, PbcMedia};
mod scheduler;

#[cfg(any(test, feature = "md-bench"))]
use alloc::boxed::Box;
#[cfg(test)]
use core::num::NonZeroU32;
use core::num::NonZeroU64;

use top_bus::{EdgeRule, Filter, Receiver, Receiving};
use top_m68000::{M68000, Registers};
#[cfg(any(test, feature = "md-bench"))]
use top_state::{MachineIdentity, Synced, xxh64};
use top_state::{MemBlock, Pod, Put, StateError, Stateful};
use top_time::{ClockDef, DomainId, DomainTimebase, Epoch, M68000_TICKS, Ratio, Time, Z80_TICKS};
use top_z80::{Silicon, Z80, Z80Config};

use crate::exec::{Execution, SubmitError, System, TableKind, static_table};
use crate::{MasterSlot, Resource, ResourceTable};

use board::BoardState;
pub use board::{Board, Refresh};
pub use top_md::board::OPEN_TMSS_ROM;

/// Scalar image of the plain Mega Drive composition.
#[cfg(test)]
type LegacyScalars = board::IslandScalars<2>;
pub use scheduler::{DeviceEdges, DeviceView, Occupancy, OpenWait};

/// Debug master local to the MD and Mega CD cartridge compositions.
/// SVP and the 32X DMACs cannot occupy the cartridge slot together.
pub const SSP1601_MASTER: u8 = 6;

const MAIN: u8 = MasterSlot::M68000 as u8;
const SOUND: u8 = MasterSlot::Z80 as u8;
const MAIN_CLOCK: ClockDef = clock(M68000_TICKS);
const SOUND_CLOCK: ClockDef = clock(Z80_TICKS);
const TIMEBASE: DomainTimebase = DomainTimebase::new(Epoch::NTSC_CD);

const fn clock(period: u32) -> ClockDef {
    ClockDef {
        domain: DomainId::Md,
        period: NonZeroU64::new(period as u64).expect("nonzero CPU clock"),
        phase: 0, // placeholder, U-0059
        cost: Ratio::IDENTITY,
    }
}

const MAIN_CONFIG: top_m68000::Config = top_m68000::Config {
    master: MAIN,
    clock: MAIN_CLOCK,
};
const SOUND_CONFIG: Z80Config = Z80Config {
    master: SOUND,
    domain: DomainId::Md,
    period: core::num::NonZeroU32::new(Z80_TICKS).unwrap(),
    silicon: Silicon::Nmos,
    private_ram_halt: true,
};

const fn pbc_sound_config() -> Z80Config {
    Z80Config {
        private_ram_halt: false,
        ..SOUND_CONFIG
    }
}

const fn pbc_entry_registers() -> top_z80::Registers {
    top_z80::Registers {
        hl: 0xe001,
        sp: 0xdfff,
        r: 0x04,
        pc: 0,
        ..top_z80::Registers::power_on()
    }
}

const RESETS: [Receiver; 2] = [
    Receiver {
        clock: MAIN_CLOCK,
        filter: Filter::Stages(1),
        edge_rule: EdgeRule::Into(1),
    },
    Receiver {
        clock: SOUND_CLOCK,
        filter: Filter::Stages(1),
        edge_rule: EdgeRule::Into(1),
    },
];
const BUSREQ: Receiver = Receiver {
    clock: SOUND_CLOCK,
    filter: Filter::Direct,
    edge_rule: EdgeRule::None,
};

const _: () = {
    assert!(Receiving::<1>::supports(RESETS[0].filter));
    assert!(Receiving::<1>::supports(RESETS[1].filter));
    assert!(Receiving::<0>::supports(BUSREQ.filter));
};

impl Resource {
    const MD_BUSES: [Self; 2] = [Self::Main, Self::Sound];
    const MD: [Self; 6] = [
        Self::Main,
        Self::Sound,
        Self::Bridge,
        Self::Board,
        Self::Vdp,
        Self::Global,
    ];

    // The local decoder uses a separate six-bit resource mask.
    const fn bit(self) -> u8 {
        debug_assert!((self as usize) < Self::MD.len());
        1 << self as u8
    }
}

const MD_RESOURCES: usize = Resource::MD.len();

#[cfg(any(test, feature = "md-bench"))]
const FAST: ResourceTable = ResourceTable {
    touchers: &[3, 3, 3, 3, 3, 0],
    influencers: [1 << SOUND, 1 << MAIN, 0, 0, 0, 0, 0, 0],
    global: false,
    serial_stream: false,
    audit: false,
    describe: effects::fingerprint,
};
#[cfg(any(test, feature = "md-bench"))]
const EXACT: ResourceTable = ResourceTable::exact::<2, MD_RESOURCES>(effects::fingerprint);

// Audit uses the exact schedule and the uncollapsed table declarations.
#[cfg(any(test, feature = "md-bench"))]
const BARE_AUDIT: ResourceTable = ResourceTable {
    global: true,
    audit: true,
    ..FAST
};

#[cfg(test)]
const _: () = assert!(FAST.closed(2) && EXACT.closed(2) && BARE_AUDIT.closed(2));

const MACHINE_FAST: ResourceTable = ResourceTable {
    touchers: &[7, 3, 3, 3, 3, 0],
    influencers: [6, 5, 3, 0, 0, 0, 0, 0],
    global: false,
    serial_stream: false,
    audit: false,
    describe: effects::fingerprint,
};
const MACHINE_EXACT: ResourceTable = ResourceTable::exact::<3, MD_RESOURCES>(effects::fingerprint);
const MACHINE_AUDIT: ResourceTable = ResourceTable {
    global: true,
    audit: true,
    ..MACHINE_FAST
};
const _: () = {
    let cpus = (1 << MAIN) | (1 << SOUND);
    let required = [
        (Resource::Main, cpus | (1 << chips::DMA)),
        (Resource::Sound, cpus),
        (Resource::Bridge, cpus),
        (Resource::Board, cpus),
        (Resource::Vdp, cpus),
    ];
    assert!(MACHINE_FAST.closed(3) && MACHINE_FAST.covers(&required));
    assert!(MACHINE_EXACT.closed(3) && MACHINE_EXACT.covers(&required));
    assert!(MACHINE_AUDIT.closed(3) && MACHINE_AUDIT.covers(&required));
};

pub(crate) const HOST_CAPACITY: u16 = board::HOST_CAPACITY;

pub(crate) fn route_requirements() -> Result<[u8; Resource::COUNT], StateError> {
    effects::requirements().map_err(|_| StateError::InvalidScalar)
}

/// Plain Mega Drive composition.
pub type Md = TowerOf<ConsoleSlot, NoExpansion>;

impl Shape for (ConsoleSlot, NoExpansion) {
    type Machine = MdMachine;

    fn console(machine: &MdMachine) -> &MdMachine {
        machine
    }

    fn table(kind: TableKind) -> &'static ResourceTable {
        match kind {
            TableKind::Fast => static_table!(MACHINE_FAST),
            TableKind::Exact => static_table!(MACHINE_EXACT),
            TableKind::Audit => static_table!(MACHINE_AUDIT),
        }
    }

    fn scalar_seed(machine: &Self::Machine) -> MdScalars {
        machine.seed()
    }

    fn enter<X: crate::Exec>(
        machine: &mut Self::Machine,
        exec: &mut Execution<'_, X>,
        from: u64,
        _target: Time,
    ) -> Result<(), (Time, crate::RunFault)> {
        machine.settle_guest_diagnostics(from);
        if exec.exact() && machine.video_hacks_at().used(HackId::SvpClockMultiplier) {
            exec.stop_device(
                from,
                VDP_FAULT_SOURCE,
                RenderError::DisabledHacks(
                    VideoHacks::STRICT.with(HackId::SvpClockMultiplier, true),
                ),
            );
            return Ok(());
        }
        if exec.exact() && machine.island.board.overclock.is_some() {
            exec.stop_device(from, VDP_FAULT_SOURCE, RenderError::CpuClockMultiplier);
            return Ok(());
        }
        machine.chips.console.observation = 0;
        if machine.island.board.pbc {
            scheduler::Runtime::<_, _, 3, true>::new_profile(
                &mut machine.island,
                &mut machine.chips,
                exec,
                from,
            )
            .run();
        } else {
            machine.island.run(&mut machine.chips, exec, from);
        }
        if let Some((at, error)) = machine.device_error() {
            exec.stop_device(at, VDP_FAULT_SOURCE, error);
        }
        Ok(())
    }
}

const fn rank(master: u8, reverse: bool) -> u8 {
    if reverse { u8::MAX - master } else { master }
}

/// Observation `application_order`. This is `rank`, not the reversed loop index.
#[must_use]
pub const fn application_rank(master: u8, reverse_priority: bool) -> u8 {
    rank(master, reverse_priority)
}

pub(crate) use machine::ShCartOpen;

/// Routing hooks for additional islands. No expansion is present in plain MD.
pub trait MdExt {
    #[doc(hidden)]
    fn post_crossing(&mut self, _req: top_bus::CycleReq) -> Option<top_bus::Access> {
        None
    }

    fn reset_pin(&mut self, _at: Time, _asserted: bool) {}
}

impl MdExt for () {}

/// The CPUs and board inputs, decode and arbitration for the Mega Drive domain.
pub struct MdIsland<const N: usize = 2> {
    main: M68000,
    sound: Z80,
    board: BoardState<N>,
    scheduling: scheduler::Scheduling<N>,
}

impl<const N: usize> MdIsland<N> {
    fn validate_profile(
        scalars: &board::IslandScalars<N>,
        config: &Board,
        pbc: bool,
    ) -> Result<(), StateError> {
        M68000::validate(&scalars.main, &MAIN_CONFIG)?;
        Z80::validate(
            &scalars.sound,
            &if pbc {
                pbc_sound_config()
            } else {
                SOUND_CONFIG
            },
        )?;
        scalars.board.validate(config)?;
        scalars.board.validate_profile(pbc)?;
        if pbc && !scalars.main.in_reset() {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    #[cfg(any(test, feature = "md-bench"))]
    fn power_on(
        board: Board,
        cartridge: Box<[u8]>,
        tmss_rom: Box<[u8]>,
        instance: NonZeroU64,
        receivers: &[Receiver; N],
    ) -> Result<Synced<Self>, StateError> {
        board.validate(&tmss_rom)?;
        // The extra master in this fixture is dormant and has no grant
        // path. The full machine validates its DMA route at power-on.
        effects::validate(None).map_err(|_| StateError::InvalidScalar)?;
        let mut identity = [0; 16];
        identity[..8].copy_from_slice(&xxh64(0, &cartridge).to_le_bytes());
        identity[8..].copy_from_slice(&board.fingerprint(&tmss_rom).to_le_bytes());
        let machine = Self {
            main: M68000::power_on(MAIN_CONFIG, initial_main(), 0),
            sound: Z80::power_on(SOUND_CONFIG, 0),
            board: BoardState::new(board, cartridge, tmss_rom, receivers),
            scheduling: scheduler::Scheduling::default(),
        };
        Synced::new(
            machine,
            instance,
            &MachineIdentity {
                fingerprint: identity,
                behaviour_epoch: 3,
                tables: 1,
                continuations: &continuation_identity(),
                host_event_capacity: board::HOST_CAPACITY,
            },
        )
    }

    fn run<E: scheduler::Devices<N>, X: crate::Exec>(
        &mut self,
        ext: &mut E,
        exec: &mut Execution<'_, X>,
        from: u64,
    ) {
        scheduler::Runtime::new(self, ext, exec, from).run();
    }
}

impl System<Md> {
    #[must_use]
    pub fn work_ram(&self) -> &[u8] {
        self.machine().island.board.work.bytes()
    }

    #[must_use]
    pub fn sound_ram(&self) -> &[u8] {
        self.machine().island.board.sound.bytes()
    }

    #[must_use]
    pub fn main_registers(&self) -> Registers {
        self.machine().island.main.registers()
    }

    #[cfg(feature = "m68000-fold-coverage")]
    #[must_use]
    pub fn main_folded_starts(&self) -> u64 {
        self.machine().island.main.folded_starts()
    }

    #[cfg(feature = "m68000-fold-coverage")]
    #[must_use]
    pub fn main_completion_coverage(&self) -> top_m68000::CompletionCoverage {
        self.machine().island.main.completion_coverage()
    }

    #[must_use]
    pub fn sound_registers(&self) -> top_z80::Registers {
        self.machine().island.sound.state().regs
    }

    /// Queued soft-reset assert edges in host-queue order (time-ordered,
    /// stable for equal times), mirroring the board host queue. Read-only:
    /// a session rebuilding its reset mirror after a load calls this.
    pub fn queued_reset_edges(&self) -> impl Iterator<Item = Time> + '_ {
        self.machine()
            .island
            .board
            .state
            .host
            .iter()
            .take_while(|event| event.at != u64::MAX)
            .filter(|event| event.input.is_none() && event.asserted)
            .map(|event| Time::md(event.at))
    }

    /// Queue the two edges of a soft reset together.
    ///
    /// # Errors
    /// Refuses a past or invalid time or a queue without room for both edges.
    pub fn submit_soft_reset(&mut self, at: Time) -> Result<(), SubmitError> {
        // MC68000UM §5.5: hold for 132 CPU clocks to cover a RESET instruction.
        const PULSE: u64 = 132 * M68000_TICKS as u64;
        let release = at.edge.checked_add(PULSE).ok_or(SubmitError::Invalid)?;
        if at.domain != DomainId::Md || release == u64::MAX {
            return Err(SubmitError::Invalid);
        }
        if at.edge < self.cut().edge {
            return Err(SubmitError::Past);
        }
        self.access(&OWNER_KEY).admit_with(
            |_| SubmitError::Invalid,
            |m| {
                let queue = &mut m.island.board.state;
                if queue.host[queue.host.len() - 2].at != u64::MAX {
                    return Err(SubmitError::Full);
                }
                queue.queue_reset(at.edge, true)?;
                queue.queue_reset(release, false)
            },
        )
    }

    /// Submits a front-panel reset pin change as a host event at `at`
    /// (ADR-0002 §3.6, ADR-0003 §10). Events at one instant apply in the
    /// order they were accepted.
    ///
    /// # Errors
    /// Refuses an event before the current cut, a time that is not an
    /// instant of this machine, and a full queue. Nothing changes then.
    pub fn submit_reset(&mut self, at: Time, asserted: bool) -> Result<(), SubmitError> {
        if at.domain != DomainId::Md {
            return Err(SubmitError::Invalid);
        }
        if at.edge < self.cut().edge {
            return Err(SubmitError::Past);
        }
        self.access(&OWNER_KEY).admit_with(
            |_| SubmitError::Invalid,
            |m| m.island.board.state.queue_reset(at.edge, asserted),
        )
    }
}

impl<const N: usize> Stateful for MdIsland<N> {
    type Scalars = board::IslandScalars<N>;
    type Config = Board;

    const CHUNK: [u8; 4] = *b"MD  ";
    const VERSION: u16 = 4;

    fn config(&self) -> &Board {
        &self.board.config
    }

    fn save_scalars(&self, out: &mut board::IslandScalars<N>) {
        self.main.save_scalars(&mut out.main);
        self.sound.save_scalars(&mut out.sound);
        out.board = self.board.state;
        out.board.settle_latches(
            [
                top_bus::Master::now(&self.main),
                top_bus::Master::now(&self.sound),
            ],
            [out.board.mode[0], out.board.mode[1]],
        );
    }

    fn load_scalars(&mut self, src: &board::IslandScalars<N>) {
        self.main.load_scalars(&src.main);
        self.sound.load_scalars(&src.sound);
        self.board.state = src.board;
        self.board.grant_classes = [None; N];
        self.scheduling = scheduler::Scheduling::default();
        self.board.schedule_dirty = u8::MAX >> (8 - N);
    }

    fn validate(scalars: &board::IslandScalars<N>, config: &Board) -> Result<(), StateError> {
        Self::validate_profile(scalars, config, false)
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        if !self.board.pbc {
            f(&self.board.work);
        }
        f(&self.board.sound);
        if let Some(overclock) = &self.board.overclock {
            f(overclock.block());
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        if !self.board.pbc {
            f(&mut self.board.work);
        }
        f(&mut self.board.sound);
        if let Some(overclock) = &mut self.board.overclock {
            f(overclock.block_mut());
        }
    }

    fn describe_instances<W: Put>(w: &mut W) {
        w.put(&[0; 4]);
        w.put(&Self::CHUNK);
        Self::VERSION.put(w);
        board::Scalars::<N>::describe(w);
        top_state::describe_instance::<M68000, _>([0, 0, 0, 1], w);
        top_state::describe_instance::<Z80, _>([0, 0, 0, 2], w);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &board::IslandScalars<N>, mut f: F) {
        f(
            [0; 4],
            Self::CHUNK,
            top_state::scalar_hash([0; 4], Self::CHUNK, &s.board),
        );
        let m = [0, 0, 0, 1];
        let z = [0, 0, 0, 2];
        f(
            m,
            M68000::CHUNK,
            top_state::scalar_hash(m, M68000::CHUNK, &s.main),
        );
        f(
            z,
            Z80::CHUNK,
            top_state::scalar_hash(z, Z80::CHUNK, &s.sound),
        );
    }
}

#[cfg(test)]
#[path = "../../tests/support/scheduler.rs"]
mod tests;

#[cfg(test)]
#[path = "../../tests/support/tmss.rs"]
mod tmss_tests;
