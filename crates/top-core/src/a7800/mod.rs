// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 system composition. Hardware specifications live in the device and board modules.
//!
//! # Physical units
//!
//! | Unit | Connects through | Code |
//! | --- | --- | --- |
//! | Console: Sally, MARIA, TIA, RIOT, RAM, BIOS, `INPTCTRL` | owns every connector below | `board`, `decode`, `slots`, `batch`, `video`, `audio` |
//! | Game cartridge: mapper, RAM and battery RAM | cartridge slot | `top-a7800`, `cart` |
//! | Cartridge POKEY | the cartridge that carries it | `sound` |
//! | High Score Cartridge | cartridge slot, passes a game cartridge through | `expansion` |
//! | XM expansion module: RAM, POKEY, YM2151 | cartridge slot, passes a game cartridge through | `expansion` |
//! | Joysticks, `ProLine` pads and the Atari 2600 devices | the two controller jacks | `ports` |
//! | XG-1 light gun | a controller jack | `gun` |
//! | `SaveKey` or `AtariVox` EEPROM | the right controller jack | `eeprom` |
//!
//! `mod`, `slots` and `state` hold the composition: execution, scheduling and
//! savestates. `debug`, `guest`, `mutation` and `session` are observers and
//! host access, not hardware.

mod board;
mod cart;
mod expansion;
mod guest;
mod gun;
mod io;
mod sound;

/// Reference domain for the Atari 7800 composition in both operating modes.
pub const REFERENCE_DOMAIN: top_time::DomainId = top_time::A7800Timebase::REFERENCE_DOMAIN;
/// Native MARIA raster source. The compatibility raster retains the TIA tag.
pub const MARIA_SOURCE: top_bus::av::SourceId = top_bus::av::SourceId::Maria;

mod audio;
mod debug;
mod decode;
mod eeprom;
mod mutation;
mod ports;
mod session;
mod slots;
mod state;
mod video;

#[cfg(test)]
mod io_tests;
#[cfg(test)]
mod tests;

use alloc::boxed::Box;
use core::{fmt, num::NonZeroU64, ops::ControlFlow};

use top_6502::{Cpu, Direction, Registers, Sally};
use top_bus::{Apply, Class, CycleStatus, Observer, SourceId, av::FrameSink};
use top_maria::Maria;
use top_state::{MachineIdentity, MemBlock, MemClass, MemId, StateError, Synced, file::PowerOn};
use top_time::{A7800Timebase, Time};

use crate::{
    Resource, System,
    exec::{Composition, Exec, Execution, ResourceTable, RunFault, TableKind},
};
use board::{Bios, Bus};
use decode::Decode;
use state::Parameters;

pub use cart::{CartridgeInspect, cartridge_battery_key};
pub use debug::{
    DebugHit, DebugMatch, DebugObserver, DebugPhase, DebugRun, DebugWorkspace, InputPins,
};
pub use decode::{MemoryLocation, Target as BoardTarget};
pub use eeprom::EEPROM_LEN;
pub use expansion::HscMedia;
pub use guest::{GuestBoardEvent, GuestRam, GuestStrobe};
pub use mutation::{
    A7800Memory, A7800MemoryChange, A7800MemoryWrite, A7800MutationError, A7800RegisterChange,
    DebugRegister,
};
pub use ports::Input;
pub use slots::{BoardEvent, CpuWait, DmaTarget};
pub use state::{A7800FileTools, a7800_file_layouts};
pub use top_6502::{
    AccessKind as SallyAccessKind, Direction as SallyDirection, Proposal as SallyProposal,
    Registers as SallyRegisters,
};
pub use top_a7800::BusMaster;
pub use top_bus::a7800::MemoryRegion;
pub use top_cart::a7800::BoardConfig;
pub use top_maria::{
    ACTIVE_DOT as MARIA_ACTIVE_DOT, Beam as MariaBeam, Cutoff as MariaCutoff,
    DMA_DOT as MARIA_DMA_DOT, DmaAccess as MariaDmaAccess, DmaPass as MariaDmaPass,
    FetchKind as MariaFetchKind, LINE_CELLS as MARIA_LINE_CELLS, Zone as MariaZone, byte_cells,
    palette_index,
};
pub use top_pokey::DebugView as PokeyDebugView;
pub use top_tia::SoundView as TiaSoundView;
pub use top_time::A7800TimingProfile;
pub use video::{FrameBoundary, FrameEnd};

pub const MACHINE_TAG: [u8; 4] = *b"A780";
pub const BEHAVIOUR_EPOCH: u32 = 5;
pub const TIE_REVISION: u16 = 2;
pub const POSITIONAL_REVISION: u16 = 9;
pub const FRAME_CUT_REVISION: u16 = 3;

const POLICY: &[u8] =
    b"A780/cart-v1/tie-v2/inptctrl-v1/pokey-phi2-v1/pcm-v2/frame-cut-v3/optical-v2/io-v2/compat-v1";
const SRAM_LEN: usize = 4096;

static TABLE: ResourceTable =
    ResourceTable::exact::<2, { Resource::Global as usize + 1 }>(|seed| {
        top_state::xxh64(seed, POLICY)
    });
static AUDIT: ResourceTable = ResourceTable {
    audit: true,
    ..TABLE
};

/// Cold media for the High Score Cartridge and controller EEPROM.
#[derive(Clone, Copy, Default)]
pub struct SaveMedia<'a> {
    pub hsc: HscMedia<'a>,
    pub eeprom: Option<&'a [u8]>,
}

pub enum A7800 {}

/// Cold board configuration. Cartridge hardware and region come from the
/// resolved, header-stripped media configuration.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub cartridge: BoardConfig,
    pub seed: u64,
    pub left_difficulty_a: bool,
    pub right_difficulty_a: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            cartridge: BoardConfig::default(),
            seed: PowerOn::default().seed,
            left_difficulty_a: false,
            right_difficulty_a: false,
        }
    }
}

impl Config {
    const fn timing(self) -> A7800TimingProfile {
        match self.cartridge.region {
            top_cart::a7800::Region::Ntsc => A7800TimingProfile::Ntsc,
            top_cart::a7800::Region::Pal => A7800TimingProfile::Pal,
        }
    }

    fn power(self) -> PowerOn {
        PowerOn {
            seed: self.seed,
            ..PowerOn::default()
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BiosRole {
    Ntsc,
    Pal,
}

impl BiosRole {
    const fn for_region(region: A7800TimingProfile) -> Self {
        match region {
            A7800TimingProfile::Ntsc => Self::Ntsc,
            A7800TimingProfile::Pal => Self::Pal,
        }
    }

    /// The firmware catalogue role.
    #[must_use]
    pub const fn slot(self) -> &'static str {
        match self {
            Self::Ntsc => "a7800-ntsc-bios",
            Self::Pal => "a7800-pal-bios",
        }
    }

    const fn len(self) -> usize {
        match self {
            Self::Ntsc => 4096,
            Self::Pal => 16384,
        }
    }

    const fn sha1(self) -> [u8; 20] {
        match self {
            Self::Ntsc => [
                0xd9, 0xd1, 0x34, 0xbb, 0x6b, 0x36, 0x90, 0x7c, 0x61, 0x5a, 0x59, 0x4c, 0xc7, 0x68,
                0x8f, 0x7b, 0xfc, 0xef, 0x5b, 0x43,
            ],
            Self::Pal => [
                0x5a, 0x14, 0x01, 0x36, 0xa1, 0x6d, 0x1d, 0x83, 0xe4, 0xff, 0x32, 0xa1, 0x94, 0x09,
                0xca, 0x37, 0x6a, 0x8d, 0xf8, 0x74,
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerOnError {
    BiosMissing(BiosRole),
    BiosWrong(BiosRole),
    BiosAmbiguous(BiosRole),
    UnsupportedScheme(BoardConfig),
    CartConfiguration(top_cart::a7800::Malformed),
    CompatibilityCart(top_cart::A2600MapperError),
    BatterySize {
        expected: Option<usize>,
        actual: usize,
    },
    EepromSize {
        expected: Option<usize>,
        actual: usize,
    },
    UnsupportedController {
        port: u8,
        controller: top_cart::a7800::Controller,
    },
    HscRomMissing,
    HscRomWrong,
    HscRomAmbiguous,
    HscSramSize(usize),
    State(StateError),
}

impl fmt::Display for PowerOnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BiosMissing(role) => write!(f, "BIOS missing: requires {}", role.slot()),
            Self::BiosWrong(role) => write!(
                f,
                "no candidate matches the {} length and SHA-1",
                role.slot()
            ),
            Self::BiosAmbiguous(role) => write!(f, "multiple candidates match {}", role.slot()),
            Self::UnsupportedScheme(config) => {
                write!(f, "unsupported Atari 7800 cartridge scheme: {config:?}")
            }
            Self::CartConfiguration(error) => {
                write!(f, "invalid Atari 7800 cartridge configuration: {error:?}")
            }
            Self::CompatibilityCart(error) => error.fmt(f),
            Self::BatterySize { expected, actual } => write!(
                f,
                "cartridge battery image has {actual} bytes, expected {expected:?}"
            ),
            Self::EepromSize { expected, actual } => write!(
                f,
                "controller EEPROM image has {actual} bytes, expected {expected:?}"
            ),
            Self::UnsupportedController { port, controller } => write!(
                f,
                "unsupported Atari 7800 controller on port {port}: {controller:?}"
            ),
            Self::HscRomMissing => f.write_str("HSC firmware missing: requires a7800-hsc-rom"),
            Self::HscRomWrong => {
                f.write_str("no candidate matches the a7800-hsc-rom length and SHA-1")
            }
            Self::HscRomAmbiguous => f.write_str("multiple candidates match a7800-hsc-rom"),
            Self::HscSramSize(actual) => {
                write!(f, "HSC SRAM image has {actual} bytes, expected 2048")
            }
            Self::State(error) => write!(f, "Atari 7800 state setup failed: {error:?}"),
        }
    }
}

impl core::error::Error for PowerOnError {}

/// Atari 7800 stop reason returned by the board AV entry point.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stop {
    Atari2600Mode,
    TiaVideo,
    TimeExhausted,
    /// An observer stopped after consuming one ordered read at the grant edge.
    MariaDmaRead,
}

impl Stop {
    const fn evidence(self) -> &'static str {
        match self {
            Self::Atari2600Mode => "Atari 7800 locked into Atari 2600 mode",
            Self::TiaVideo => "Atari 7800 selected TIA video",
            Self::TimeExhausted => "Atari 7800 reference time exhausted",
            Self::MariaDmaRead => "Atari 7800 stopped between MARIA DMA reads",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RunError {
    InvalidTarget,
    State(StateError),
    Stopped { cut: Time, reason: Stop },
}

pub struct Machine {
    parameters: Parameters,
    cpu: Cpu<Sally>,
    bus: Bus,
    maria: Maria,
    line_ram: MemBlock,
    board: slots::BoardState,
    mixer: audio::Mixer,
}

impl Composition for A7800 {
    type Machine = Machine;
    const REFERENCE_DOMAIN: top_time::DomainId = REFERENCE_DOMAIN;

    fn table(kind: TableKind) -> &'static ResourceTable {
        match kind {
            TableKind::Fast | TableKind::Exact => &TABLE,
            TableKind::Audit => &AUDIT,
        }
    }

    fn reference_bounds(machine: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        let clock = machine.parameters.timebase;
        clock.reference_bounds(clock.profile(), from, target)
    }

    fn device_can_stop(_: &Machine) -> bool {
        true
    }

    fn scalar_seed(machine: &Machine) -> state::Scalars {
        machine.scalars()
    }

    fn run<X: Exec>(machine: &mut Machine, exec: &mut Execution<'_, X>, from: u64) {
        let _ = Self::run_interval(machine, exec, from, Time::a7800(exec.target));
    }

    fn run_interval<X: Exec>(
        machine: &mut Machine,
        exec: &mut Execution<'_, X>,
        from: u64,
        _: Time,
    ) -> Result<(), (Time, RunFault)> {
        let limit = exec.stop_at;
        let mut trace = |event, _: Option<&Machine>| {
            if let BoardEvent::CpuStrobe {
                at,
                proposal,
                data,
                target,
                ..
            } = event
            {
                let (class, written) = match proposal.direction {
                    Direction::Read => (Class::Sample, 0),
                    Direction::Write(data) => (Class::Change, u32::from(data)),
                };
                exec.apply(
                    target,
                    &Apply {
                        source: SourceId::Master(0),
                        class,
                        at: Time::a7800(at),
                        order: 0,
                        addr: u32::from(proposal.pin_address),
                        written,
                        sampled: u32::from(data),
                        status: CycleStatus::Ok,
                    },
                );
            }
            slots::TraceControl::Continue
        };
        let observe = X::OBSERVED && <X::Obs as Observer>::BUS_STREAMS;
        machine
            .advance(
                from,
                None,
                slots::Trace {
                    target: limit,
                    callback: observe.then_some(&mut trace),
                    guest: false,
                },
            )
            .map(|_| ())
            .map_err(|(at, stop)| (Time::a7800(at), RunFault::UnknownHardware(stop.evidence())))
    }
}

impl System<A7800> {
    /// Resolve a stock BIOS by role, length and catalogue SHA-1, and power on
    /// with a stripped payload and the resolved cartridge configuration.
    /// An empty flat payload denotes an empty slot.
    ///
    /// # Errors
    /// Refuses invalid BIOS media, cartridge configurations and state geometry.
    pub fn a7800_power_on(
        config: Config,
        payload: &[u8],
        bios_candidates: &[&[u8]],
        instance: NonZeroU64,
    ) -> Result<Self, PowerOnError> {
        Self::a7800_power_on_with_battery(config, payload, bios_candidates, instance, None)
    }

    /// Power on with an optional host image for guest-visible battery RAM.
    /// A missing image starts erased.
    ///
    /// # Errors
    /// Refuses invalid BIOS media, cartridge configurations, battery image
    /// geometry and state geometry.
    pub fn a7800_power_on_with_battery(
        config: Config,
        payload: &[u8],
        bios_candidates: &[&[u8]],
        instance: NonZeroU64,
        battery: Option<&[u8]>,
    ) -> Result<Self, PowerOnError> {
        Self::power_on(
            config,
            payload,
            Bios::resolve(config.timing(), bios_candidates)?,
            instance,
            battery,
        )
    }

    fn power_on(
        config: Config,
        payload: &[u8],
        bios: Bios,
        instance: NonZeroU64,
        battery: Option<&[u8]>,
    ) -> Result<Self, PowerOnError> {
        Self::power_on_expanded(
            config,
            payload,
            bios,
            instance,
            battery,
            SaveMedia::default(),
        )
    }

    /// Power on with firmware and working High Score SRAM for HSC or XM.
    ///
    /// # Errors
    /// Refuses invalid or missing firmware, invalid cartridge and save geometry,
    /// and invalid state geometry.
    pub fn a7800_power_on_with_hsc(
        config: Config,
        payload: &[u8],
        bios_candidates: &[&[u8]],
        instance: NonZeroU64,
        battery: Option<&[u8]>,
        hsc: HscMedia<'_>,
    ) -> Result<Self, PowerOnError> {
        Self::a7800_power_on_with_saves(
            config,
            payload,
            bios_candidates,
            instance,
            battery,
            SaveMedia { hsc, eeprom: None },
        )
    }

    /// Power on with independently supplied HSC and controller save images.
    ///
    /// # Errors
    /// Refuses unsupported hardware, invalid firmware or invalid save geometry.
    pub fn a7800_power_on_with_saves(
        config: Config,
        payload: &[u8],
        bios_candidates: &[&[u8]],
        instance: NonZeroU64,
        battery: Option<&[u8]>,
        media: SaveMedia<'_>,
    ) -> Result<Self, PowerOnError> {
        Self::power_on_expanded(
            config,
            payload,
            Bios::resolve(config.timing(), bios_candidates)?,
            instance,
            battery,
            media,
        )
    }

    /// Connect an Atari 2600 cartridge to a stock Atari 7800 and run its BIOS.
    ///
    /// # Errors
    /// Refuses unqualified firmware, unsupported cartridge schemes and invalid
    /// controller or cartridge media.
    pub fn a7800_power_on_2600_cart(
        config: Config,
        scheme: top_cart::A2600Scheme,
        payload: &[u8],
        bios_candidates: &[&[u8]],
        instance: NonZeroU64,
        eeprom: Option<&[u8]>,
    ) -> Result<Self, PowerOnError> {
        let BoardConfig {
            region,
            controllers,
            ..
        } = config.cartridge;
        if config.cartridge
            != (BoardConfig {
                region,
                controllers,
                ..BoardConfig::default()
            })
        {
            return Err(PowerOnError::UnsupportedScheme(config.cartridge));
        }
        Self::assemble(
            config,
            payload,
            Bios::resolve(config.timing(), bios_candidates)?,
            instance,
            None,
            None,
            eeprom,
            Some(scheme),
        )
    }

    fn power_on_expanded(
        config: Config,
        payload: &[u8],
        bios: Bios,
        instance: NonZeroU64,
        battery: Option<&[u8]>,
        media: SaveMedia<'_>,
    ) -> Result<Self, PowerOnError> {
        use top_cart::a7800::Expansion;

        let hsc = match config.cartridge.expansion {
            Expansion::None => None,
            Expansion::HighScore => Some(expansion::HighScore::new(media.hsc, true)?),
            Expansion::Xm => Some(expansion::HighScore::new(media.hsc, false)?),
        };
        Self::assemble(
            config,
            payload,
            bios,
            instance,
            battery,
            hsc,
            media.eeprom,
            None,
        )
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)] // Immutable launch media for both slot types.
    fn assemble(
        config: Config,
        payload: &[u8],
        bios: Bios,
        instance: NonZeroU64,
        battery: Option<&[u8]>,
        hsc: Option<expansion::HighScore>,
        initial_eeprom: Option<&[u8]>,
        scheme_2600: Option<top_cart::A2600Scheme>,
    ) -> Result<Self, PowerOnError> {
        let power = config.power();
        let slot_payload = if scheme_2600.is_some() {
            &[][..]
        } else {
            payload
        };
        let cart = cart::Slot::new(config.cartridge, slot_payload, power, battery)?;
        let compat_cart = scheme_2600
            .map(|scheme| cart::compatibility_cart(scheme, payload, power))
            .transpose()?;
        let geometry = compat_cart.as_ref().map(|cart| top_a2600::cart::Geometry {
            banks: cart.bank_count(),
            ram_banks: cart.ram_bank_count(),
        });
        let controllers = config.cartridge.controllers;
        ports::validate_controllers(controllers)?;
        let fitted = controllers[1] == top_cart::a7800::Controller::AtariVox;
        let image = eeprom::image(fitted, initial_eeprom)?;
        let parameters = Parameters::new(
            config,
            &bios,
            payload,
            cart.battery(),
            hsc.as_ref(),
            image.as_ref().map(MemBlock::bytes),
            scheme_2600.zip(geometry),
        );
        let identity = MachineIdentity {
            fingerprint: parameters.fingerprint(),
            behaviour_epoch: BEHAVIOUR_EPOCH,
            tables: TABLE.fingerprint(),
            continuations: &[],
            host_event_capacity: u16::try_from(ports::HOST_SLOTS).unwrap_or_default(),
        };
        let byte = |field, offset| power.byte(state::CPU_PATH, 2, field, offset);
        let mut cpu = Cpu::<Sally>::new(Registers {
            pc: u16::from_be_bytes([byte(1, 0), byte(1, 1)]),
            a: byte(2, 0),
            x: byte(3, 0),
            y: byte(4, 0),
            s: byte(5, 0),
            p: byte(6, 0),
        });
        cpu.reset(true);
        cpu.reset(false);
        let mut maria = Maria::new(board::maria_region(config.timing()));
        maria.set_board_enabled(false);
        let mut ram = MemBlock::new(
            MemId {
                path: state::BOARD_PATH,
                key: 1,
            },
            MemClass::Volatile,
            SRAM_LEN,
        );
        let bytes: [u8; SRAM_LEN] =
            core::array::from_fn(|i| power.byte(state::BOARD_PATH, 1, 1, i as u64));
        assert!(ram.write(0, &bytes));
        let riot = top_riot::Riot::power_on(state::RIOT_PATH, power);
        let serial = if fitted {
            eeprom::Serial::attached(riot.port_a_outputs())
        } else {
            eeprom::Serial::COLD
        };
        let mut bus = Bus {
            control: decode::Control::default(),
            residue: 0,
            ram,
            riot,
            serial,
            eeprom: image,
            tia: board::Tia::COLD,
            ports: ports::Ports::cold(
                config.cartridge.controllers,
                config.left_difficulty_a,
                config.right_difficulty_a,
            ),
            standard: match config.timing() {
                A7800TimingProfile::Ntsc => top_bus::av::VideoStandard::Ntsc,
                A7800TimingProfile::Pal => top_bus::av::VideoStandard::Pal,
            },
            cart,
            compat_cart,
            hsc,
            xm: (config.cartridge.expansion == top_cart::a7800::Expansion::Xm)
                .then(|| Box::new(expansion::Xm::new())),
            sound: sound::ConnectorSound::new(config.cartridge, payload.len()),
            bios,
            #[cfg(test)]
            test_pokey: None,
        };
        bus.publish_jacks(0);
        bus.publish_triggers();
        let machine = Machine {
            parameters,
            cpu,
            bus,
            maria,
            line_ram: MemBlock::new(
                state::LINE_RAM,
                MemClass::Volatile,
                2 * top_maria::LINE_CELLS,
            ),
            board: slots::BoardState::default(),
            mixer: audio::Mixer::default(),
        };
        let mut synced = Synced::new(machine, instance, &identity).map_err(PowerOnError::State)?;
        synced.set_cut(Time::a7800(0));
        Ok(Self::new(synced))
    }

    #[must_use]
    pub const fn a7800_timebase(&self) -> A7800Timebase {
        self.machine.sys.parameters.timebase
    }

    #[must_use]
    pub const fn a7800_inptctrl(&self) -> u8 {
        self.machine.sys.bus.control.bits
    }

    #[must_use]
    pub fn a7800_registers(&self) -> Registers {
        self.machine.sys.cpu.registers()
    }

    #[must_use]
    pub const fn a7800_maria(&self) -> &Maria {
        &self.machine.sys.maria
    }

    /// Grant timestamp of the active MARIA pass, including its charged hold.
    #[must_use]
    pub fn a7800_dma_grant(&self) -> Option<Time> {
        self.machine.sys.board.dma_grant.map(Time::a7800)
    }

    /// Current denied CPU slot, which can extend past a logical pin release.
    #[must_use]
    pub fn a7800_cpu_wait(&self) -> Option<(CpuWait, Time)> {
        let slot = self.machine.sys.board.slot?;
        Some((slot.wait?, Time::a7800(slot.end)))
    }

    /// Inspect cartridge wiring and mapping without issuing a bus strobe.
    #[must_use]
    pub fn a7800_cartridge(&self) -> &dyn CartridgeInspect {
        &self.machine.sys.bus
    }

    /// Battery RAM working bytes at the current cut. The session writer
    /// consumes these only at confirmed, retained frame ends.
    #[must_use]
    pub fn a7800_hsc_sram(&self) -> Option<&[u8]> {
        self.machine
            .sys
            .bus
            .hsc
            .as_ref()
            .map(|hsc| hsc.sram.bytes())
    }

    #[must_use]
    pub fn a7800_cartridge_battery(&self) -> Option<&[u8]> {
        self.machine.sys.bus.cart.battery()
    }

    /// Guest-visible right-jack EEPROM working bytes at the current cut.
    #[must_use]
    pub fn a7800_eeprom(&self) -> Option<&[u8]> {
        self.machine.sys.bus.eeprom.as_ref().map(MemBlock::bytes)
    }

    /// Inspect the current selected target without strobing it or changing residue.
    #[must_use]
    pub fn a7800_peek(&self, master: BusMaster, address: u16) -> u8 {
        let machine = &self.machine.sys;
        machine.peek(
            Decode::new(machine.bus.control, address, master, true),
            address,
            master,
            self.cut().edge,
        )
    }

    #[must_use]
    pub const fn a7800_boundary(&self) -> Option<FrameBoundary> {
        self.machine.sys.board.boundary
    }

    /// Next fixed boundary or the latest possible detected TIA boundary.
    #[must_use]
    pub fn a7800_next_frame_cut(&self) -> Option<Time> {
        let m = &self.machine.sys;
        let cut = Time::a7800(m.next_frame(self.cut().edge));
        A7800Timebase::is_live(cut).then_some(cut)
    }

    /// Advance without capture, returning a typed Atari 7800 stop.
    ///
    /// # Errors
    /// Refuses invalid target times or provisional state, and returns a
    /// typed stop on time exhaustion.
    pub fn a7800_run_until(&mut self, target: Time) -> Result<Time, RunError> {
        self.run_board(
            None,
            slots::Trace {
                target: self.live_target(target)?,
                callback: None,
                guest: false,
            },
        )
    }

    /// Advance the board and stream native MARIA and TIA spans and indexed PCM.
    ///
    /// # Errors
    /// Refuses invalid target times or provisional state, and returns a
    /// typed stop at the current cut on time exhaustion.
    pub fn a7800_run_until_av(
        &mut self,
        target: Time,
        output: &mut dyn FrameSink,
    ) -> Result<Time, RunError> {
        self.run_board(
            Some(output),
            slots::Trace {
                target: self.live_target(target)?,
                callback: None,
                guest: false,
            },
        )
    }

    /// Stream ordered board events with optional native video and PCM.
    ///
    /// A break returned on a DMA read leaves an in-grant debugger cut with
    /// that read consumed. Later ordinals resume before time advances.
    /// Breaks on other events have no effect. Exact target cuts are exclusive.
    ///
    /// # Errors
    /// Returns typed board stops, including `MariaDmaRead`, or refuses
    /// invalid target times or provisional state.
    pub fn a7800_run_observed(
        &mut self,
        target: Time,
        output: Option<&mut dyn FrameSink>,
        observe: &mut dyn FnMut(BoardEvent) -> ControlFlow<()>,
    ) -> Result<Time, RunError> {
        self.a7800_run_observed_with_guest(target, output, false, observe)
    }

    /// Stream board events with optional guest diagnostic evidence.
    ///
    /// # Errors
    /// Returns the same typed stops and validation errors as
    /// [`Self::a7800_run_observed`].
    pub fn a7800_run_observed_with_guest(
        &mut self,
        target: Time,
        output: Option<&mut dyn FrameSink>,
        guest: bool,
        observe: &mut dyn FnMut(BoardEvent) -> ControlFlow<()>,
    ) -> Result<Time, RunError> {
        let target = self.live_target(target)?;
        let mut callback = |event, _: Option<&Machine>| match observe(event) {
            ControlFlow::Continue(()) => slots::TraceControl::Continue,
            ControlFlow::Break(()) => slots::TraceControl::BreakDma,
        };
        self.run_board(
            output,
            slots::Trace {
                target,
                callback: Some(&mut callback),
                guest,
            },
        )
    }

    fn live_target(&self, target: Time) -> Result<u64, RunError> {
        A7800::reference_bounds(&self.machine.sys, self.cut(), target)
            .ok_or(RunError::InvalidTarget)?;
        self.machine.canonical().map_err(RunError::State)?;
        Ok(target.edge)
    }

    fn run_board(
        &mut self,
        output: Option<&mut dyn FrameSink>,
        trace: slots::Trace<'_>,
    ) -> Result<Time, RunError> {
        let from = self.cut();
        self.machine.begin_provisional();
        let m = &mut self.machine.sys;
        let (cut, stop) = match m.advance(from.edge, output, trace) {
            Ok(edge) => (Time::a7800(edge), None),
            Err((edge, reason)) => (Time::a7800(edge), Some(reason)),
        };
        self.machine.set_cut(cut);
        stop.map_or(Ok(cut), |reason| Err(RunError::Stopped { cut, reason }))
    }
}
