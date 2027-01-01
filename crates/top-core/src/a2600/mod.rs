// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 (VCS) board. The 6507, 6532 and TIA share a 13-bit bus.
//!
//! # Physical units
//!
//! | Physical unit | Implementation | Needs kernel |
//! | --- | --- | --- |
//! | VCS console board (NTSC, PAL, SECAM), console switches and video/audio output | `a2600` (`Machine`), `a2600::audio`; chips in `top-6502`, `top-riot`, `top-tia` | Yes for assembly and output scheduling; no for chips |
//! | Cartridge edge connector | `a2600` (bus decode and wiring), `top_a2600::cart` (cartridge bus interface) | Yes for board wiring; no for cartridge interface |
//! | ROM, banked, RAM and multicart boards | `top_a2600::cart::tier1` and `tier1::tier2` | No |
//! | DPC cartridge board | `top_a2600::cart::tier1::dpc` | No |
//! | Harmony and Melody (DPC+, CDF, CDFJ, CDFJ+) | `top_a2600::cart::tier1::arm`, `top-arm` | No |
//! | ELF cartridge board | `top_a2600::cart::tier1::elfboard`, `cart::elf`, `top-cortexm` | No |
//! | Supercharger, cassette player and tape input | `top_a2600::cart::tier1::supercharger`, `cart::tape`; `a2600::fastload` for console-side fast load | No for cartridge and tape; yes for console fast load |
//! | Left and right DE-9 jacks and console switch pins | `top_a2600::io` (`Jack`, RC circuits and switch-pin helper), `a2600` (`Ports`, RIOT/TIA wiring) | No for jack and pin models; yes for board wiring |
//! | Joystick, paddles, driving controller, keypad, Booster Grip, Mega Drive pad, `Joy2B+`, Trak-Ball, Atari mouse, Amiga mouse, `MindLink` | `top_a2600::io` (controller variants and pin models) | No |
//! | XG-1 light gun | `top_a2600::gun` (trigger and optical model); `a2600` (`Ports`, the beam it sees) | No for the gun; yes for the beam wiring |
//! | `CompuMate` keyboard and its two plugs | `top_a2600::io` (paired jack pin model) | No |
//! | `SaveKey` and `AtariVox` | `top_a2600::eeprom` (24LC256); `a2600` (right-jack wiring) | No for EEPROM; yes for board wiring |
//!
//! # Register map
//!
//! - A12 high: cartridge window, read data only.
//! - A12 low and A7 low: TIA, A3–A0 on reads and A5–A0 on writes.
//! - A12 low and A7 high: RIOT, A9 selecting RAM or registers.
//!
//! # Behaviour and quirks
//!
//! 1. The local Md domain uses 45 ticks per colour clock and 135 per 6507
//!    cycle. RIOT updates before the bus strobe at g+134. A TIA write
//!    takes effect from g+135, before arbitration. \[1]
//! 2. At the strobe every granted cycle goes through the cartridge address
//!    and data phases, including discarded transfers and A12-low accesses.
//!    Held reads produce no transfer. \[1]
//! 3. Count wraps under the outgoing VSYNC level and qualify the next fall
//!    at the preceding strobe. The new CC and CPU completion remain pending
//!    at the field cut. \[1]
//! 4. Before the first reset transfer, the undefined data-bus residue comes
//!    from the configured ADR-0003 power-on seed (board path, scalar 1). The
//!    6507 reset receives this residue on any undriven pins. See [U-1404]
//!    for reset bus activity and [U-1414] for TIA read pin drive.
//! 5. Host pin changes precede guest bus effects at the same tick. Game
//!    Reset and Select affect only SWCHB. Power drains the current 6507
//!    cycle and restarts the board on a CPU boundary in the same Md epoch.
//!    The physical switch levels and committed EEPROM bytes survive power.
//!
//! 6. TIA audio advances with the picture on the same colour clocks. Its
//!    closures update a mixer that emits the canonical 48 kHz PCM (mono on
//!    both lanes). A run emits the frames whose grid edge lies strictly
//!    before its cut, and a frame whose edge is the cut waits for the next
//!    run. Chip phase, held level, grid index and partial area are state
//!    (`A26S`). The frames are not. See the TIA spec §10. \[1]
//!
//! # Known unknowns
//!
//! See the TIA, RIOT, 6507 and cartridge specifications for hardware unknowns.
//!
//! [U-1404]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1404-nmos-reset-bus.md
//! [U-1414]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1414-tia-bus.md
//!
//! # References
//!
//! 1. ADR-0020, Composition and clocks, One bus cycle and its ties, and
//!    Amendment to ADR-0005 §2.1, docs/adr/0020-atari-2600-family.md:29–210.

mod audio;
pub use audio::AudioView;
pub mod cart;
mod eeprom;
#[cfg(test)]
mod elf_tests;
mod ext;
pub use ext::{A2600DebugExt, A2600Ext, A2600StateExt};
mod fastload;
#[cfg(test)]
mod fastload_tests;
#[cfg(test)]
mod input_tests;
use top_a2600::{gun::Gun, io};
mod mutation;
// The backing-space numbers live in `top-a2600`, beside the mappers that report them.
pub use mutation::{
    A2600Memory, A2600MemoryChange, A2600MemoryWrite, A2600MutationError, A2600RegisterChange,
    DebugPokeError, DebugRegister, RAM_LEN,
};
pub use top_a2600::{BACKING_CART_RAM, BACKING_RIOT_RAM, BACKING_ROM};
/// The extension traits of `System<A2600>`, for a glob import.
pub mod prelude {
    pub use super::{A2600DebugExt, A2600Ext, A2600StateExt};
}
mod state;
#[cfg(test)]
mod supercharger_tests;
#[cfg(test)]
mod tests;

use alloc::{boxed::Box, vec::Vec};
use core::{convert::Infallible, num::NonZeroU64};

use sha2::{Digest, Sha256};
pub use top_6502::Registers;
use top_6502::{AccessKind, Cpu, Direction, Lines, M6507, Proposal, Timing};
use top_bus::{CycleBacking, CycleFact, CycleRole, Observer, Size};
use top_state::{
    Form, MachineIdentity, Pod, Scratch, Slot, StateError, Stateful, Synced,
    file::{self, Directory, Error, LoadReport, MediaPolicy, PowerOn},
};
use top_time::DomainId;

use crate::{
    Composition, CycleKind, CycleStatus, Event, Exec, Execution, Inspect, MachineOwner, Play,
    ProbeEvent, Reservation, Resource, ResourceTable, Rewind, RuleMatch, RunFault, RunOutcome,
    StopRequest, StopSite, SubmitError, System, TableKind, Time,
    run::{Pass, StopPlan, StopWorkspace, run_stoppable, site_order},
};
use cart::{Cartridge, ElfOptions, Mapper, MapperError};
use top_bus::av::{
    Aperture, AudioSink, AvSink, Field, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity,
    PixelCode, SourceId, Span, ViewId,
};
pub use top_tia::{HBLANK, Revision, TAG_PRIORITY, TAG_SCORE, TAG_SOURCES, VBLANK};
use top_tia::{Tia, TimingShell};

pub use cart::Scheme;
pub use cart::tape::{Load, Tape, TapeError, TapeKey, TapeMedia, TapeStatus, WavError};
pub use eeprom::EEPROM_LEN;
use io::InputKind;
use io::{A2600InputChange, Jack};
pub use io::{ConsoleSwitch, Controller, Input};
pub use state::A2600FileTools;
use state::with_identity;
pub use top_bus::av::{Retain, VideoStandard};
pub use top_riot::RegistersView as RiotRegisters;
use top_tia::TriggerInputs;
pub use top_tia::{
    BallView, ChannelView, MissileView, ObjectView, PlayerView, QueuedWrite, SoundView, TiaView,
};
pub use top_tia::{FieldBoundary, FieldEnd};

/// The RIOT at the current cut: its registers, what the 6507 reads from its
/// ports, and the pins around them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RiotView {
    pub registers: RiotRegisters,
    /// SWCHA as a read returns it: the controller lines on the pins the
    /// program leaves as inputs, and the output latch on the others.
    pub swcha: u8,
    /// SWCHB as a read returns it: the console switches on the pins the
    /// program leaves as inputs, and the output latch on the others.
    pub swchb: u8,
    /// The levels the controllers present on port A.
    pub controller_pins: u8,
    /// The console switch levels on port B, as `a2600_switch_pins` gives them.
    pub switch_pins: u8,
}

pub use top_a2600::{COLOUR_TICKS, LINE_TICKS};
pub const CPU_TICKS: u64 = 3 * COLOUR_TICKS;
/// Colour clocks in a line.
pub const LINE_CLOCKS: u16 = top_tia::LINE_CLOCKS;
pub const MAX_FIELD_TICKS: u64 = top_tia::FIELD_WRAP_LIMIT as u64 * LINE_TICKS;

const HOST_SLOTS: u16 = 32;
const MAX_CUT: u64 = u64::MAX - u64::MAX % CPU_TICKS;
const CPU_PATH: [u8; 4] = [1, 0, 0, 0];
const TIA_PATH: [u8; 4] = [2, 0, 0, 0];
const RIOT_PATH: [u8; 4] = [3, 0, 0, 0];
const CART_PATH: [u8; 4] = [4, 0, 0, 0];

const EXACT: ResourceTable = ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
    top_state::xxh64(seed, b"A2600/6507/TIA/6532 phase and field v1")
});
static TABLE: ResourceTable = EXACT;
static AUDIT: ResourceTable = EXACT.with_audit();

/// Native Atari 2600 family.
pub enum A2600 {}

/// Cartridge bank selection at power-on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum BootBanks {
    Documented = 0,
    Seeded = 1,
}

#[allow(clippy::struct_excessive_bools)] // Independent console switches and the EEPROM slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Config {
    pub standard: VideoStandard,
    pub scheme: Scheme,
    pub seed: u64,
    pub boot_banks: BootBanks,
    /// Slice mounted by a multicart scheme when the console is first
    /// powered; later power cycles advance it. Zero for every other scheme.
    pub game: u8,
    pub revision: Revision,
    pub colour: bool,
    pub left_difficulty_a: bool,
    pub right_difficulty_a: bool,
    /// The device in each jack at power-on. Part of the identity. A live
    /// [`Input::Attach`] changes the jack, not this field; read the live
    /// devices with [`A2600Ext::a2600_controllers`].
    pub controllers: [Controller; 2],
    /// Allocate the 32 KiB `SaveKey`/`AtariVox` image block so the right jack can
    /// host one after power-on. A power-on right-jack `SaveKey` or `AtariVox`
    /// implies it. Part of the identity because it fixes the state layout.
    pub eeprom_slot: bool,
    /// Supercharger fast load (cartridge note 20): the console stands in for
    /// the BIOS loader and its tape, and hands the game the state a finished
    /// load leaves. A machine-altering enhancement. Part of the identity when
    /// set, so a state, a movie or a session made with it never matches one made
    /// without. It has no effect on any other board, and none on a PAL
    /// console, whose BIOS has not been read (U-3104).
    pub fast_tape_load: bool,
    /// ELF fast Arm (header section 6.1): each instruction takes one cycle at
    /// 300 MHz instead of the Cortex-M4 cycle table at the 168 MHz clock of the
    /// hardware. A machine-altering enhancement. Part of the identity when set,
    /// so a state, a movie or a session made with it never matches one made
    /// without. It has no effect on any board other than ELF. The T1 relocation
    /// gate stays open and is not a field of this configuration (U-3110).
    pub elf_fast: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            standard: VideoStandard::Ntsc,
            scheme: Scheme::Rom4K,
            seed: PowerOn::default().seed,
            boot_banks: BootBanks::Documented,
            game: 0,
            revision: Revision::default(),
            colour: true,
            left_difficulty_a: true,
            right_difficulty_a: true,
            controllers: [Controller::Joystick; 2],
            eeprom_slot: false,
            fast_tape_load: false,
            elf_fast: false,
        }
    }
}

impl Config {
    /// Whether the machine carries the right-jack EEPROM image block.
    #[must_use]
    pub const fn has_eeprom_slot(self) -> bool {
        self.eeprom_slot || self.controllers[1].has_eeprom()
    }

    #[must_use]
    pub const fn ticks_per_second(self) -> u64 {
        match self.standard {
            // PAL-M is refused at power-on: its console clock is not modelled.
            VideoStandard::Ntsc | VideoStandard::PalM => 161_079_525,
            VideoStandard::Pal => 159_610_272,
            VideoStandard::Secam => 160_312_500,
        }
    }

    const fn switch_pins(self) -> u8 {
        let pins = io::set_switch(0xff, ConsoleSwitch::LeftDifficulty, self.left_difficulty_a);
        let pins = io::set_switch(
            pins,
            ConsoleSwitch::RightDifficulty,
            self.right_difficulty_a,
        );
        io::set_switch(
            pins,
            ConsoleSwitch::Colour,
            self.colour && !matches!(self.standard, VideoStandard::Secam),
        )
    }
}

#[derive(Clone, Copy, Pod)]
struct A2600BoardState {
    #[id(1)]
    residue: u8,
    #[id(2)]
    switch_pins: u8,
    #[id(3)]
    events: [top_a2600::io::A2600InputChange; HOST_SLOTS as usize],
    #[id(4)]
    requested_at: Option<u64>,
    #[id(5)]
    tia_write: Option<[u8; 2]>,
    #[id(6)]
    power_pending: bool,
}

#[derive(Clone, Copy, Pod)]
#[retired(1)]
struct InputPins {
    #[id(2)]
    triggers: TriggerInputs,
}

struct Ports {
    jacks: [Jack; 2],
    /// The XG-1 in each jack. Its [`Jack`] is an open one.
    guns: [Option<Gun>; 2],
    pins: InputPins,
    serial: eeprom::Serial,
    image: Option<eeprom::Image>,
}

impl Ports {
    fn new(config: Config, image: Option<Box<[u8]>>) -> Self {
        let mut ports = Self {
            jacks: config.controllers.map(Jack::cold),
            guns: config.controllers.map(fitted),
            pins: InputPins {
                triggers: TriggerInputs::COLD,
            },
            serial: eeprom::Serial::COLD,
            image: config.has_eeprom_slot().then(|| eeprom::Image::new(image)),
        };
        ports.publish(config, 0xff, 0, Tia::COLD.timing.vblank_pins());
        ports
    }

    fn digital(&self) -> u8 {
        let [left, right] = io::mates(&self.jacks);
        let [left_gun, right_gun] = self.guns.map(|gun| gun.map_or(15, Gun::pins));
        (((self.jacks[0].pins(left) & left_gun) << 4) | (self.jacks[1].pins(right) & right_gun))
            & self.serial.pins()
    }

    fn devices(&self) -> [Controller; 2] {
        plugged(&self.jacks, &self.guns)
    }

    fn publish(&mut self, config: Config, outputs: u8, at: u64, blank: u8) {
        let mut triggers = 0;
        let mates = io::mates(&self.jacks);
        for (index, jack) in self.jacks.iter_mut().enumerate() {
            let rows = if index == 0 {
                outputs >> 4
            } else {
                outputs & 15
            };
            jack.publish(rows, blank & 0x80 != 0, at, config.standard, mates[index]);
            triggers |= u8::from(jack.trigger_high(rows, mates[index])) << index;
        }
        self.pins
            .triggers
            .publish(triggers & sensors(&self.guns), blank);
    }

    /// Show the guns the pixels of a run, and publish pin 6 as they saw them.
    /// `dark` has the bit of each jack clear when its sensor pulled the pin
    /// low in any clock of the run: INPT4/5 latch a pulse that ended inside it.
    fn publish_guns(&mut self, dark: u8, blank: u8) {
        let open = self.open_triggers();
        self.pins.triggers.publish(open & dark, blank);
        self.pins
            .triggers
            .publish(open & sensors(&self.guns), blank);
    }

    /// Pin 6 of both jacks without the guns. The jack of a gun is an open one,
    /// so it is high. A jack with no gun keeps its level.
    fn open_triggers(&self) -> u8 {
        let fitted = self.guns.map(|gun| u8::from(gun.is_some()));
        self.pins.triggers.levels(0) | fitted[0] | (fitted[1] << 1)
    }

    fn vblank(&mut self, config: Config, outputs: u8, at: u64, data: u8) {
        // The guns already ran this clock. A latch that closes now must take
        // the level they left, not the one of the clock before.
        let live = self.open_triggers() & sensors(&self.guns);
        self.pins.triggers.publish(live, 0);
        self.pins.triggers.vblank(data);
        self.publish(config, outputs, at, data);
    }

    /// A guest write to SWCHA clocks the devices that count its writes.
    fn swcha_written(&mut self, outputs: u8) {
        self.jacks[0].swcha_written(outputs >> 4);
        self.jacks[1].swcha_written(outputs & 15);
    }

    fn port_a_changed(&mut self, config: Config, before: u8, outputs: u8, at: u64, blank: u8) {
        self.jacks[0].clock_column(before >> 4, outputs >> 4);
        if self.jacks[1].device.has_eeprom()
            && let Some(image) = &mut self.image
        {
            let cycles = eeprom::busy_cycles(config);
            self.serial
                .publish(outputs, at / CPU_TICKS, cycles, &mut image.working);
        }
        self.publish(config, outputs, at, blank);
    }

    /// Plug `device` into `port` at `at`: the jack republishes its pins and
    /// the paddle capacitors re-anchor on the new connections. A device with
    /// the EEPROM wakes with the lines at the level the guest presents, so a
    /// hot attach never fabricates a START.
    fn attach(
        &mut self,
        config: Config,
        port: usize,
        device: Controller,
        outputs: u8,
        at: u64,
        blank: u8,
    ) {
        let was = self.devices();
        let now = io::plug(was, port, device);
        if was == now {
            return;
        }
        for (jack, device) in self.jacks.iter_mut().zip(now) {
            jack.attach(device);
        }
        for (gun, (was, now)) in self.guns.iter_mut().zip(was.into_iter().zip(now)) {
            if was != now {
                *gun = fitted(now);
            }
        }
        if was[1].has_eeprom() != now[1].has_eeprom() {
            self.serial = if now[1].has_eeprom() {
                eeprom::Serial::attached(outputs)
            } else {
                eeprom::Serial::COLD
            };
        }
        self.publish(config, outputs, at, blank);
    }

    fn tia_read(&self, tia: &Tia, address: u16, residue: u8, at: u64, config: Config) -> u8 {
        let high = match address & 15 {
            index @ 8..=11 => {
                let input = usize::from(index - 8);
                self.jacks[input / 2].analog(input % 2, at, config.standard)
            }
            index @ 12..=13 => {
                self.pins.triggers.levels(tia.timing.vblank_pins()) & (1 << (index - 12)) != 0
            }
            _ => return tia.read(address, residue),
        };
        (u8::from(high) << 7) | (residue & 0x3f)
    }
}

/// The gun that `device` brings to a jack.
fn fitted(device: Controller) -> Option<Gun> {
    (device == Controller::LightGun).then_some(Gun::COLD)
}

/// The device in each jack, with the guns that the jacks do not store.
fn plugged(jacks: &[Jack; 2], guns: &[Option<Gun>; 2]) -> [Controller; 2] {
    core::array::from_fn(|port| {
        if guns[port].is_some() {
            Controller::LightGun
        } else {
            jacks[port].device
        }
    })
}

/// Pin 6 of both jacks as the guns leave it, left in bit 0. A jack with no gun
/// is high.
fn sensors(guns: &[Option<Gun>; 2]) -> u8 {
    let [left, right] = guns.map(|gun| gun.is_none_or(Gun::pin6_high));
    u8::from(left) | (u8::from(right) << 1)
}

/// The picture on its way to the sink, seen by the guns as it passes.
struct GunTap<'a, S> {
    guns: &'a mut [Option<Gun>; 2],
    /// The clock of the line at tick `origin`, a colour clock edge.
    x: u16,
    origin: u64,
    /// See [`Ports::publish_guns`].
    dark: u8,
    output: &'a mut S,
}

impl<S: FrameSink> FrameSink for GunTap<'_, S> {
    fn wants_palette(&self) -> bool {
        self.output.wants_palette()
    }

    fn palette_span(&mut self, codes: &[PixelCode]) {
        self.output.palette_span(codes);
    }

    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        let first = self.x
            + u16::try_from((span.start - self.origin) / COLOUR_TICKS).expect("one line of clocks");
        for (port, gun) in self.guns.iter_mut().enumerate() {
            let Some(gun) = gun else { continue };
            for (x, &code) in (first..).zip(codes) {
                if gun.colour_clock(x, span.raster, code) {
                    self.dark &= !(1 << port);
                }
            }
        }
        self.output.span(span, codes);
    }

    fn view_span(&mut self, view: ViewId, origin: u64, span: Span, codes: &[PixelCode]) {
        self.output.view_span(view, origin, span, codes);
    }
}

fn cold_cpu(power: PowerOn) -> Cpu<M6507> {
    let byte = |field, offset| power.byte(CPU_PATH, 2, field, offset);
    let mut cpu = Cpu::new(Registers {
        pc: u16::from_be_bytes([byte(1, 0), byte(1, 1)]),
        a: byte(2, 0),
        x: byte(3, 0),
        y: byte(4, 0),
        // The reset sequence steps S down three times, to $FD. A random S
        // breaks the title of Centipede, which never sets it (U-1406).
        s: 0,
        p: byte(6, 0),
    });
    cpu.reset(true);
    cpu.reset(false);
    cpu
}

/// Identity of a powered host that selects this board's outputs exclusively.
/// The assembly owns the host. Its fingerprint includes the connector and
/// wiring revision. The host ROM follows the cartridge in the File manifest.
#[derive(Clone, Copy)]
pub struct CartridgeHost {
    pub fingerprint: [u8; 16],
    pub firmware_hash: [u8; 32],
    pub firmware_len: u64,
}

pub struct Machine {
    parameters: state::Parameters,
    medium: top_state::file::Medium,
    host: Option<CartridgeHost>,
    cpu: Cpu<M6507>,
    tia: Tia,
    sound: audio::TiaSound,
    riot: top_riot::Riot,
    cart: Mapper,
    board: A2600BoardState,
    ports: Ports,
}

/// A normal field completion can shorten a run's horizon.
#[derive(Debug, PartialEq, Eq)]
pub struct FrameRun<R> {
    pub outcome: RunOutcome<R>,
    pub end: Option<FieldEnd>,
}

/// Capture metadata at the opening cut. Keep it with the output
/// arenas across split runs. It is not part of machine state.
#[derive(Clone, Copy)]
pub struct VideoStart {
    at: u64,
    offset: u32,
    raster: u16,
    sequence: u64,
    complete: bool,
}

impl VideoStart {
    /// Finalize once the board has reached the next detected field cut.
    #[must_use]
    pub fn finish<'a>(self, system: &System<A2600>, writer: FieldWriter<'a>) -> Field<'a> {
        let end = system.cut().edge;
        let boundary = system.a2600_timing().boundary();
        let info = FieldInfo {
            index: self.sequence,
            complete: self.complete
                && boundary.is_some_and(|b| b.sequence == self.sequence + 1 && b.at == end),
            aperture: Aperture::FullRaster,
            standard: system.a2600_config().standard,
            start: self.at,
            end,
            parity: Parity::Progressive,
            aligned: boundary.is_some_and(|b| b.aligned),
            start_cut: (self.offset != 0).then_some(FieldCut {
                raster: self.raster,
                offset: u64::from(self.offset),
                line_ticks: u64::from(top_tia::LINE_TICKS),
            }),
        };
        writer.finish_source(
            info,
            SourceId::Tia,
            self.at.saturating_sub(u64::from(self.offset)),
        )
    }
}

pub struct FrameWorkspace<'a> {
    pub recovery: &'a mut Slot<Machine>,
    pub equality: &'a mut Slot<Machine>,
}

impl Composition for A2600 {
    type Machine = Machine;
    const REFERENCE_DOMAIN: top_time::DomainId = top_time::DomainId::Md;

    fn table(kind: TableKind) -> &'static ResourceTable {
        match kind {
            TableKind::Fast | TableKind::Exact => &TABLE,
            TableKind::Audit => &AUDIT,
        }
    }

    fn reference_bounds(_: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        (from.domain == DomainId::Md
            && target.domain == DomainId::Md
            && from.edge <= target.edge
            && target.edge <= MAX_CUT)
            .then_some((from.edge, target.edge))
    }

    fn scalar_seed(m: &Machine) -> state::Scalars {
        m.scalars()
    }

    fn run<X: Exec>(m: &mut Machine, exec: &mut Execution<'_, X>, from: u64) {
        m.advance(exec, from, false);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerOnError {
    Mapper(MapperError),
    State(StateError),
    PortConfiguration,
    /// No console profile exists for the television standard.
    Standard(VideoStandard),
    /// The cassette could not be built.
    Tape(TapeError),
}

impl core::fmt::Display for PowerOnError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Mapper(error) => error.fmt(f),
            Self::PortConfiguration => f.write_str("EEPROM requires the right controller jack"),
            Self::Standard(standard) => write!(f, "no Atari 2600 profile for {standard:?}"),
            Self::Tape(error) => error.fmt(f),
            Self::State(error) => write!(f, "invalid Atari 2600 state layout: {error:?}"),
        }
    }
}

impl core::error::Error for PowerOnError {}

impl A2600StateExt for System<A2600> {
    fn a2600_file_tools(&self) -> Result<A2600FileTools, Error> {
        let mut scratch = self.state_scratch();
        let (bound, chunks) = with_identity(
            self.machine().parameters.config,
            self.machine().medium(),
            self.machine().host,
            |id| file::buffer_requirements(self.state(), id, &mut scratch),
        )?;
        Ok(A2600FileTools {
            scratch,
            directory: Directory::try_new(chunks)?,
            bound,
        })
    }

    fn a2600_save_file(&self, out: &mut [u8], tools: &mut A2600FileTools) -> Result<usize, Error> {
        with_identity(
            self.machine().parameters.config,
            self.machine().medium(),
            self.machine().host,
            |id| file::encode(self.state(), id, out, &mut tools.scratch),
        )
    }

    fn a2600_load_file(
        &mut self,
        bytes: &[u8],
        tools: &mut A2600FileTools,
    ) -> Result<LoadReport, Error> {
        self.access(&owner::KEY).replace_state(|machine| {
            let config = machine.sys.parameters.config;
            let medium = machine.sys.medium();
            with_identity(config, medium, machine.sys.host, |id| {
                file::decode(
                    machine,
                    id,
                    bytes,
                    &mut tools.scratch,
                    &mut tools.directory,
                    MediaPolicy::Require,
                )
            })
        })
    }

    fn a2600_positional_len(&self) -> usize {
        top_state::size_bound(self.state())
    }

    fn a2600_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        top_state::encode(self.state(), Form::Positional, out, scratch)
    }

    fn a2600_decode(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        if bytes.len() != self.a2600_positional_len() {
            return Err(StateError::Layout);
        }
        self.access(&owner::KEY).replace_state(|machine| {
            top_state::decode_checked(
                machine,
                Form::Positional,
                bytes,
                scratch,
                Machine::validate_cut,
            )
        })
    }
}

impl A2600DebugExt for System<A2600> {
    fn a2600_debug_epoch(&self) -> u64 {
        self.debug_epoch()
    }

    fn a2600_memory(&self, space: A2600Memory) -> &[u8] {
        self.machine().memory(space)
    }

    fn a2600_debug_write(
        &mut self,
        writes: &[A2600MemoryWrite],
    ) -> Result<Vec<A2600MemoryChange>, A2600MutationError> {
        self.access(&owner::KEY).edit_with(
            |_| A2600MutationError::Provisional,
            |m| {
                let mut touched: Vec<(u8, u64, u64)> = Vec::new();
                for write in writes {
                    if write.bytes.is_empty() {
                        continue;
                    }
                    let end = write
                        .offset
                        .checked_add(write.bytes.len() as u64)
                        .filter(|&end| end <= m.memory(write.space).len() as u64)
                        .ok_or(A2600MutationError::InvalidTarget)?;
                    let view = write.space as u8;
                    if touched
                        .iter()
                        .any(|&(v, a, b)| v == view && write.offset < b && a < end)
                    {
                        return Err(A2600MutationError::InvalidTarget);
                    }
                    touched.push((view, write.offset, end));
                }
                let mut changes = Vec::new();
                for write in writes {
                    if write.bytes.is_empty() {
                        continue;
                    }
                    // Validated above: the range lies inside the view.
                    let start = usize::try_from(write.offset).expect("validated offset");
                    let current = &m.memory(write.space)[start..start + write.bytes.len()];
                    if current == write.bytes.as_slice() {
                        continue;
                    }
                    changes.push(A2600MemoryChange {
                        space: write.space,
                        offset: write.offset,
                        before: current.to_vec(),
                        after: write.bytes.clone(),
                    });
                }
                if changes.is_empty() {
                    return Ok((changes, false));
                }
                for change in &changes {
                    let start = usize::try_from(change.offset).expect("validated offset");
                    let stored = match change.space {
                        A2600Memory::Ram => m.riot.ram.write(start, &change.after),
                        A2600Memory::CartRam => m.cart.debug_write_ram(start, &change.after),
                    };
                    assert!(stored, "a validated range lies inside its storage block");
                }
                Ok((changes, true))
            },
        )
    }

    fn a2600_debug_register(&self, register: DebugRegister) -> u16 {
        self.machine().cpu.debug_register(register)
    }

    fn a2600_debug_quiescent(&self) -> bool {
        self.state().canonical().is_ok() && self.machine().cpu.debug_between_instructions()
    }

    fn a2600_debug_poke(
        &mut self,
        pokes: &[(DebugRegister, u32)],
    ) -> Result<Vec<A2600RegisterChange>, A2600MutationError> {
        self.access(&owner::KEY).edit_with(
            |_| A2600MutationError::Provisional,
            |m| {
                let cpu = &m.cpu;
                if !cpu.debug_between_instructions() {
                    return Err(A2600MutationError::Unavailable);
                }
                let mut plan: Vec<(DebugRegister, u16)> = Vec::with_capacity(pokes.len());
                for &(register, value) in pokes {
                    let value = register.masked(value)?;
                    match plan.iter_mut().find(|(r, _)| *r == register) {
                        Some(entry) => entry.1 = value,
                        None => plan.push((register, value)),
                    }
                }
                let mut changes = Vec::new();
                for &(register, value) in &plan {
                    let before = cpu.debug_register(register);
                    // An unchanged register is no change.
                    if value != before {
                        changes.push(A2600RegisterChange {
                            register,
                            before,
                            after: value,
                        });
                    }
                }
                let cpu = &mut m.cpu;
                for change in &changes {
                    cpu.debug_poke(change.register, u32::from(change.after))?;
                }
                let advance = !changes.is_empty();
                Ok((changes, advance))
            },
        )
    }

    fn run_frame_stoppable<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        horizon: Time,
        workspace: &mut FrameWorkspace<'_>,
        frame_step: Option<RuleMatch<R>>,
    ) -> FrameRun<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.run_frame_stoppable_video(
            exec,
            horizon,
            workspace,
            frame_step,
            None::<&mut FieldWriter<'_>>,
        )
    }

    fn run_frame_stoppable_video<O, R, S>(
        &mut self,
        exec: &mut Inspect<O>,
        horizon: Time,
        workspace: &mut FrameWorkspace<'_>,
        frame_step: Option<RuleMatch<R>>,
        output: Option<&mut S>,
    ) -> FrameRun<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        S: Retain,
    {
        let from = self.cut();
        let outcome = run_stoppable(
            self,
            &owner::KEY,
            exec,
            horizon,
            StopWorkspace {
                recovery: workspace.recovery,
                equality: workspace.equality,
                receipts: None,
            },
            &mut FrameStopPlan { output, frame_step },
        );
        frame_result(self, from, outcome)
    }
}

mod owner {
    /// Capability for running the Atari 2600 scheduler.
    pub struct Key(());
    pub(super) const KEY: Key = Key(());
}

impl MachineOwner for A2600 {
    type Key = owner::Key;
}

struct FrameStopPlan<'a, S, R> {
    output: Option<&'a mut S>,
    frame_step: Option<RuleMatch<R>>,
}

impl<O, R, S> StopPlan<A2600, O, R> for FrameStopPlan<'_, S, R>
where
    O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    S: Retain,
{
    type OutputMark = Option<S::Mark>;

    fn mark_output(&mut self) -> Self::OutputMark {
        self.output.as_deref().map(Retain::mark)
    }

    fn rewind_output(&mut self, mark: &Self::OutputMark) {
        if let Some((writer, mark)) = self.output.as_deref_mut().zip(*mark) {
            writer.resume(mark);
        }
    }

    fn execute(
        &mut self,
        machine: &mut Machine,
        run: &mut Execution<'_, Inspect<O>>,
        from: Time,
        _: Time,
    ) -> Result<(), (Time, RunFault)> {
        if run.pass() == Pass::Ties {
            machine.advance(run, from.edge, false);
        } else if let Some(writer) = self.output.as_deref_mut() {
            machine.render(run, from.edge, true, writer);
        } else {
            machine.advance(run, from.edge, true);
        }
        Ok(())
    }

    fn equality_target(&self, _: &Machine, cut: Time) -> Option<Time> {
        (cut.edge < MAX_CUT).then(|| Time::md(cut.edge + 1))
    }

    fn finish_stops(
        &mut self,
        machine: &Machine,
        from: Time,
        cut: Time,
        stops: &mut Vec<StopRequest<R>>,
    ) {
        if let Some(boundary) = machine
            .tia
            .timing
            .boundary()
            .filter(|b| b.at > from.edge && b.at == cut.edge)
            && let Some(step) = self.frame_step.take()
        {
            stops.push(StopRequest {
                site: StopSite::FieldEnd,
                source: top_bus::SourceId::Device(Target::Tia as u16),
                at: cut,
                occurrence: boundary.sequence,
                rule_id: step.rule_id,
                reason: step.reason,
                pending: false,
                activity: None,
            });
        }
        stops.sort_by_key(|s| (s.at.edge, site_order(s.site), s.occurrence, s.rule_id));
    }
}

impl A2600 {
    /// Power on a console with an explicitly selected cartridge scheme.
    ///
    /// # Errors
    /// Refuses unsupported schemes, malformed images and invalid state layouts.
    pub fn power_on(
        config: Config,
        rom: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        Self::power_on_with_eeprom(config, rom, None, instance)
    }

    /// Power on with an optional confirmed 32 KiB `SaveKey`/`AtariVox` image.
    ///
    /// # Errors
    /// Refuses mismatched cartridge or EEPROM geometry and left-jack EEPROMs.
    pub fn power_on_with_eeprom(
        config: Config,
        rom: Box<[u8]>,
        image: Option<Box<[u8]>>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        Self::cartridge(config, rom, image, None, instance)
    }

    /// Power a cartridge board selected by a host's A/V switch. Only this
    /// board has a running clock. All state forms must agree on the host.
    ///
    /// # Errors
    /// As for [`Self::power_on`].
    pub fn power_on_hosted(
        config: Config,
        rom: Box<[u8]>,
        host: CartridgeHost,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        Self::cartridge(config, rom, None, Some(host), instance)
    }

    fn cartridge(
        config: Config,
        rom: Box<[u8]>,
        image: Option<Box<[u8]>>,
        host: Option<CartridgeHost>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        Self::check_config(config, image.as_deref())?;
        let medium = top_state::file::Medium {
            hash: Sha256::digest(&rom).into(),
            len: rom.len() as u64,
        };
        let power = PowerOn {
            seed: config.seed,
            ..PowerOn::default()
        };
        let cart = Mapper::with_elf_options(
            config.scheme,
            rom,
            CART_PATH,
            power,
            config.boot_banks == BootBanks::Seeded,
            config.game,
            // T1 stays on: the core implements it with T0, and U-3110 does not
            // make the gate a player switch. `fast` is the machine-altering profile.
            ElfOptions {
                fast: config.elf_fast,
                tier1: true,
            },
        )
        .map_err(PowerOnError::Mapper)?;
        Self::assemble(config, cart, medium, image, host, instance)
    }

    /// Power on a Supercharger console: the cassette in the deck, stopped,
    /// and the BIOS in the cartridge. The BIOS must already have been
    /// identified against the firmware catalogue by its digest. The
    /// cassette and the BIOS enter the identity as one manifest hash.
    ///
    /// # Errors
    /// Refuses a configuration for another scheme, a BIOS of the wrong size
    /// and a cassette that cannot be built.
    pub fn power_on_supercharger(
        config: Config,
        tape: &TapeMedia,
        bios: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        Self::check_config(config, None)?;
        if config.scheme != Scheme::Ar {
            return Err(PowerOnError::Mapper(MapperError::InvalidImage {
                scheme: config.scheme,
                len: tape.bytes().len(),
            }));
        }
        let power = PowerOn {
            seed: config.seed,
            ..PowerOn::default()
        };
        let waveform = tape.build().map_err(PowerOnError::Tape)?;
        let mut manifest = Sha256::new();
        manifest.update(b"A2600 Supercharger cassette and BIOS");
        manifest.update([tape.kind()]);
        manifest.update(Sha256::digest(tape.bytes()));
        manifest.update(Sha256::digest(&bios));
        let medium = top_state::file::Medium {
            hash: manifest.finalize().into(),
            len: tape.bytes().len() as u64,
        };
        let cart =
            Mapper::supercharger(waveform, bios, CART_PATH, power).map_err(PowerOnError::Mapper)?;
        Self::assemble(config, cart, medium, None, None, instance)
    }

    fn check_config(config: Config, image: Option<&[u8]>) -> Result<(), PowerOnError> {
        if config.standard == VideoStandard::PalM {
            return Err(PowerOnError::Standard(config.standard));
        }
        let [left, right] = config.controllers;
        if left.has_eeprom()
            || (image.is_some() && !config.has_eeprom_slot())
            || (left == Controller::CompuMate) != (right == Controller::CompuMate)
        {
            return Err(PowerOnError::PortConfiguration);
        }
        if image.is_some_and(|bytes| bytes.len() != EEPROM_LEN) {
            return Err(PowerOnError::State(StateError::Identity));
        }
        Ok(())
    }

    fn assemble(
        config: Config,
        cart: Mapper,
        medium: top_state::file::Medium,
        image: Option<Box<[u8]>>,
        host: Option<CartridgeHost>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        let power = PowerOn {
            seed: config.seed,
            ..PowerOn::default()
        };
        let machine = Machine {
            parameters: state::Parameters {
                config,
                bank_count: cart.bank_count(),
                ram_banks: cart.ram_bank_count(),
            },
            medium,
            host,
            cpu: cold_cpu(power),
            ports: Ports::new(config, image),
            tia: Tia::COLD,
            sound: audio::TiaSound::COLD,
            riot: top_riot::Riot::power_on(RIOT_PATH, power),
            cart,
            board: A2600BoardState {
                // ADR-0003's seeded undefined latch, before any reset transfer.
                residue: power.byte([0; 4], 2, 1, 0),
                switch_pins: config.switch_pins(),
                events: [A2600InputChange::VACANT; HOST_SLOTS as usize],
                requested_at: None,
                tia_write: None,
                power_pending: false,
            },
        };
        let mut digest = Sha256::new();
        digest.update(state::POLICY);
        digest.update(state::config_bytes(config));
        digest.update(config.seed.to_le_bytes());
        digest.update(machine.medium.len.to_le_bytes());
        digest.update(machine.medium.hash);
        if config.fast_tape_load {
            digest.update(state::FAST_LOAD_IDENTITY);
        }
        // Absent when off, so a console without the option keeps its fingerprint.
        if config.elf_fast {
            digest.update(state::ELF_FAST_IDENTITY);
        }
        if let Some(host) = host {
            digest.update(b"A2600 cartridge host v1");
            digest.update(host.fingerprint);
            digest.update(host.firmware_len.to_le_bytes());
            digest.update(host.firmware_hash);
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&digest.finalize()[..16]);
        Synced::new(
            machine,
            instance,
            &MachineIdentity {
                fingerprint,
                behaviour_epoch: 5,
                tables: TABLE.fingerprint(),
                continuations: &[],
                host_event_capacity: HOST_SLOTS,
            },
        )
        .map(System::from_synced)
        .map_err(PowerOnError::State)
    }
}

impl A2600Ext for System<A2600> {
    fn a2600_power_on(
        config: Config,
        rom: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, PowerOnError> {
        A2600::power_on(config, rom, instance)
    }

    fn a2600_power_on_with_eeprom(
        config: Config,
        rom: Box<[u8]>,
        image: Option<Box<[u8]>>,
        instance: NonZeroU64,
    ) -> Result<Self, PowerOnError> {
        A2600::power_on_with_eeprom(config, rom, image, instance)
    }

    fn a2600_power_on_supercharger(
        config: Config,
        tape: &TapeMedia,
        bios: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, PowerOnError> {
        A2600::power_on_supercharger(config, tape, bios, instance)
    }

    fn a2600_audio(&self) -> AudioView {
        self.machine().sound.view()
    }

    fn a2600_config(&self) -> Config {
        self.machine().parameters.config
    }

    fn a2600_controllers(&self) -> [Controller; 2] {
        self.machine().ports.devices()
    }

    fn a2600_paddles(&self, jack: usize) -> Option<[(u16, bool); 2]> {
        self.machine().ports.jacks.as_slice().get(jack)?.paddles()
    }

    fn a2600_switch_pins(&self) -> u8 {
        self.machine().board.switch_pins
    }

    fn a2600_timing(&self) -> TimingShell {
        self.machine().tia.timing
    }

    fn a2600_tia_view(&self) -> TiaView {
        self.machine().tia.view()
    }

    fn a2600_sound_view(&self) -> SoundView {
        self.machine().sound.chip.view()
    }

    fn a2600_riot_view(&self) -> RiotView {
        let m = self.machine();
        let controller_pins = m.ports.digital();
        let switch_pins = m.board.switch_pins;
        RiotView {
            registers: m.riot.registers.view(),
            swcha: m.riot.peek(0x280, controller_pins, switch_pins),
            swchb: m.riot.peek(0x282, controller_pins, switch_pins),
            controller_pins,
            switch_pins,
        }
    }

    fn a2600_registers(&self) -> Registers {
        self.machine().cpu.registers()
    }

    fn a2600_tape_status(&self) -> Option<TapeStatus> {
        let m = self.machine();
        let mut status = m
            .cart
            .tape_status(self.cut().edge, m.parameters.config.ticks_per_second())?;
        // The guest leaves the wanted load ID in RIOT RAM $FA.
        status.requested_id = m.riot.ram.get(0x7a).unwrap_or(0);
        Some(status)
    }

    fn a2600_cartridge(&self) -> &Mapper {
        &self.machine().cart
    }

    fn a2600_initial_eeprom_hash(&self) -> Option<[u8; 32]> {
        self.machine()
            .ports
            .image
            .as_ref()
            .map(|image| image.initial_hash)
    }

    fn a2600_log_hotspots(&mut self, enabled: bool) {
        self.access(&owner::KEY)
            .with_auxiliary(|m| m.cart.set_hotspot_logging(enabled));
    }

    fn a2600_peek(&self, address: u16) -> u8 {
        let m = self.machine();
        let address = address & 0x1fff;
        match Target::decode(address) {
            Target::Cart => m.cart.peek(address, m.board.residue),
            Target::Riot => m.riot.peek(address, m.ports.digital(), m.board.switch_pins),
            Target::Tia => m.ports.tia_read(
                &m.tia,
                address,
                m.board.residue,
                self.cut().edge,
                m.parameters.config,
            ),
        }
    }

    fn a2600_backing(&self, address: u16, write: bool) -> Option<CycleBacking> {
        self.machine().backing(address, write)
    }

    fn a2600_rom_bank_len(&self) -> u32 {
        let cart = &self.machine().cart;
        let banks = usize::from(cart.bank_count()).max(1);
        u32::try_from(cart.rom().len() / banks)
            .unwrap_or(u32::MAX)
            .max(1)
    }

    fn a2600_line_end(&self) -> u64 {
        let m = self.machine();
        let from = self.cut().edge;
        if matches!(m.board.tia_write, Some([3, _])) {
            return from.next_multiple_of(CPU_TICKS).saturating_add(CPU_TICKS);
        }
        (from - from % COLOUR_TICKS)
            .saturating_add(u64::from(top_tia::LINE_CLOCKS - m.tia.timing.h()) * COLOUR_TICKS)
    }

    fn a2600_next_opcode(&self) -> Option<u16> {
        let cpu = &self.machine().cpu;
        let request = cpu
            .in_flight()
            .map(|(request, _, _)| request)
            .or_else(|| cpu.proposal())?;
        (request.kind == AccessKind::Opcode).then_some(request.logical_address)
    }

    fn a2600_cart_ram(&self) -> &[u8] {
        self.machine().cart.ram()
    }

    fn a2600_submit_switch(
        &mut self,
        at: Time,
        switch: ConsoleSwitch,
        active: bool,
    ) -> Result<(), SubmitError> {
        enqueue_input(
            self,
            at,
            A2600InputChange::new(
                InputKind::Switch,
                0,
                [switch as u8, u8::from(active), 0, 0, 0],
            ),
        )
    }

    fn a2600_submit_input(&mut self, at: Time, input: Input) -> Result<(), SubmitError> {
        enqueue_input(self, at, A2600InputChange::from_input(input))
    }

    fn a2600_eeprom_dirty(&self) -> Option<&[u8]> {
        self.state().canonical().ok()?;
        self.machine().ports.image.as_ref()?.dirty()
    }

    fn a2600_confirm_eeprom(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.access(&owner::KEY).edit(|m| {
            let image = m.ports.image.as_mut().ok_or(StateError::Identity)?;
            if bytes.len() != EEPROM_LEN {
                return Err(StateError::Layout);
            }
            image.confirm(bytes);
            Ok(((), false))
        })
    }

    fn a2600_poke_ram(&mut self, address: u16, value: u8) -> bool {
        if !(0x80..=0xff).contains(&address) {
            return false;
        }
        let index = usize::from(address & 0x7f);
        self.access(&owner::KEY)
            .edit::<_, StateError>(|m| {
                let ram = &mut m.riot.ram;
                let changed = ram.get(index) != Some(value) && ram.set(index, value);
                Ok((changed, changed))
            })
            .unwrap_or(false)
    }

    fn run_frame_bounded(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        workspace: &mut FrameWorkspace<'_>,
    ) -> FrameRun<Infallible> {
        self.run_frame_video(exec, horizon, workspace, &mut ())
    }

    fn run_frame_av(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        workspace: &mut FrameWorkspace<'_>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> FrameRun<Infallible> {
        self.run_frame_video(exec, horizon, workspace, &mut AvSink { video, audio })
    }

    fn a2600_video_start(&self) -> VideoStart {
        let timing = self.a2600_timing();
        let at = self.cut().edge;
        let boundary = timing.boundary();
        VideoStart {
            at,
            offset: u32::from(timing.position()) * top_tia::PERIOD
                + u32::try_from(at % COLOUR_TICKS).unwrap_or_default(),
            raster: timing.raster(),
            sequence: boundary.map_or(0, |b| b.sequence),
            complete: at == 0 || boundary.is_some_and(|b| b.at == at),
        }
    }

    fn run_frame_video(
        &mut self,
        exec: &mut Play,
        horizon: Time,
        workspace: &mut FrameWorkspace<'_>,
        output: &mut impl FrameSink,
    ) -> FrameRun<Infallible> {
        let from = self.cut();
        let outcome = if A2600::reference_bounds(self.machine(), from, horizon).is_none() {
            RunOutcome::InvalidTarget
        } else if let Err(error) = self
            .state()
            .canonical()
            .and_then(|()| workspace.recovery.check(self.state()))
        {
            RunOutcome::StateError(error)
        } else if horizon == from {
            RunOutcome::Reached(from)
        } else {
            let mut access = self.access(&owner::KEY);
            let mut pass = access.begin_pass();
            let mut run = Execution::new_reference(exec, horizon, &TABLE);
            pass.machine_mut().render(&mut run, from.edge, true, output);
            let cut = Time::md(run.stop_at());
            pass.commit(cut);
            RunOutcome::Reached(cut)
        };
        frame_result(self, from, outcome)
    }
}

fn enqueue_input(
    system: &mut System<A2600>,
    at: Time,
    mut change: A2600InputChange,
) -> Result<(), SubmitError> {
    if at.domain != DomainId::Md || at.edge >= MAX_CUT {
        return Err(SubmitError::Invalid);
    }
    // A deck key needs a cassette and, for a cue, a load to cue to.
    if change.kind == InputKind::Switch
        && TapeKey::from_code(change.data[0], change.data[2]).is_some()
        && !system
            .machine()
            .cart
            .tape_accepts(change.data[0], change.data[2])
    {
        return Err(SubmitError::Invalid);
    }
    // A sample must match the device plugged in at its tick, and an
    // attach must leave every later queued sample valid.
    let queued = &system.machine().board.events;
    let used = queued.partition_point(|event| event.at.is_some());
    let position =
        queued[..used].partition_point(|event| event.at.is_some_and(|tick| tick <= at.edge));
    let sequence = queued[..position]
        .iter()
        .copied()
        .chain([change])
        .chain(queued[position..used].iter().copied());
    if !A2600InputChange::queue_valid(
        system.machine().ports.devices(),
        system.a2600_config().has_eeprom_slot(),
        sequence,
    ) {
        return Err(SubmitError::Invalid);
    }
    if at.edge < system.cut().edge {
        return Err(SubmitError::Past);
    }
    system.access(&owner::KEY).admit_with(
        |_| SubmitError::Invalid,
        |m| {
            let events = &mut m.board.events;
            let free = events
                .iter()
                .position(|event| event.at.is_none())
                .ok_or(SubmitError::Full)?;
            events[position..=free].rotate_right(1);
            change.at = Some(at.edge);
            events[position] = change;
            Ok(())
        },
    )
}

fn frame_result<R>(system: &System<A2600>, from: Time, outcome: RunOutcome<R>) -> FrameRun<R> {
    let end = match &outcome {
        RunOutcome::Reached(cut) | RunOutcome::Stopped { cut, .. } => system
            .a2600_timing()
            .boundary()
            .filter(|b| b.at > from.edge && b.at == cut.edge)
            .map(|b| b.reason),
        _ => None,
    };
    FrameRun { outcome, end }
}

#[derive(Clone, Copy)]
#[repr(u16)]
enum Target {
    Tia = 0,
    Riot = 1,
    Cart = 2,
}

impl Target {
    const fn decode(address: u16) -> Self {
        if address & 0x1000 != 0 {
            Self::Cart
        } else if address & 0x80 != 0 {
            Self::Riot
        } else {
            Self::Tia
        }
    }
}

/// The TIA register that a CPU access at the 13-bit bus address `address` reaches:
/// A12 low and A7 low select the chip, the low six address bits the register. The
/// debugger's write rules and the step goals share this decode with the bus.
#[must_use]
pub const fn tia_register(address: u16) -> Option<u8> {
    match Target::decode(address) {
        Target::Tia => Some((address & 0x3f) as u8),
        Target::Riot | Target::Cart => None,
    }
}

/// A discarded opcode (the fetch of a reset or interrupt entry) is never preceded by an
/// `Insn` event, so an observer that assembles instructions from `Insn` drops it.
const fn role(kind: AccessKind) -> CycleRole {
    match kind {
        AccessKind::Opcode | AccessKind::DiscardedOpcode => CycleRole::Opcode,
        AccessKind::Operand => CycleRole::Operand,
        AccessKind::DataRead
        | AccessKind::DataWrite
        | AccessKind::StackPush
        | AccessKind::StackPull
        | AccessKind::Vector => CycleRole::Data,
        AccessKind::DummyRead | AccessKind::DummyWrite => CycleRole::Dummy,
    }
}

fn cycle_kind(proposal: Proposal) -> CycleKind {
    match (proposal.kind, proposal.direction) {
        (AccessKind::Opcode | AccessKind::DiscardedOpcode, _) => CycleKind::Fetch,
        (_, Direction::Read) => CycleKind::Read,
        (_, Direction::Write(_)) => CycleKind::Write,
    }
}

// The observer's bus sequence is a wrapping u32 token. The live CPU
// receipt keeps the full request ID.
#[allow(
    clippy::cast_possible_truncation,
    reason = "wrapping observation token"
)]
const fn observe_id(id: u64) -> u32 {
    id as u32
}

struct InputBus<'a> {
    tia: &'a Tia,
    ports: &'a mut Ports,
    config: Config,
}

#[allow(clippy::inline_always)]
// Per-cycle bus transfer: the Play and the observed strobe both inline it, so its callees keep one caller each.
#[inline(always)]
fn transfer(
    cart: &mut impl Cartridge,
    riot: &mut top_riot::Riot,
    board: &mut A2600BoardState,
    inputs: InputBus<'_>,
    proposal: Proposal,
    at: u64,
) -> u8 {
    let InputBus { tia, ports, config } = inputs;
    cart.clock(at, config.ticks_per_second());
    cart.address(proposal);
    // The byte the cartridge drives onto cycles it does not answer is read where it is ORed in,
    // after the device calls, so that no register holds it across them. Only an ELF cartridge
    // drives one: for every other board it is the constant zero.
    let addr = proposal.pin_address;
    let data = match proposal.direction {
        Direction::Write(data) => {
            let data = data | cart.drive().unwrap_or(0);
            match Target::decode(addr) {
                Target::Tia if addr & 0x3f <= 0x2c => {
                    board.tia_write = Some([(addr & 0x3f) as u8, data]);
                }
                Target::Riot => {
                    let before = riot.port_a_outputs();
                    riot.write(addr, data);
                    let outputs = riot.port_a_outputs();
                    // A9 set and A2..A0 clear: SWCHA, in any of its mirrors.
                    if addr & 0x207 == 0x200 {
                        ports.swcha_written(outputs);
                    }
                    if before != outputs {
                        ports.port_a_changed(config, before, outputs, at, tia.timing.vblank_pins());
                    }
                }
                _ => {}
            }
            data
        }
        Direction::Read => match Target::decode(addr) {
            Target::Cart => cart.read(addr, board.residue),
            Target::Riot => {
                riot.read(addr, ports.digital(), board.switch_pins) | cart.drive().unwrap_or(0)
            }
            Target::Tia => {
                ports.tia_read(tia, addr, board.residue, at, config) | cart.drive().unwrap_or(0)
            }
        },
    };
    cart.data(proposal, data);
    board.residue = data;
    data
}

impl Machine {
    /// Directions (up, down, left, right) and pin 6 of a plain stick at
    /// the cut, before RIOT output masking and the TIA trigger latch.
    #[must_use]
    pub fn joystick(&self, port: usize) -> Option<(u8, bool)> {
        let jack = self.ports.jacks.as_slice().get(port)?;
        if jack.device != Controller::Joystick {
            return None;
        }
        let mate = io::mates(&self.ports.jacks)[port];
        Some((!jack.pins(mate) & 15, !jack.trigger_high(15, mate)))
    }

    /// One writable view, read directly from storage.
    fn memory(&self, space: A2600Memory) -> &[u8] {
        match space {
            A2600Memory::Ram => self.riot.ram.bytes(),
            A2600Memory::CartRam => self.cart.ram(),
        }
    }

    fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, from: u64, bounded: bool) {
        self.render(exec, from, bounded, &mut ());
    }

    fn catch_up(&mut self, cursor: &mut u64, to: u64, output: &mut impl FrameSink) -> bool {
        if *cursor >= to {
            return false;
        }
        let pending = self.board.tia_write.take().map(|[r, d]| (r, d));
        let revision = self.parameters.config.revision;
        let guns = self.ports.guns.as_slice().iter().any(Option::is_some);
        let mut dark = 3;
        let end = if guns {
            let mut tap = GunTap {
                guns: &mut self.ports.guns,
                x: self.tia.timing.position(),
                origin: *cursor - *cursor % COLOUR_TICKS,
                dark,
                output: &mut *output,
            };
            let end = self.tia.run(*cursor, to, pending, revision, &mut tap);
            dark = tap.dark;
            end
        } else {
            self.tia.run(*cursor, to, pending, revision, output)
        };
        self.sound.run(
            *cursor,
            to,
            pending,
            self.parameters.config.ticks_per_second(),
            output,
        );
        if matches!(pending, Some((1, _))) {
            self.ports.vblank(
                self.parameters.config,
                self.riot.port_a_outputs(),
                *cursor,
                self.tia.timing.vblank_pins(),
            );
        }
        // The run is one clock long when it applies a VBLANK write, so its
        // pixels always belong to the new latch control.
        if guns {
            self.ports.publish_guns(dark, self.tia.timing.vblank_pins());
        }
        *cursor = to;
        end.is_some()
    }

    fn render<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
        bounded: bool,
        output: &mut impl FrameSink,
    ) {
        // The fast load is checked at every instruction boundary, so a console
        // that can run it has its own copy of the loop. Every other console
        // runs the loop without the check, and pays one test per call.
        if self.fast_load_armed() {
            self.render_with::<X, true>(exec, from, bounded, output);
        } else {
            self.render_with::<X, false>(exec, from, bounded, output);
        }
    }

    fn render_with<X: Exec, const FAST: bool>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
        bounded: bool,
        output: &mut impl FrameSink,
    ) {
        let mut cursor = from;
        // The occupied 6507 request, kept across iterations so the CPU
        // does not rebuild it at every bus phase.
        let mut flight = self.cpu.in_flight().map(|(request, _, _)| request);
        let mut wrap = (from - from % COLOUR_TICKS)
            .saturating_add(u64::from(top_tia::LINE_CLOCKS - self.tia.timing.h()) * COLOUR_TICKS);
        let phase = from % CPU_TICKS;
        let mut bus = if phase == 0 {
            from
        } else {
            from - phase + (CPU_TICKS - 1)
        };
        loop {
            let at = self.board.events[0].at.map_or(bus, |tick| tick.min(bus));
            if at >= exec.stop_at() {
                break;
            }
            exec.verify_cut(at);
            if self.board.events[0].at == Some(at) {
                self.catch_up(&mut cursor, at, output);
                self.apply_inputs(exec, at);
                if at != bus {
                    continue;
                }
            }
            if at % CPU_TICKS == 0 {
                // Resolve VBLANK pins at their write tick, before any
                // later host transition or RIOT port access. Horizontal
                // strobes and Power can also change the next wrap.
                let pending = self.board.tia_write.map(|[register, _]| register);
                let power = self.board.power_pending;
                if power || matches!(pending, Some(1..=3)) {
                    self.catch_up(&mut cursor, at + 1, output);
                }
                if FAST {
                    self.complete(at, flight);
                    if let Some(trigger) = self.fast_load_trigger() {
                        // The chips run to the boundary first. After a TIA
                        // access the cursor already stands on the boundary, so
                        // a write the last cycle left in flight is still
                        // pending and a catch-up to `at` would leave it for
                        // after the loader's writes. Run the clock that starts
                        // at the boundary too, which applies it. A cut leaves
                        // the same write pending at the same place, so the
                        // loader's writes land on the same state however the
                        // run was cut.
                        let until = if self.board.tia_write.is_some() {
                            at + 1
                        } else {
                            at
                        };
                        self.catch_up(&mut cursor, until, output);
                        self.fast_load(trigger, at);
                    }
                    flight = self.grant(exec, at, flight);
                } else {
                    flight = self.arbitrate(exec, at, flight);
                }
                if power {
                    wrap = at.saturating_add(LINE_TICKS);
                } else if pending == Some(3) {
                    wrap = at + CPU_TICKS;
                }
                bus += CPU_TICKS - 1;
                continue;
            }
            let next = at + 1;
            let access =
                flight.is_some_and(|p| matches!(Target::decode(p.pin_address), Target::Tia));
            if access {
                self.catch_up(&mut cursor, at, output);
            }
            self.strobe(exec, at, flight);
            let boundary = if access {
                // The final CC has already sampled collisions. Count its
                // wrap under the old VSYNC level before qualifying a fall.
                cursor = next;
                self.tia
                    .timing
                    .end_clock(next, self.board.tia_write.map(|[r, d]| (r, d)))
                    .is_some()
            } else {
                next == wrap && self.catch_up(&mut cursor, next, output)
            };
            if boundary && bounded {
                exec.limit_stop(next);
            }
            if next == wrap {
                wrap = next.saturating_add(LINE_TICKS);
            }
            bus = next;
        }
        self.catch_up(&mut cursor, exec.stop_at(), output);
        // The cut can follow a strobe tick that already advanced the cursor.
        self.sound.sync(
            exec.stop_at(),
            self.parameters.config.ticks_per_second(),
            output,
        );
    }

    #[cfg(test)]
    fn reference<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
        bounded: bool,
        output: &mut impl FrameSink,
    ) {
        let mut flight = self.cpu.in_flight().map(|(request, _, _)| request);
        let phase = from % COLOUR_TICKS;
        let mut beam = if phase == 0 {
            from
        } else {
            from - phase + (COLOUR_TICKS - 1)
        };
        loop {
            let at = self.board.events[0].at.map_or(beam, |tick| tick.min(beam));
            if at >= exec.stop_at() {
                break;
            }
            exec.verify_cut(at);
            self.apply_inputs(exec, at);
            if at != beam {
                continue;
            }

            if at % COLOUR_TICKS == 0 {
                let write = self
                    .board
                    .tia_write
                    .take()
                    .map(|[register, data]| (register, data));
                let raster = self.tia.timing.raster();
                let x = self.tia.timing.position();
                let pixel = self.tia.start_clock(write, self.parameters.config.revision);
                let mut dark = 3;
                for (port, gun) in self.ports.guns.iter_mut().enumerate() {
                    if gun
                        .as_mut()
                        .is_some_and(|gun| gun.colour_clock(x, raster, pixel))
                    {
                        dark &= !(1 << port);
                    }
                }
                self.sound
                    .clock(at, write, self.parameters.config.ticks_per_second(), output);
                if matches!(write, Some((1, _))) {
                    self.ports.vblank(
                        self.parameters.config,
                        self.riot.port_a_outputs(),
                        at,
                        self.tia.timing.vblank_pins(),
                    );
                }
                self.ports.publish_guns(dark, self.tia.timing.vblank_pins());
                output.span(
                    top_bus::av::Span {
                        raster,
                        start: at,
                        period: u64::from(top_tia::PERIOD),
                    },
                    &[pixel],
                );
                if at % CPU_TICKS == 0 {
                    flight = self.arbitrate(exec, at, flight);
                }
                beam += COLOUR_TICKS - 1;
            } else {
                let next = at + 1;
                if next % CPU_TICKS == 0 {
                    self.strobe(exec, at, flight);
                }
                let write = self
                    .board
                    .tia_write
                    .map(|[register, data]| (register, data));
                if self.tia.timing.end_clock(next, write).is_some() && bounded {
                    exec.limit_stop(next);
                }
                if self.tia.timing.h() == 0 {
                    debug_assert_eq!(next % CPU_TICKS, 0);
                }
                beam = next;
            }
        }
        self.sound.sync(
            exec.stop_at(),
            self.parameters.config.ticks_per_second(),
            output,
        );
    }

    fn apply_inputs<X: Exec>(&mut self, exec: &mut Execution<'_, X>, at: u64) {
        let mut order = 0;
        while self.board.events[0].at == Some(at) {
            let input = core::mem::replace(&mut self.board.events[0], A2600InputChange::VACANT);
            self.board.events.rotate_left(1);
            let switches = [
                ConsoleSwitch::Reset,
                ConsoleSwitch::Select,
                ConsoleSwitch::Colour,
                ConsoleSwitch::LeftDifficulty,
                ConsoleSwitch::RightDifficulty,
            ];
            match input.kind {
                InputKind::Switch => {
                    if let Some(key) = TapeKey::from_code(input.data[0], input.data[2]) {
                        let ticks = self.parameters.config.ticks_per_second();
                        self.cart.tape_key(at, ticks, key);
                    } else {
                        let switch = switches
                            .into_iter()
                            .find(|&switch| switch as u8 == input.data[0])
                            .expect("validated switch");
                        self.set_switch(switch, input.data[1] != 0);
                    }
                }
                InputKind::Switches => {
                    for (switch, active) in switches.into_iter().zip(input.data) {
                        self.set_switch(switch, active != 0);
                    }
                }
                InputKind::Power => self.board.power_pending = true,
                InputKind::Attach => {
                    let device = Controller::from_code(input.data[0]).expect("validated device");
                    self.ports.attach(
                        self.parameters.config,
                        usize::from(input.port),
                        device,
                        self.riot.port_a_outputs(),
                        at,
                        self.tia.timing.vblank_pins(),
                    );
                }
                InputKind::Gun => {
                    let [xl, xh, yl, yh, flags] = input.data;
                    self.ports.guns[usize::from(input.port)]
                        .as_mut()
                        .expect("validated device")
                        .input(
                            u16::from_le_bytes([xl, xh]),
                            u16::from_le_bytes([yl, yh]),
                            flags & 2 != 0,
                            flags & 1 != 0,
                        );
                }
                _ => {
                    let outputs = self.riot.port_a_outputs();
                    // The keyboard's modifier keys sit in the right jack.
                    let (index, rows) = match input.kind {
                        InputKind::Modifiers => (1, outputs & 15),
                        _ if input.port == 0 => (0, outputs >> 4),
                        _ => (1, outputs & 15),
                    };
                    self.ports.jacks[index].sample(input, rows);
                    self.ports.publish(
                        self.parameters.config,
                        self.riot.port_a_outputs(),
                        at,
                        self.tia.timing.vblank_pins(),
                    );
                }
            }
            if X::OBSERVED {
                let mut payload = [0; 16];
                payload[..5].copy_from_slice(&input.data);
                payload[5] = input.kind as u8;
                exec.event(
                    0,
                    &Event::HostInput {
                        port: input.port,
                        payload,
                        at,
                        order,
                    },
                );
                order += 1;
            }
        }
    }

    fn set_switch(&mut self, switch: ConsoleSwitch, active: bool) {
        self.board.switch_pins = io::set_switch(
            self.board.switch_pins,
            switch,
            active
                && !(switch == ConsoleSwitch::Colour
                    && self.parameters.config.standard == VideoStandard::Secam),
        );
    }

    fn power_cycle(&mut self, at: u64) {
        let power = PowerOn {
            seed: self.parameters.config.seed,
            ..PowerOn::default()
        };
        self.cpu = cold_cpu(power);
        self.cart.power_cycle(power);
        self.tia = Tia::COLD;
        self.sound.power_cycle();
        let riot = top_riot::Riot::power_on(RIOT_PATH, power);
        self.riot.registers = riot.registers;
        assert!(self.riot.ram.write(0, riot.ram.bytes()));
        self.board.residue = power.byte([0; 4], 2, 1, 0);
        self.board.power_pending = false;
        self.board.requested_at = None;
        self.ports.pins = InputPins {
            triggers: TriggerInputs::COLD,
        };
        self.ports.serial = eeprom::Serial::COLD;
        for jack in &mut self.ports.jacks {
            jack.power();
        }
        // The gun stays plugged in and aimed, as held buttons do. The picture
        // it was seeing is gone, so no light is left in flight.
        for gun in self.ports.guns.iter_mut().flatten() {
            gun.dark();
        }
        self.ports.publish(
            self.parameters.config,
            0xff,
            at,
            self.tia.timing.vblank_pins(),
        );
    }

    /// Complete the occupied cycle, then grant the next request unless a
    /// WSYNC hold denies it. Returns the request now occupying the bus.
    fn arbitrate<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        at: u64,
        flight: Option<Proposal>,
    ) -> Option<Proposal> {
        self.complete(at, flight);
        self.grant(exec, at, flight)
    }

    /// The first half of an arbitration: complete the occupied cycle and
    /// apply a pending power cycle.
    #[allow(clippy::inline_always)] // Keeps `arbitrate` one body for every board that never fast loads.
    #[inline(always)]
    fn complete(&mut self, at: u64, flight: Option<Proposal>) {
        if let Some(request) = flight {
            self.cpu
                .complete(request.id, at)
                .expect("completed 6507 receipt");
            self.board.requested_at = None;
        }
        if self.board.power_pending {
            self.power_cycle(at);
        }
    }

    /// The second half: propose the next request and grant it unless a WSYNC
    /// hold denies it. `flight` is the cycle that `complete` retired.
    #[allow(clippy::inline_always)] // See `complete`.
    #[inline(always)]
    fn grant<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        at: u64,
        flight: Option<Proposal>,
    ) -> Option<Proposal> {
        let request = self.cpu.proposal().expect("RES released");
        self.board.requested_at.get_or_insert(at);
        if self.tia.timing.held() && request.would_read_now() {
            // Report the denied arbitration once. The request remains pending
            // and its CPU phase stays fixed until horizontal release.
            if !self.cpu.was_held() {
                self.cpu
                    .hold(request.id, Lines::default())
                    .expect("read can wait");
            }
            return None;
        }
        let end = at + CPU_TICKS;
        self.cpu
            .grant(request.id, at, Timing::timed(end - 1, end - 1, end))
            .expect("free 6507 bus");
        if X::OBSERVED {
            let addr = u32::from(request.logical_address);
            if request.kind == AccessKind::Opcode {
                if <X::Obs as Observer>::CPU_REGISTERS
                    && let Some(observer) = exec.policy_mut().observer()
                {
                    // The registers the instruction about to run will see: the previous
                    // one retired when its last cycle completed above.
                    let r = self.cpu.registers();
                    observer.cpu_registers(
                        0,
                        addr,
                        [
                            r.pc,
                            u16::from(r.a),
                            u16::from(r.x),
                            u16::from(r.y),
                            u16::from(r.s),
                            u16::from(r.p),
                        ],
                    );
                }
                // The cycle that completed at this edge retires the previous
                // instruction. A stop here holds that retirement, as ADR-0013
                // rule 1 asks of every instruction probe, so the registers it
                // shows are those of the instruction about to run. Without a
                // cycle to retire (a release from WSYNC, power on) the probe
                // keeps its exclusive cut at the fetch edge.
                exec.probe_committed(
                    &ProbeEvent::Insn {
                        master: 0,
                        pc: addr,
                        at,
                    },
                    flight.map(|_| at),
                );
            }
            exec.probe(&ProbeEvent::Before {
                master: 0,
                addr,
                kind: cycle_kind(request),
                at,
            });
            exec.reserve(
                Resource::Global as u16,
                &Reservation {
                    master: 0,
                    seq: observe_id(request.id),
                    grant: Time::md(at),
                    end: Some(Time::md(end)),
                },
            );
        }
        exec.count(|c| c.masters[0].cycles += 1);
        Some(request)
    }

    /// The storage a cycle at pin address `address` reaches, with no side effect.
    fn backing(&self, address: u16, write: bool) -> Option<CycleBacking> {
        let address = address & 0x1fff;
        match Target::decode(address) {
            Target::Cart => self.cart.backing(address, write),
            Target::Riot if address & 0x200 == 0 => Some(CycleBacking {
                space: BACKING_RIOT_RAM,
                offset: u32::from(address & 0x7f),
                bank: 0,
            }),
            Target::Riot | Target::Tia => None,
        }
    }

    fn strobe<X: Exec>(&mut self, exec: &mut Execution<'_, X>, at: u64, flight: Option<Proposal>) {
        self.riot.clock(self.ports.digital());
        let Some(request) = flight else {
            return;
        };
        // Facts of the cycle that its bus does not show, decided around the access.
        let facts = X::OBSERVED
            && <X::Obs as Observer>::CYCLE_FACTS
            && exec
                .policy_mut()
                .observer()
                .is_some_and(|observer| observer.wants_cycle_facts());
        let timer_wrap = facts
            && request.direction == Direction::Read
            && matches!(Target::decode(request.pin_address), Target::Riot)
            && request.pin_address & 0x205 == 0x204
            && self.riot.registers.wrap_cycle();
        let banks = facts.then(|| self.cart.banks());
        let result = self
            .cpu
            .effect(request.id, at, |cycle| {
                transfer(
                    &mut self.cart,
                    &mut self.riot,
                    &mut self.board,
                    InputBus {
                        tia: &self.tia,
                        ports: &mut self.ports,
                        config: self.parameters.config,
                    },
                    cycle,
                    at,
                )
            })
            .expect("one strobe per grant");
        self.cpu
            .sample(request.id, at, Lines::default())
            .expect("one sample per grant");
        if X::OBSERVED {
            let (_, grant, _) = self.cpu.in_flight().expect("occupied bus");
            let kind = cycle_kind(request);
            let addr = u32::from(request.logical_address);
            let data = u32::from(result.data);
            if <X::Obs as Observer>::CYCLE_BACKING
                && let Some(observer) = exec.policy_mut().observer()
                && observer.wants_backing()
            {
                let write = matches!(request.direction, Direction::Write(_));
                observer.cycle_backing(
                    0,
                    role(request.kind),
                    self.backing(request.pin_address, write),
                );
            }
            let switched = banks.is_some_and(|before| before != self.cart.banks());
            if (timer_wrap || switched)
                && let Some(observer) = exec.policy_mut().observer()
                && observer.wants_cycle_facts()
            {
                if timer_wrap {
                    observer.cycle_fact(0, CycleFact::TimerWrap);
                }
                if switched {
                    observer.cycle_fact(0, CycleFact::BankSwitch);
                }
            }
            exec.event(
                0,
                &Event::Cycle {
                    seq: observe_id(request.id),
                    target: Target::decode(request.pin_address) as u16,
                    kind,
                    addr,
                    data,
                    status: CycleStatus::Ok,
                    request: self.board.requested_at.expect("occupied bus"),
                    grant,
                    effect: at,
                    end: at + 1,
                },
            );
            exec.probe(&ProbeEvent::After {
                master: 0,
                addr,
                size: Size::Byte,
                pc: None,
                data,
                kind,
                at,
            });
        }
    }
}
