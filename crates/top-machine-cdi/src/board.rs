// SPDX-License-Identifier: MPL-2.0
//! Every unit of the board except the processor: memory, devices, their
//! clocks and what each address does.

extern crate alloc;

use alloc::sync::Arc;

use top_bus::{AsyncIn, CycleKind, CycleReq, CycleStatus, Received, Size, Transaction};
pub use top_cdi::audio::Attenuator;
use top_cdi::{
    board::{self, In4Owner, InterruptInput},
    dvc,
    firmware::SYSTEM_ROM_BYTES,
    pointing::{self, DeviceClass, PortInput, SerialEvent, SerialLink},
    slave::{self, Action, Player, Slave},
};
use top_cdic::{AudioSector, Cdic, MAX_FRAMES, Playback, ReadKind, SectorError};
use top_disc::{DiscSet, MediaFault};
use top_m48t08::M48t08;
use top_mcd212::{
    Mcd212,
    beam::Line,
    regs::{CSR1R_PA, Channel},
    render::LINE_PIXELS,
    timing::CLK_PER_DOUBLE_PIXEL,
};
use top_scc68070::{
    Peripherals,
    i2c::EmptyBus,
    interrupts::{Origin, Pin, Source},
    map, mmu,
    timing::{BUS_CYCLE, BUS_CYCLE_MMU_EXTRA},
};
use top_state::{MemBlock, MemClass, MemId, Pod};
use top_time::{CdiStandard, CdiTimebase};

use crate::{
    cartridge::Cartridge,
    drive::{Drive, DriveRead, Tray},
    sound::Sound,
};

/// Bytes of one DRAM bank.
pub const BANK_BYTES: usize = board::DRAM_BANK_BYTES as usize;

/// Clocks an access to DRAM takes beyond a plain bus cycle once its slot
/// has come (note 4).
pub const DRAM_EXTRA_CLOCKS: u32 = 2;

/// Length of the reset that the SLAVE gives (note 8).
pub const RESET_CLOCKS: u64 = 128;

const SECOND: u64 = CdiTimebase::TICKS_PER_SECOND;
const _: () = assert!(dvc::DECODER_CLOCK * 45_000 == SECOND);
/// Period of the SLAVE's own timing.
pub(crate) const SLAVE_PERIOD: u64 = SECOND / slave::PERIODS_PER_SECOND as u64;
/// One 1200-baud 7N2 byte period of the pointing-device serial ports
/// (`1/120 s` = 10 bit times at 1200 baud; `top_cdi::pointing` quirk 4).
pub(crate) const POLL_PERIOD: u64 = SECOND / pointing::BYTES_PER_SECOND_STANDARD as u64;
const _: () = assert!(POLL_PERIOD * pointing::BYTES_PER_SECOND_STANDARD as u64 == SECOND);

/// Ticks of sixteen edges of the UART's external clock, 4.9152 MHz.
pub(crate) const UART_TICKS: u64 = 1_378_125;
const UART_CLOCK: (u128, u128) = (UART_TICKS as u128, 16);

pub(crate) const BOARD_PATH: [u8; 4] = [0; 4];
const BANK_IDS: [MemId; 2] = [
    MemId {
        path: BOARD_PATH,
        key: 1,
    },
    MemId {
        path: BOARD_PATH,
        key: 2,
    },
];

/// What nobody drives reads as (note 5).
const UNDRIVEN: u8 = 0xff;
/// First vector of the autovectored interrupts, less one level.
const AUTOVECTOR: u32 = 24;
/// The same for the interrupts of the processor's own devices.
const ON_CHIP_VECTOR: u32 = 56;

/// Launch choices that hold for as long as the board is powered.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Config {
    pub standard: CdiStandard,
}

/// The board cannot be powered on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LaunchError {
    /// The system ROM is the user's to supply.
    NoSystemRom,
    /// A system ROM has 512 KiB.
    SystemRomSize(usize),
    /// A Digital Video Cartridge ROM has 128 KiB.
    CartridgeRomSize(usize),
    /// The disc at this position of the set has no track, or no canonical
    /// fingerprint to tell its states by.
    Disc(usize),
}

/// The two sockets for pointing devices.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PointerPort {
    One,
    Two,
}

/// A pointing device on one of the two controller ports: its Green Book class,
/// physical inputs, and 1200-baud serial link state.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Pointer {
    #[id(1)]
    pub connected: bool,
    #[id(2)]
    pub button_1: bool,
    #[id(3)]
    pub button_2: bool,
    /// Positive is right (pending delta for `Relative`, held deflection for `Maneuvering`).
    #[id(4)]
    pub dx: i16,
    /// Positive is down (pending delta for `Relative`, held deflection for `Maneuvering`).
    #[id(5)]
    pub dy: i16,
    #[id(6)]
    pub class: DeviceClass,
    /// 10-bit horizontal coordinate (`0..=1023`) for `Absolute` and `AbsoluteScreen`.
    #[id(7)]
    pub x: u16,
    /// 10-bit vertical coordinate (`0..=1023`) for `Absolute` and `AbsoluteScreen`.
    #[id(8)]
    pub y: u16,
    #[id(9)]
    pub link: SerialLink,
}

impl Pointer {
    /// An empty socket.
    pub const UNPLUGGED: Self = Self {
        connected: false,
        button_1: false,
        button_2: false,
        dx: 0,
        dy: 0,
        class: DeviceClass::Relative,
        x: 0,
        y: 0,
        link: SerialLink::IDLE,
    };

    /// A freshly connected pointing device of `class` awaiting `RTS`
    /// identification.
    #[must_use]
    pub const fn plugged(class: DeviceClass) -> Self {
        Self {
            connected: true,
            class,
            ..Self::UNPLUGGED
        }
    }

    /// Pen-down / active-area state for `Absolute` and `AbsoluteScreen` devices.
    #[must_use]
    pub const fn pen_down(&self) -> bool {
        self.link.pen_down()
    }

    /// Whether the port holds a reachable saved state.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        if !self.connected {
            return *self == Self::UNPLUGGED;
        }
        let axes_ok = match self.class {
            DeviceClass::Relative => self.x == 0 && self.y == 0,
            DeviceClass::Maneuvering => {
                self.x == 0
                    && self.y == 0
                    && (i16::from(i8::MIN)..=i16::from(i8::MAX)).contains(&self.dx)
                    && (i16::from(i8::MIN)..=i16::from(i8::MAX)).contains(&self.dy)
            }
            DeviceClass::Absolute | DeviceClass::AbsoluteScreen => {
                self.dx == 0
                    && self.dy == 0
                    && self.x <= pointing::ABSOLUTE_MAX
                    && self.y <= pointing::ABSOLUTE_MAX
            }
        };
        axes_ok && self.link.is_valid_loopback(self.class)
    }
}

/// The SLAVE and the segments it shows on the front panel.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct SlaveUnit {
    #[id(1)]
    pub(crate) messages: Slave,
    #[id(2)]
    pub(crate) display: [u8; 16],
}

/// A bus cycle of DMA channel 1.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub(crate) struct DmaCycle {
    /// `None` when nobody will ever answer.
    #[id(1)]
    pub(crate) end: Option<u64>,
    /// It ends in a bus error.
    #[id(2)]
    pub(crate) fault: bool,
}

/// How far each device has run, in its own periods since power on unless noted.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Positions {
    /// Periods of the video crystal.
    #[id(1)]
    pub(crate) video: u64,
    #[id(2)]
    pub(crate) timer: u64,
    /// Processor clocks seen by the UART and the I²C interface.
    #[id(3)]
    pub(crate) serial: u64,
    /// CDIC sector and audio map edges since `sector_origin`.
    #[id(4)]
    pub(crate) sector: u64,
    #[id(5)]
    pub(crate) slave: u64,
    #[id(6)]
    pub(crate) poll: u64,
    #[id(7)]
    pub(crate) second: u64,
    /// Fields started since power on, and resets, which start one too.
    #[id(8)]
    pub(crate) field: u64,
    /// Tick of the last board reset, before processor alignment (note 14).
    #[id(9)]
    pub(crate) sector_origin: u64,
}

impl Positions {
    const POWER_ON: Self = Self {
        video: 0,
        timer: 0,
        serial: 0,
        sector: 0,
        slave: 0,
        poll: 0,
        second: 0,
        field: 0,
        sector_origin: 0,
    };
}

/// Bus, reset and interrupt wiring.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Wires {
    /// The processor's bus cycle. Its target is a [`Target`].
    #[id(1)]
    pub(crate) transaction: Transaction,
    /// Address of that cycle after the MMU and the boot overlay.
    #[id(2)]
    pub(crate) physical: u32,
    /// The processor is between the halves of an indivisible cycle.
    #[id(3)]
    pub(crate) locked: bool,
    #[id(4)]
    pub(crate) ipl: Received,
    #[id(5)]
    pub(crate) reset: AsyncIn,
    #[id(6)]
    pub(crate) release: Option<u64>,
    /// Byte address in chip RAM while the CDIC requests DMA channel 1.
    #[id(7)]
    pub(crate) dma_request: Option<u16>,
    #[id(8)]
    pub(crate) dma_cycle: Option<DmaCycle>,
    /// The channel steals single cycles and has just had one.
    #[id(9)]
    pub(crate) dma_yields: bool,
    #[id(10)]
    pub(crate) at: Positions,
    /// The two requests alone do not say who asserted IN4 first.
    #[id(11)]
    pub(crate) in4: In4Owner,
}

impl Wires {
    fn power_on() -> Self {
        Self {
            transaction: Transaction::default(),
            physical: 0,
            locked: false,
            ipl: Received::default(),
            reset: AsyncIn::default(),
            release: None,
            dma_request: None,
            dma_cycle: None,
            dma_yields: false,
            at: Positions::POWER_ON,
            in4: In4Owner::None,
        }
    }
}

/// Who answers a bus cycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u16)]
pub(crate) enum Target {
    Dram = 1,
    Rom = 2,
    Cdic = 3,
    /// SLAVE and battery RAM: one byte per word.
    ByteDevice = 4,
    Video = 5,
    /// The processor's own devices.
    OnChip = 6,
    Acknowledge = 7,
    /// The `RESET` instruction.
    ResetPin = 8,
    Nobody = 9,
    /// The MMU refused the access.
    Refused = 10,
    /// Digital Video Cartridge 1 MiB system RAM.
    CartridgeRam = 11,
    /// Digital Video Cartridge 128 KiB ROM.
    CartridgeRom = 12,
    /// Digital Video Cartridge register windows (`0xE00000..=0xE3FFFF`).
    CartridgeRegisters = 13,
    /// Digital Video Cartridge 512 KiB video decoder DRAM (when unlocked).
    CartridgeDram = 14,
}

impl Target {
    pub(crate) const ALL: [Self; 14] = [
        Self::Dram,
        Self::Rom,
        Self::Cdic,
        Self::ByteDevice,
        Self::Video,
        Self::OnChip,
        Self::Acknowledge,
        Self::ResetPin,
        Self::Nobody,
        Self::Refused,
        Self::CartridgeRam,
        Self::CartridgeRom,
        Self::CartridgeRegisters,
        Self::CartridgeDram,
    ];

    pub(crate) const fn of_external(address: u32, cartridge: &dvc::State) -> Self {
        match board::decode(address) {
            board::Device::Dram { .. } => Self::Dram,
            board::Device::Cdic { .. } => Self::Cdic,
            board::Device::Slave { .. } | board::Device::Battery { .. } => Self::ByteDevice,
            board::Device::Rom { .. } => Self::Rom,
            board::Device::VideoRegisters { .. } => Self::Video,
            board::Device::Cartridge(target) if cartridge.installed => match target {
                dvc::Target::SystemRam { .. } => Self::CartridgeRam,
                dvc::Target::Rom { .. } => Self::CartridgeRom,
                dvc::Target::PixelClock { .. }
                | dvc::Target::AudioRegister { .. }
                | dvc::Target::VideoRegister { .. }
                | dvc::Target::OtherRegister { .. } => Self::CartridgeRegisters,
                dvc::Target::DecoderDram { .. } => {
                    if cartridge.decoder_dram_unlocked() {
                        Self::CartridgeDram
                    } else {
                        Self::Nobody
                    }
                }
            },
            board::Device::Cartridge(_)
            | board::Device::SystemIo { .. }
            | board::Device::Undriven => Self::Nobody,
        }
    }

    pub(crate) fn from_id(id: u16) -> Option<Self> {
        Self::ALL.into_iter().find(|target| *target as u16 == id)
    }
}

/// One line of the raster.
#[derive(Clone, Copy, Debug)]
pub struct ScanLine<'a> {
    /// Tick at which the line starts.
    pub tick: u64,
    pub line: Line,
    /// Tick of the first pixel. The picture part ends with the line.
    pub start: u64,
    /// Ticks from one pixel to the next.
    pub period: u64,
    /// The odd field of an interlaced picture.
    pub odd_field: bool,
    /// RGB888 from the left edge of the picture; empty in the retrace.
    pub pixels: &'a [u32],
}

/// What the board hands to the host while it runs.
pub trait Sink {
    fn line(&mut self, _line: &ScanLine<'_>) {}

    /// The MMU refused a processor access. ADR-0054 §5 wants every one
    /// reported.
    fn mmu_fault(&mut self, _tick: u64, _address: u32) {}

    /// The processor raised a format error for the `RTE` at `pc`, because
    /// the long frame's special status word asks for the refused cycle to run
    /// again (note 20 of the crate header).
    fn refused_rerun(&mut self, _tick: u64, _pc: u32, _special: u16) {}

    /// Samples of the 48 kHz grid, from this one of the grid on.
    fn sound(&mut self, _first: u64, _frames: &[[i16; 2]]) {}
}

impl Sink for () {}

/// The board with everything soldered to it except the processor.
pub struct Board {
    pub(crate) config: Config,
    rom: Arc<[u8]>,
    pub(crate) dram: [MemBlock; 2],
    pub(crate) video: Mcd212,
    pub(crate) cdic: Cdic,
    pub(crate) drive: Drive,
    pub(crate) battery: M48t08,
    pub(crate) cartridge: Option<Cartridge>,
    pub(crate) chip: Peripherals,
    pub(crate) slave: SlaveUnit,
    pub(crate) pointers: [Pointer; 2],
    pub(crate) sound: Sound,
    pub(crate) wires: Wires,
}

const fn bank(channel: Channel) -> usize {
    channel.index()
}

/// The four bytes at a display pointer, which stays inside its bank.
fn longword(dram: &[MemBlock; 2], channel: Channel, address: u32) -> u32 {
    u32::from_be_bytes([0, 1, 2, 3].map(|step| display_byte(dram, channel, address + step)))
}

fn display_byte(dram: &[MemBlock; 2], channel: Channel, address: u32) -> u8 {
    dram[bank(channel)].bytes()[address as usize % BANK_BYTES]
}

const fn on_chip_at_reset() -> Peripherals {
    let mut chip = Peripherals::reset();
    // The board holds the UART's clear-to-send input active (note 7).
    chip.uart.set_clear_to_send(true);
    chip
}

/// Edges of the UART's external clock up to a tick.
fn uart_edges(tick: u64) -> u128 {
    u128::from(tick) * UART_CLOCK.1 / UART_CLOCK.0
}

/// Tick of the next line of a raster that stands at `position`.
pub(crate) fn next_line(grid: CdiTimebase, video: &Mcd212, position: u64) -> u64 {
    (position + u64::from(video.clk_to_line())) * grid.video_crystal()
}

/// Tick of the SLAVE's next interrupt.
pub(crate) fn next_answer(slave: &Slave, position: u64) -> Option<u64> {
    let periods = slave.next_event()?;
    Some((position + u64::from(periods)) * SLAVE_PERIOD)
}

/// Tick at which the UART or the I²C interface finishes something.
pub(crate) fn next_serial(grid: CdiTimebase, chip: &Peripherals, position: u64) -> Option<u64> {
    let clock = grid.processor_clock();
    let uart = chip.uart.clocks_to_event().map(|clocks| {
        if chip.uart.external_clock() {
            let edge = uart_edges(position * clock) + u128::from(clocks);
            let tick = (edge * UART_CLOCK.0).div_ceil(UART_CLOCK.1);
            u64::try_from(tick)
                .ok()
                .and_then(|tick| tick.checked_next_multiple_of(clock))
                .unwrap_or(u64::MAX)
        } else {
            (position + u64::from(clocks)) * clock
        }
    });
    let i2c = chip
        .i2c
        .clocks_to_event()
        .map(|clocks| (position + u64::from(clocks)) * clock);
    [uart, i2c].into_iter().flatten().min()
}

/// Even address inside the CDIC's window, which is smaller than 64 KiB.
const fn chip_offset(offset: u32) -> u16 {
    let [_, _, high, low] = offset.to_be_bytes();
    u16::from_be_bytes([high, low & !1])
}

fn small(clocks: u64) -> u32 {
    u32::try_from(clocks).unwrap_or(u32::MAX)
}

impl Board {
    /// A board at tick zero with the units reset and the DRAM clear.
    ///
    /// # Errors
    ///
    /// Refuses a missing system ROM and one of the wrong size.
    pub fn new(config: Config, rom: Option<Arc<[u8]>>) -> Result<Self, LaunchError> {
        Self::with_cartridge(config, rom, None)
    }

    /// A board at tick zero with an optional Digital Video Cartridge fitted in
    /// the expansion slot.
    ///
    /// # Errors
    ///
    /// Refuses a missing system ROM, a system ROM of the wrong size, or a
    /// cartridge ROM whose length is not 128 KiB.
    pub fn with_cartridge(
        config: Config,
        rom: Option<Arc<[u8]>>,
        cartridge_rom: Option<Arc<[u8]>>,
    ) -> Result<Self, LaunchError> {
        let rom = rom.ok_or(LaunchError::NoSystemRom)?;
        if rom.len() != SYSTEM_ROM_BYTES {
            return Err(LaunchError::SystemRomSize(rom.len()));
        }
        let cartridge = cartridge_rom.map(Cartridge::new).transpose()?;
        Ok(Self {
            config,
            rom,
            dram: BANK_IDS.map(|id| MemBlock::new(id, MemClass::Volatile, BANK_BYTES)),
            video: Mcd212::new(),
            cdic: Cdic::new(),
            drive: Drive::new(DiscSet::default()),
            battery: M48t08::new(),
            cartridge,
            chip: on_chip_at_reset(),
            slave: SlaveUnit {
                messages: Slave::RESET,
                display: [0; 16],
            },
            pointers: [Pointer::UNPLUGGED; 2],
            sound: Sound::new(),
            wires: Wires::power_on(),
        })
    }

    /// See [`crate::Machine::power_cycled`]. Connected ports keep their
    /// socket occupancy and device class while clearing held buttons, axes,
    /// and serial link state (matching session power-on reset; unlike
    /// [`Self::reset`], which keeps physical held inputs while re-running the
    /// `RTS` handshake).
    pub(crate) fn power_cycled(&self) -> Result<Self, LaunchError> {
        let mut board = Self::new(self.config, Some(Arc::clone(&self.rom)))?;
        board.battery = self.battery.power_cycled();
        board.drive = self.drive.power_cycled();
        board.cartridge = self
            .cartridge
            .as_ref()
            .map(Cartridge::power_cycled)
            .transpose()?;
        for (new, old) in board.pointers.iter_mut().zip(&self.pointers) {
            if old.connected {
                *new = Pointer::plugged(old.class);
            }
        }
        Ok(board)
    }

    #[must_use]
    pub const fn config(&self) -> Config {
        self.config
    }

    #[must_use]
    pub const fn timebase(&self) -> CdiTimebase {
        CdiTimebase::new(self.config.standard)
    }

    #[must_use]
    pub fn system_rom(&self) -> &[u8] {
        &self.rom
    }

    #[must_use]
    pub fn dram(&self, channel: Channel) -> &[u8] {
        self.dram[bank(channel)].bytes()
    }

    #[must_use]
    pub const fn video(&self) -> &Mcd212 {
        &self.video
    }

    #[must_use]
    pub const fn disc_interface(&self) -> &Cdic {
        &self.cdic
    }

    /// Closes the drive with the first disc of the set in it, if it has one,
    /// before the first tick.
    pub fn load_discs(&mut self, discs: DiscSet) {
        self.drive = Drive::new(discs);
    }

    /// The tray, and which disc of the set is in it.
    #[must_use]
    pub const fn tray(&self) -> Tray {
        self.drive.tray
    }

    /// Moves the tray or changes the disc in it (notes 18 and 27). Opening the
    /// tray or removing/swapping the disc aborts any active CDIC drive read or
    /// seek and mutes disc-sourced audio cleanly while preserving pending
    /// interrupts, chip RAM, active DMA and independent RAM sound maps.
    pub(crate) fn set_tray(&mut self, tray: Tray) {
        let was_disc = self.drive.loaded_index();
        self.drive.tray = tray;
        if was_disc.is_some() && self.drive.loaded_index() != was_disc {
            let disc_audio = self.cdic.abort_read(SectorError::NoDisc);
            if disc_audio || self.sound.state.disc {
                self.sound.stop_playback();
            }
        }
    }

    /// Discs of the set.
    #[must_use]
    pub fn disc_count(&self) -> usize {
        self.drive.count()
    }

    #[must_use]
    pub const fn battery(&self) -> &M48t08 {
        &self.battery
    }

    /// The same, to load the battery file and the session's date before the
    /// first tick.
    pub const fn battery_mut(&mut self) -> &mut M48t08 {
        &mut self.battery
    }

    /// The devices on the processor's chip.
    #[must_use]
    pub const fn on_chip(&self) -> &Peripherals {
        &self.chip
    }

    /// Whether a Digital Video Cartridge is fitted in the expansion slot.
    #[must_use]
    pub const fn has_cartridge(&self) -> bool {
        self.cartridge.is_some()
    }

    /// Digital Video Cartridge 128 KiB ROM image, when fitted.
    #[must_use]
    pub fn cartridge_rom(&self) -> Option<&[u8]> {
        self.cartridge.as_ref().map(Cartridge::rom)
    }

    /// Digital Video Cartridge 1 MiB system RAM, when fitted.
    #[must_use]
    pub fn cartridge_ram(&self) -> Option<&[u8]> {
        self.cartridge.as_ref().map(Cartridge::system_ram)
    }

    /// Digital Video Cartridge 512 KiB video decoder DRAM, when fitted.
    #[must_use]
    pub fn cartridge_decoder_dram(&self) -> Option<&[u8]> {
        self.cartridge.as_ref().map(Cartridge::decoder_dram)
    }

    /// Saved scalar state of the Digital Video Cartridge (`State::ABSENT`
    /// when no cartridge is fitted).
    #[must_use]
    pub fn cartridge_state(&self) -> dvc::State {
        *self.cartridge_registers()
    }

    fn cartridge_registers(&self) -> &dvc::State {
        self.cartridge
            .as_ref()
            .map_or(&dvc::State::ABSENT, |cart| &cart.state)
    }

    #[must_use]
    pub const fn attenuator(&self) -> Attenuator {
        self.sound.state.attenuator
    }

    /// Segments of the front panel display.
    #[must_use]
    pub const fn display(&self) -> &[u8; 16] {
        &self.slave.display
    }

    #[must_use]
    pub const fn pointer(&self, port: PointerPort) -> &Pointer {
        &self.pointers[port as usize]
    }

    /// Plugs a relative pointing device in or unplugs the socket.
    pub fn connect_pointer(&mut self, port: PointerPort, connected: bool) {
        self.connect_pointer_class(port, connected.then_some(DeviceClass::Relative));
    }

    /// Plugs a pointing device of any Green Book class into a port, or unplugs
    /// it with `None`.
    pub fn connect_pointer_class(&mut self, port: PointerPort, class: Option<DeviceClass>) {
        self.pointers[port as usize] = class.map_or(Pointer::UNPLUGGED, Pointer::plugged);
    }

    /// Movement and buttons of a relative or maneuvering pointing device. The
    /// device serializes them on the next 1200-baud packet slot. Nothing
    /// happens while the socket is empty.
    pub fn move_pointer(&mut self, port: PointerPort, dx: i16, dy: i16, buttons: [bool; 2]) {
        let pointer = &mut self.pointers[port as usize];
        if !pointer.connected {
            return;
        }
        match pointer.class {
            DeviceClass::Relative => {
                pointer.dx = pointer.dx.saturating_add(dx);
                pointer.dy = pointer.dy.saturating_add(dy);
            }
            DeviceClass::Maneuvering => {
                pointer.dx = dx.clamp(i16::from(i8::MIN), i16::from(i8::MAX));
                pointer.dy = dy.clamp(i16::from(i8::MIN), i16::from(i8::MAX));
            }
            DeviceClass::Absolute | DeviceClass::AbsoluteScreen => {}
        }
        if [pointer.button_1, pointer.button_2] != buttons {
            [pointer.button_1, pointer.button_2] = buttons;
            pointer.link.mark_dirty();
        }
    }

    /// Sets deflection and buttons of a [`DeviceClass::Maneuvering`] device
    /// (D-pad / thumbstick / joystick). Ignored if unplugged or another class.
    pub fn set_maneuvering(&mut self, port: PointerPort, x: i8, y: i8, buttons: [bool; 2]) {
        let pointer = &mut self.pointers[port as usize];
        if pointer.connected && pointer.class == DeviceClass::Maneuvering {
            pointer.dx = i16::from(x);
            pointer.dy = i16::from(y);
            if [pointer.button_1, pointer.button_2] != buttons {
                [pointer.button_1, pointer.button_2] = buttons;
                pointer.link.mark_dirty();
            }
        }
    }

    /// Sets 10-bit coordinates (`0..=1023`, clamped), pen-down state, and
    /// buttons of an [`DeviceClass::Absolute`] or
    /// [`DeviceClass::AbsoluteScreen`] device. Ignored if unplugged or another
    /// class.
    pub fn set_absolute_pointer(
        &mut self,
        port: PointerPort,
        x: u16,
        y: u16,
        pen_down: bool,
        buttons: [bool; 2],
    ) {
        let pointer = &mut self.pointers[port as usize];
        if pointer.connected && pointer.class.is_absolute() {
            pointer.x = x.min(pointing::ABSOLUTE_MAX);
            pointer.y = y.min(pointing::ABSOLUTE_MAX);
            pointer.link.set_pen_down(pen_down);
            if [pointer.button_1, pointer.button_2] != buttons {
                [pointer.button_1, pointer.button_2] = buttons;
                pointer.link.mark_dirty();
            }
        }
    }

    /// Negates `RTS` on a connected pointing-device port so the next 1200-baud
    /// byte ticks re-run the `RTS`/`CTS` identification handshake.
    pub fn reidentify_pointer(&mut self, port: PointerPort) {
        let pointer = &mut self.pointers[port as usize];
        if pointer.connected {
            pointer.link.reset_handshake();
        }
    }

    // Time

    pub(crate) const fn clock(&self) -> u64 {
        self.timebase().processor_clock()
    }

    /// The next processor clock edge at or after a tick.
    pub(crate) const fn align(&self, at: u64) -> u64 {
        at.next_multiple_of(self.clock())
    }

    /// Tick of the next event of any device.
    pub(crate) fn next_device_event(&self) -> u64 {
        let at = &self.wires.at;
        [
            self.next_line(),
            (at.timer + 1) * self.timebase().timer_tick(),
            self.next_sector(),
            self.cartridge_registers().next_timer(),
            (at.poll + 1) * POLL_PERIOD,
            (at.second + 1) * SECOND,
            self.next_serial().unwrap_or(u64::MAX),
            self.next_answer().unwrap_or(u64::MAX),
            self.wires.release.unwrap_or(u64::MAX),
        ]
        .into_iter()
        .fold(u64::MAX, u64::min)
    }

    /// The chip shows the odd field of a frame.
    pub(crate) const fn odd_field(&self) -> bool {
        self.video.peek_status(Channel::One) & CSR1R_PA != 0
    }

    /// Tick of the next start of a field in the format of now.
    pub(crate) fn next_field(&self) -> u64 {
        (self.wires.at.video + u64::from(self.video.clk_to_field()))
            * self.timebase().video_crystal()
    }

    /// Length of a line in the format of now.
    pub(crate) const fn line_ticks(&self) -> u64 {
        self.video.raster().clk_per_line() as u64 * self.timebase().video_crystal()
    }

    /// Tick at which the current line started.
    pub(crate) fn line_start(&self) -> u64 {
        self.next_line().saturating_sub(self.line_ticks())
    }

    fn next_line(&self) -> u64 {
        next_line(self.timebase(), &self.video, self.wires.at.video)
    }

    /// Tick of the next sector period of the CDIC.
    pub(crate) const fn next_sector(&self) -> u64 {
        let at = &self.wires.at;
        at.sector_origin + (at.sector + 1) * CdiTimebase::DISC_SECTOR
    }

    /// Reads the sector that the CDIC takes at [`Self::next_sector`]. It
    /// changes nothing, so a run that ends here can go on later.
    ///
    /// # Errors
    ///
    /// Reports a failure of the host to read its media.
    pub(crate) fn read_disc(&self) -> Result<Option<DriveRead>, MediaFault> {
        self.cdic
            .next_request()
            .map(|request| self.drive.read(request))
            .transpose()
    }

    fn next_answer(&self) -> Option<u64> {
        next_answer(&self.slave.messages, self.wires.at.slave)
    }

    fn next_serial(&self) -> Option<u64> {
        next_serial(self.timebase(), &self.chip, self.wires.at.serial)
    }

    /// Runs every device event that falls on this tick, in the order of
    /// tie revision 1. No event may lie before it. `sector` is what
    /// [`Self::read_disc`] gave, if this is the end of a sector period.
    pub(crate) fn run_devices(
        &mut self,
        at: u64,
        sector: Option<&DriveRead>,
        sink: &mut impl Sink,
    ) {
        let field = self.wires.at.field;
        if self.next_line() == at {
            self.sync_video(at, sink);
        }
        if (self.wires.at.timer + 1) * self.timebase().timer_tick() == at {
            self.wires.at.timer += 1;
            self.chip.tick_timer();
        }
        if self.next_serial() == Some(at) {
            self.sync_serial(at);
        }
        if self.next_sector() == at {
            self.wires.at.sector += 1;
            self.sound.advance(at);
            self.run_disc(sector);
        }
        if self.next_answer() == Some(at) {
            self.sync_slave(at);
        }
        if (self.wires.at.poll + 1) * POLL_PERIOD == at {
            self.wires.at.poll += 1;
            self.poll_pointers(at);
        }
        if let Some(cartridge) = &mut self.cartridge {
            if self.wires.at.field != field {
                cartridge.state.vertical_blank();
            }
            cartridge.state.timer_elapsed(at);
        }
        if (self.wires.at.second + 1) * SECOND == at {
            self.wires.at.second += 1;
            self.battery.tick_second();
        }
        if self.wires.release == Some(at) {
            self.wires.release = None;
            self.wires.reset.level = 0;
            self.wires.reset.released = Some(at);
        }
    }

    /// One sector period of the CDIC, and the sound that starts with it. The
    /// sound of the period before is made.
    fn run_disc(&mut self, read: Option<&DriveRead>) {
        if let Some(audio) = self.cdic.tick().audio {
            self.play(audio);
        }
        let Some(read) = read else {
            return;
        };
        match read {
            DriveRead::NoDisc => {
                if self.cdic.abort_read(SectorError::NoDisc) || self.sound.state.disc {
                    self.sound.stop_playback();
                }
            }
            DriveRead::Unreadable => {
                if self.cdic.abort_read(SectorError::Unreadable) || self.sound.state.disc {
                    self.sound.stop_playback();
                }
            }
            DriveRead::Sector(loaded) => {
                let sector = loaded.sector();
                let playback = if loaded.synced || self.cdic.reading_kind() == Some(ReadKind::Cdda)
                {
                    self.cdic.deliver(sector)
                } else {
                    self.cdic.deliver_unsynced(sector);
                    Playback::None
                };
                match playback {
                    Playback::None => {}
                    Playback::Adpcm(audio) => self.play(audio),
                    Playback::Cdda if loaded.data_track => self.sound.stop_playback(),
                    Playback::Cdda => self.sound.start_disc(sector),
                }
            }
        }
    }

    fn play(&mut self, audio: AudioSector) {
        let mut pairs = [[0; 2]; MAX_FRAMES];
        let count = self.cdic.decode(audio, &mut pairs);
        self.sound.start_adpcm(audio, &pairs[..count]);
    }

    /// Hands out the sound that is made.
    pub(crate) fn deliver_sound(&mut self, sink: &mut impl Sink) {
        let sound = &mut self.sound;
        if !sound.made.is_empty() {
            sink.sound(
                sound.state.output.next_index() - sound.made.len() as u64,
                &sound.made,
            );
            sound.made.clear();
        }
    }

    /// Moves the raster to a tick and draws the lines that start by then.
    pub(crate) fn sync_video(&mut self, at: u64, sink: &mut impl Sink) {
        let crystal = self.timebase().video_crystal();
        let target = at / crystal;
        while self.wires.at.video < target {
            let left = small(target - self.wires.at.video);
            let step = left.min(self.video.clk_to_line());
            let dram = &self.dram;
            let started = self
                .video
                .advance(step, |channel, address| longword(dram, channel, address));
            self.wires.at.video += u64::from(step);
            let Some(line) = started else {
                continue;
            };
            let mut pixels = [0; LINE_PIXELS];
            // This also moves the display pointers, so it runs without a
            // viewer too.
            let shown = self.video.draw_line(
                |channel, address| display_byte(dram, channel, address),
                &mut pixels,
            );
            if line == (Line::Retrace { field_start: true }) {
                self.wires.at.field += 1;
            }
            let pixels = &pixels[..shown.unwrap_or(0)];
            let period = u64::from(CLK_PER_DOUBLE_PIXEL) * crystal;
            let tick = self.wires.at.video * crystal;
            let end = tick + u64::from(self.video.raster().clk_per_line()) * crystal;
            sink.line(&ScanLine {
                tick,
                line,
                start: end - pixels.len() as u64 * period,
                period,
                odd_field: self.odd_field(),
                pixels,
            });
        }
    }

    pub(crate) fn sync_serial(&mut self, at: u64) {
        let clock = self.clock();
        let from = self.wires.at.serial;
        let to = at / clock;
        self.wires.at.serial = to;
        let edges = uart_edges(to * clock) - uart_edges(from * clock);
        // Nobody listens to the serial port.
        self.chip.advance_serial(
            small(to - from),
            u32::try_from(edges).unwrap_or(u32::MAX),
            &mut EmptyBus,
            |_| {},
        );
    }

    fn sync_slave(&mut self, at: u64) {
        let to = at / SLAVE_PERIOD;
        let periods = to - self.wires.at.slave;
        self.wires.at.slave = to;
        // Every delay is shorter than what saturates here.
        self.slave
            .messages
            .advance(u16::try_from(periods).unwrap_or(u16::MAX));
    }

    fn poll_pointers(&mut self, at: u64) {
        self.sync_slave(at);
        for pointer in &mut self.pointers {
            if !pointer.connected {
                continue;
            }
            if !pointer.link.rts() {
                pointer.link.set_rts(pointer.class, true);
                continue;
            }
            let mut input = PortInput {
                class: pointer.class,
                button_1: pointer.button_1,
                button_2: pointer.button_2,
                dx: pointer.dx,
                dy: pointer.dy,
                x: pointer.x,
                y: pointer.y,
            };
            let event = pointer.link.transfer_byte(&mut input);
            pointer.dx = input.dx;
            pointer.dy = input.dy;
            if let Some(SerialEvent::Packet(_, packet)) = event {
                self.slave.messages.apply_packet(packet);
            }
        }
    }

    // Reset and interrupts

    /// Pulls the reset line of the board: every device now, the processor
    /// at its next clock edge (note 8).
    pub fn reset(&mut self, at: u64) {
        self.video.reset();
        self.wires.at.field += 1;
        self.cdic.reset();
        self.wires.at.sector_origin = at;
        self.wires.at.sector = 0;
        if let Some(dvc) = &mut self.cartridge {
            dvc.state.reset(at);
        }
        self.chip = on_chip_at_reset();
        self.slave.messages = Slave::RESET;
        for pointer in &mut self.pointers {
            if pointer.connected {
                if pointer.class == DeviceClass::Relative {
                    pointer.dx = 0;
                    pointer.dy = 0;
                }
                pointer.link.reset_handshake();
            }
        }
        self.sound.advance(at);
        self.sound.reset();
        self.wires.dma_request = None;
        self.wires.dma_cycle = None;
        self.wires.dma_yields = false;
        let since = self.align(at);
        self.wires.release = Some(since + RESET_CLOCKS * self.clock());
        self.wires.reset = AsyncIn {
            level: 1,
            edge_id: self.wires.reset.edge_id + 1,
            since,
            released: None,
        };
        self.settle(at);
    }

    fn drive(&mut self, input: InterruptInput, level: bool) {
        let interrupts = &mut self.chip.interrupts;
        match input {
            InterruptInput::Int1 => interrupts.latched_input(Source::Int1, level),
            InterruptInput::In2 => interrupts.set_pin(Pin::In2, level),
            InterruptInput::In4 => interrupts.set_pin(Pin::In4, level),
        }
    }

    /// Carries the devices' interrupt outputs to the processor (note 6).
    pub(crate) fn settle(&mut self, at: u64) {
        self.drive(board::VIDEO_INTERRUPT, self.video.interrupt());
        self.drive(board::SLAVE_INTERRUPT, self.slave.messages.interrupt());
        let cartridge = self.cartridge_registers().interrupt();
        let active = self.wires.in4.update(self.cdic.interrupt(), cartridge);
        self.drive(board::CDIC_INTERRUPT, active);
        let level = self.requested_level();
        let ipl = &mut self.wires.ipl;
        if level != ipl.level {
            ipl.edge_id += u64::from(level == 7);
            ipl.level = level;
            ipl.since = at;
        }
    }

    pub(crate) fn requested_level(&self) -> u8 {
        self.chip.interrupt_request().map_or(0, |(level, _)| level)
    }

    fn acknowledge(&mut self, level: u8) -> (u32, CycleStatus) {
        let vector = match self.chip.acknowledge_origin(level) {
            Some(Origin::OnChip(source)) => {
                self.chip.acknowledge(source);
                ON_CHIP_VECTOR + u32::from(level)
            }
            Some(Origin::Pin(Pin::In4)) => match self.wires.in4 {
                In4Owner::Cdic => u32::from(self.cdic.vector()),
                In4Owner::Cartridge => u32::from(self.cartridge_registers().vector()),
                In4Owner::None => return (0, CycleStatus::BusError),
            },
            Some(Origin::Pin(_)) => AUTOVECTOR + u32::from(level),
            // The request has gone: the processor takes the spurious vector.
            None => return (0, CycleStatus::BusError),
        };
        (vector, CycleStatus::Ok)
    }

    // Addresses

    /// Finds who answers a processor cycle and at which address. A refusal
    /// of the MMU changes its status register, so this runs once a cycle.
    pub(crate) fn resolve(&mut self, req: &CycleReq) -> (Target, u32) {
        match req.kind {
            CycleKind::Pin => return (Target::ResetPin, 0),
            CycleKind::Iack => return (Target::Acknowledge, req.addr),
            _ => {}
        }
        let supervisor = req.fc & 4 != 0;
        if map::is_on_chip(req.addr, supervisor) {
            return (Target::OnChip, req.addr);
        }
        let access = match req.kind {
            CycleKind::Fetch => mmu::Access::Execute,
            kind if kind.is_write() => mmu::Access::Write,
            _ => mmu::Access::Read,
        };
        let logical = req.addr & board::ADDRESS_MASK;
        let Ok(address) = self.chip.mmu.translate(logical, access, supervisor) else {
            return (Target::Refused, logical);
        };
        if self.video.boot_overlay() && !req.kind.is_write() && req.size == Size::Word {
            return (
                Target::Rom,
                board::ROM_BASE | (address % board::DRAM_BANK_BYTES),
            );
        }
        (
            Target::of_external(address, self.cartridge_registers()),
            address,
        )
    }

    /// The word that the supervisor would read from DRAM (or cartridge system
    /// RAM) at this logical address, without a cycle and without any effect.
    pub(crate) fn peek_dram(&self, address: u32) -> Option<u16> {
        if map::is_on_chip(address, true) {
            return None;
        }
        // A refusal changes the status register, so a copy is asked.
        let mut mmu = self.chip.mmu;
        let logical = address & board::ADDRESS_MASK;
        let physical = mmu.translate(logical, mmu::Access::Read, true).ok()?;
        let bytes = match board::decode(physical) {
            board::Device::Dram { channel, offset } => {
                let offset = offset as usize;
                self.dram(channel).get(offset..offset + 2)?
            }
            board::Device::Cartridge(dvc::Target::SystemRam { offset }) => {
                let offset = offset as usize;
                self.cartridge
                    .as_ref()?
                    .system_ram()
                    .get(offset..offset + 2)?
            }
            _ => return None,
        };
        Some(u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    /// Who answers DMA at a physical address, and that address.
    pub(crate) fn resolve_dma(&self, address: u32) -> (Target, u32) {
        let physical = address & board::ADDRESS_MASK;
        (
            Target::of_external(physical, self.cartridge_registers()),
            physical,
        )
    }

    /// Clocks of a bus cycle that starts now, `None` when nobody ends it.
    /// The raster must stand at this tick (notes 3 to 5).
    pub(crate) fn cycle_clocks(&self, target: Target, by_processor: bool) -> Option<u32> {
        let translated = by_processor && self.chip.mmu.enabled();
        let extra = if translated { BUS_CYCLE_MMU_EXTRA } else { 0 };
        Some(match target {
            Target::OnChip | Target::Acknowledge => BUS_CYCLE,
            Target::ResetPin => 0,
            Target::Dram => {
                BUS_CYCLE + DRAM_EXTRA_CLOCKS + self.video.dram_wait().div_ceil(2) + extra
            }
            Target::Rom => {
                let (_, latest) = self.video.rom_ack_clk();
                BUS_CYCLE.max(latest / 2) + extra
            }
            Target::Cdic
            | Target::ByteDevice
            | Target::Video
            | Target::Refused
            | Target::CartridgeRam
            | Target::CartridgeRom
            | Target::CartridgeRegisters
            | Target::CartridgeDram => BUS_CYCLE + extra,
            Target::Nobody => BUS_CYCLE + self.video.bus_error_clk()?.div_ceil(2) + extra,
        })
    }

    /// Applies a processor cycle at its end.
    pub(crate) fn apply(
        &mut self,
        target: Target,
        physical: u32,
        req: &CycleReq,
        at: u64,
        sink: &mut impl Sink,
    ) -> (u32, CycleStatus) {
        let word = req.size == Size::Word;
        debug_assert!(req.size != Size::Long, "the bus is 16 bits wide");
        match target {
            Target::Acknowledge => self.acknowledge(((physical >> 1) & 7) as u8),
            Target::ResetPin => {
                if req.data != 0 {
                    self.chip = on_chip_at_reset();
                    self.wires.dma_request = None;
                }
                (req.data, CycleStatus::Ok)
            }
            Target::OnChip => {
                self.sync_serial(at);
                let result = self.on_chip_access(physical, word, req);
                // A character that was waiting starts at once.
                self.sync_serial(at);
                result
            }
            Target::Refused => {
                // Bit 0 tells the profile that the MMU raised it.
                (1, CycleStatus::BusError)
            }
            Target::Nobody => {
                self.video.flag_bus_error();
                (0, CycleStatus::BusError)
            }
            _ if req.kind.is_write() => {
                self.write(target, physical, word, req.data, at, sink);
                (req.data, CycleStatus::Ok)
            }
            _ => {
                if self.video.boot_overlay() && word {
                    self.video.count_boot_access();
                }
                let data = self.read(target, physical, word, at, sink);
                (data, CycleStatus::Ok)
            }
        }
    }

    fn on_chip_access(&mut self, address: u32, word: bool, req: &CycleReq) -> (u32, CycleStatus) {
        let bytes = if word { 2 } else { 1 };
        if req.kind.is_write() {
            let transferring = self.chip.dma[0].active();
            let lanes = req.data.to_be_bytes();
            for (step, value) in (0..).zip(&lanes[lanes.len() - bytes..]) {
                // What an address without a register does is U-4608.
                self.chip.write(address + step, *value);
            }
            // A software abort ends the current request. A DMACTL write
            // before channel start must survive programming an idle channel.
            if transferring && !self.chip.dma[0].active() {
                self.wires.dma_request = None;
            }
            return (req.data, CycleStatus::Ok);
        }
        let mut data = 0;
        for step in (0..).take(bytes) {
            let value = self.chip.read(address + step).unwrap_or(UNDRIVEN);
            data = (data << 8) | u32::from(value);
        }
        (data, CycleStatus::Ok)
    }

    /// Reads a device on the external bus. The value is in the low bits.
    pub(crate) fn read(
        &mut self,
        target: Target,
        address: u32,
        word: bool,
        at: u64,
        sink: &mut impl Sink,
    ) -> u32 {
        let lane = |value: u16| {
            let [high, low] = value.to_be_bytes();
            u32::from(if word {
                value
            } else if address & 1 == 0 {
                u16::from(high)
            } else {
                u16::from(low)
            })
        };
        match board::decode(address) {
            board::Device::Cdic { offset } => lane(self.cdic.read(chip_offset(offset))),
            board::Device::Cartridge(dvc_target) if target == Target::CartridgeRegisters => {
                let value = self
                    .cartridge
                    .as_mut()
                    .and_then(|dvc| dvc.state.read_register(dvc_target, at))
                    .unwrap_or(u16::from_be_bytes([UNDRIVEN; 2]));
                lane(value)
            }
            board::Device::VideoRegisters { channel, .. } if target == Target::Video => {
                // Only the status byte, in the low half of the first word,
                // is described as readable (U-4624).
                let status = address & 0xe == 0 && (word || address & 1 != 0);
                if !status {
                    return lane(u16::from_be_bytes([UNDRIVEN; 2]));
                }
                self.sync_video(at, sink);
                lane(u16::from_be_bytes([
                    UNDRIVEN,
                    self.video.read_status(channel),
                ]))
            }
            _ if word => {
                let high = self.read_byte(address & !1, at);
                let low = self.read_byte(address | 1, at);
                u32::from(u16::from_be_bytes([high, low]))
            }
            _ => u32::from(self.read_byte(address, at)),
        }
    }

    fn read_byte(&mut self, address: u32, at: u64) -> u8 {
        match board::decode(address) {
            board::Device::Dram { channel, offset } => {
                self.dram[bank(channel)].bytes()[offset as usize]
            }
            // The select range is larger than the ROM (U-4672).
            board::Device::Rom { offset } => {
                self.rom.get(offset as usize).copied().unwrap_or(UNDRIVEN)
            }
            board::Device::Slave { channel: Some(_) } => {
                self.sync_slave(at);
                slave::Channel::at((address & 7) as u8)
                    .map_or(UNDRIVEN, |channel| self.slave.messages.read(channel))
            }
            board::Device::Battery {
                offset: Some(offset),
            } => self.battery.read(offset),
            board::Device::Cartridge(dvc_target) => self
                .cartridge
                .as_ref()
                .map_or(UNDRIVEN, |dvc| dvc.read_byte(dvc_target)),
            _ => UNDRIVEN,
        }
    }

    pub(crate) fn write(
        &mut self,
        target: Target,
        address: u32,
        word: bool,
        data: u32,
        at: u64,
        sink: &mut impl Sink,
    ) {
        let [.., high, low] = data.to_be_bytes();
        // The processor drives a byte on both halves of the bus.
        let (value, lanes) = if word {
            (u16::from_be_bytes([high, low]), 0xffff)
        } else if address & 1 == 0 {
            (u16::from_be_bytes([low, low]), 0xff00)
        } else {
            (u16::from_be_bytes([low, low]), 0x00ff)
        };
        match board::decode(address) {
            board::Device::Cdic { offset } => {
                if let Some(start) = self.cdic.write(chip_offset(offset), value, lanes) {
                    self.wires.dma_request = Some(start);
                }
            }
            board::Device::Cartridge(dvc_target) if target == Target::CartridgeRegisters => {
                if let Some(dvc) = &mut self.cartridge {
                    dvc.state.write_register(dvc_target, value, lanes, at);
                }
            }
            board::Device::VideoRegisters { .. } if target == Target::Video => {
                self.sync_video(at, sink);
                self.video.write(address & !1, value, lanes);
            }
            _ if word => {
                self.write_byte(address & !1, high, at);
                self.write_byte(address | 1, low, at);
            }
            _ => self.write_byte(address, low, at),
        }
    }

    /// The attenuator, with the sound before this tick made.
    fn attenuator_at(&mut self, at: u64) -> &mut Attenuator {
        self.sound.advance(at);
        &mut self.sound.state.attenuator
    }

    fn write_byte(&mut self, address: u32, value: u8, at: u64) {
        match board::decode(address) {
            board::Device::Dram { channel, offset } => {
                let stored = self.dram[bank(channel)].set(offset as usize, value);
                debug_assert!(stored);
            }
            board::Device::Slave { channel: Some(_) } => {
                self.sync_slave(at);
                let player = Player {
                    disc: self.drive.status(),
                    sixty_hertz: self.config.standard == CdiStandard::Hz60,
                    test_plug: false,
                };
                let action = slave::Channel::at((address & 7) as u8)
                    .and_then(|channel| self.slave.messages.write(channel, value, player));
                match action {
                    Some(Action::Mute(muted)) => self.attenuator_at(at).muted = muted,
                    Some(Action::Attenuate(steps)) => self.attenuator_at(at).steps = steps,
                    Some(Action::Display(segments)) => self.slave.display = segments,
                    Some(Action::ResetProcessor) => self.reset(at),
                    None => {}
                }
            }
            board::Device::Battery {
                offset: Some(offset),
            } => self.battery.write(offset, value),
            board::Device::Cartridge(dvc_target) => {
                if let Some(dvc) = &mut self.cartridge {
                    dvc.write_byte(dvc_target, value);
                }
            }
            _ => {}
        }
    }
}
