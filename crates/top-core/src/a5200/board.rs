// SPDX-License-Identifier: MPL-2.0

use alloc::boxed::Box;
use core::num::NonZeroU64;

use sha1::{Digest, Sha1};
use top_6502::{Cpu, Registers, Sally};
use top_antic::{Antic, Timing};
use top_cart::a5200::{Cartridge, CartridgeError, Scheme};
use top_gtia::Gtia;
use top_pokey::Pokey;
use top_state::{
    MemBlock, MemClass, MemId, StateError, Synced,
    file::{FillProfile, PowerOn},
};
use top_time::Time;

use super::controller::Device;
use super::gtia::NTSC_GTIA;
use super::state::{BoardState, Parameters, StampedInput};
use super::{A5200, Controller, DOMAIN, SLOT_TICKS};
use crate::System;

pub(super) const DRAM: MemId = MemId {
    path: [0; 4],
    key: 1,
};
const DRAM_LEN: usize = 0x4000;

/// Cold DRAM contents.
///
/// Uncharged cells read as ones on one side of each sense amplifier and as
/// zeros on the other, so the array starts in address stripes, not in noise.
/// Four bytes of ones then four of zeros is the 5200 wiring pattern of
/// Altirra 4.40 (U-1951). The monitor clears only page zero and `$3000-$3CFF`,
/// so software sees the rest: uniform noise can hang a game that never did
/// on the console.
const fn cold_dram(power: PowerOn, offset: usize) -> u8 {
    match power.profile {
        FillProfile::Zeros => 0,
        FillProfile::Ones => 0xff,
        FillProfile::Seeded if offset & 4 == 0 => 0xff,
        FillProfile::Seeded => 0,
    }
}
pub(super) const BIOS_LEN: usize = 0x0800;
const STOCK_BIOS: [[u8; 20]; 2] = [
    [
        0x6a, 0xd7, 0xa1, 0xe8, 0xc9, 0xfa, 0xd4, 0x86, 0xfb, 0xec, 0x94, 0x98, 0xcb, 0x48, 0xbf,
        0x5b, 0xc3, 0xad, 0xc5, 0x30,
    ],
    [
        0x1d, 0x2a, 0x3f, 0x00, 0x10, 0x9d, 0x75, 0xd2, 0xd7, 0x9f, 0xec, 0xb5, 0x65, 0x77, 0x5e,
        0xb9, 0x5b, 0x7d, 0x04, 0xd5,
    ],
];

// Nominal three-line sync interval. See U-1959 for the unresolved board edges.
pub(super) const NTSC_SYNC: core::ops::Range<u16> = 251..254;

/// The physical 5200 board. Firmware revision is selected independently.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Model {
    OriginalFourPort,
    #[default]
    UniversalFourPort,
    UniversalTwoPort,
}

impl Model {
    pub(super) const fn ports(self) -> usize {
        match self {
            Self::OriginalFourPort | Self::UniversalFourPort => 4,
            Self::UniversalTwoPort => 2,
        }
    }
}

/// Firmware role selected by the caller. The tags are stable in boot identities
/// and movie headers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FirmwareRole {
    Stock = 0,
    Testboot = 1,
    Open = 2,
}

/// Cold-entry options.
#[derive(Clone, Copy, Debug, Default)]
pub struct Config {
    pub model: Model,
    pub power: PowerOn,
    /// The device on each jack. A two-port board ignores jacks 3 and 4.
    pub jacks: [Device; 4],
}

/// Rejection at the board construction or timestamped input boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    MissingFirmware,
    FirmwareLength,
    UnknownStockFirmware,
    UnexpectedOpenFirmware,
    Cartridge(CartridgeError),
    InputTime,
    /// The jack is absent or empty, or its device does not send this input.
    ControllerPort,
    QueueFull,
    State(StateError),
}

/// Controller wiring admitted at a timestamp, or the physical reset line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Controller(Controller),
    /// CX53 motion for a zero-based jack, +X right and +Y down. The report
    /// holds until the next one, so zeros bring the target back to centre.
    Trackball {
        port: u8,
        delta: [i16; 2],
    },
    WarmReset,
}

/// Live Atari 5200 composition. Use [`System<A5200>`] for execution and state.
pub struct Machine {
    pub(super) params: Parameters,
    pub(super) cpu: Cpu<Sally>,
    pub(super) antic: Antic,
    pub(super) pokey: Pokey,
    pub(super) gtia: Gtia,
    pub(super) board: BoardState,
    pub(super) video: super::video::GtiaVideoState,
    pub(super) audio: top_audio::a5200::Mixer,
    pub(super) dram: MemBlock,
    pub(super) cart: Cartridge,
    pub(super) bios: Box<[u8]>,
    #[cfg(test)]
    pub(super) probe: Pins,
}

/// Test capture of the pins already emitted at the current cut.
#[cfg(test)]
#[derive(Default)]
pub(super) struct Pins {
    pub(super) slot: Option<top_antic::SlotStart>,
    pub(super) pm: Option<top_antic::PmDelivery>,
    pub(super) an: u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Select {
    Dram,
    Cart,
    Gtia,
    Antic,
    Pokey,
    Bios,
    Undriven,
}

pub(super) const fn select(address: u16) -> Select {
    match address {
        0x0000..=0x3fff => Select::Dram,
        0x4000..=0xbfff => Select::Cart,
        0xc000..=0xcfff => Select::Gtia,
        0xd400..=0xd4ff => Select::Antic,
        0xe800..=0xefff => Select::Pokey,
        0xf000..=0xffff => Select::Bios,
        _ => Select::Undriven,
    }
}

impl Machine {
    #[inline]
    pub(super) fn read_selected(&mut self, selected: Select, address: u16) -> Option<u8> {
        match selected {
            Select::Cart => self.cart.read(address),
            selected => self.peek_selected(selected, address),
        }
    }

    pub(super) fn bus_peek(&self, address: u16) -> Option<u8> {
        self.peek_selected(select(address), address)
    }

    #[inline]
    fn peek_selected(&self, selected: Select, address: u16) -> Option<u8> {
        let [lo, _] = address.to_le_bytes();
        match selected {
            Select::Dram => self.dram.get(usize::from(address)),
            Select::Cart => self.cart.peek(address),
            Select::Gtia => Some(self.gtia.read(address)),
            Select::Antic => Some(self.antic.read(address)),
            Select::Pokey => Some(self.pokey.read(lo & 0x0f)),
            Select::Bios => self
                .bios
                .get(usize::from(address) & (BIOS_LEN - 1))
                .copied(),
            Select::Undriven => None,
        }
    }

    #[cfg(test)]
    pub(super) fn bus_write(&mut self, address: u16, value: u8) {
        self.write_selected(select(address), address, value);
    }

    pub(super) fn write_selected(&mut self, selected: Select, address: u16, value: u8) {
        let [lo, _] = address.to_le_bytes();
        match selected {
            Select::Dram => {
                let written = self.dram.set(usize::from(address), value);
                debug_assert!(written);
            }
            Select::Gtia => self.gtia_write(address, value),
            Select::Antic => self.antic.write(address, value),
            Select::Pokey => self.pokey.write(lo & 0x0f, value),
            Select::Cart => self.cart.write(address, value),
            Select::Bios | Select::Undriven => (),
        }
    }

    pub(super) fn clock_pokey(&mut self) {
        let port = usize::from(self.board.consol.unwrap_or(0) & 3)
            & (self.params.config.model.ports() - 1);
        let pad = self.board.pads[port];
        let input_clock = self.pokey.half_clock() & 1 != 0;
        self.pokey.clock_half(|code| {
            let key = (code >> 1) & 15;
            (
                key != 0 && pad.keys & (1 << (15 - key)) != 0,
                pad.upper_fire,
            )
        });
        if input_clock {
            self.settle_pots();
        }
    }
}

impl System<A5200> {
    /// Cold start with a normalized linear cartridge and explicit firmware.
    ///
    /// # Errors
    /// Rejects missing or invalid stock firmware, bad fixed geometry and invalid state layouts.
    pub fn a5200_power_on(
        config: Config,
        scheme: Scheme,
        cart: &[u8],
        role: FirmwareRole,
        firmware: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, Error> {
        let bios = match (role, firmware) {
            (FirmwareRole::Open, None) => &super::OPEN_BIOS,
            (FirmwareRole::Open, Some(_)) => return Err(Error::UnexpectedOpenFirmware),
            (_, bios) => bios.ok_or(Error::MissingFirmware)?,
        };
        if bios.len() != BIOS_LEN {
            return Err(Error::FirmwareLength);
        }
        if role == FirmwareRole::Stock && !STOCK_BIOS.contains(&Sha1::digest(bios).into()) {
            return Err(Error::UnknownStockFirmware);
        }
        let mut cart = Cartridge::new(scheme, cart.into()).map_err(Error::Cartridge)?;
        cart.power_on();
        let params = Parameters::new(config, &cart, role, bios);
        let power = config.power;
        let mut dram = MemBlock::new(DRAM, MemClass::Volatile, DRAM_LEN);
        for offset in 0..DRAM_LEN {
            let byte = cold_dram(power, offset);
            let written = dram.set(offset, byte);
            debug_assert!(written);
        }
        let scalar = |offset| power.byte([1, 0, 0, 0], 2, 1, offset);
        let mut cpu = Cpu::new(Registers {
            pc: u16::from_le_bytes([scalar(0), scalar(1)]),
            a: scalar(2),
            x: scalar(3),
            y: scalar(4),
            s: scalar(5),
            p: scalar(6),
        });
        cpu.reset(true);
        cpu.reset(false);
        let mut pokey = Pokey::new();
        pokey.set_serial_inputs(true, false);
        let bus = power.byte(DRAM.path, 2, 1, 0);
        let board = BoardState {
            cpu_bus: bus,
            shared_bus: bus,
            ..BoardState::COLD
        };
        let identity = params.machine_identity();
        let mut machine = Machine {
            params,
            dram,
            cpu,
            antic: Antic::new(Timing::ntsc(NTSC_SYNC)),
            pokey,
            gtia: Gtia::power_on(NTSC_GTIA),
            board,
            video: super::video::GtiaVideoState::POWER_ON,
            audio: top_audio::a5200::Mixer::POWER_ON,
            #[cfg(test)]
            probe: Pins::default(),
            cart,
            bios: bios.into(),
        };
        // A Trak-Ball ramps from the first input clock.
        machine.drive_pots(0);
        let mut machine = Synced::new(machine, instance, &identity).map_err(Error::State)?;
        machine.set_cut(Time::md(0));
        Ok(Self::new(machine))
    }

    /// Queue a host input on the NTSC grid in acceptance order at equal ticks.
    ///
    /// A pot keeps the old drive up to the timestamp and the new one from
    /// there. A key or trigger change is visible to a scan at that tick.
    ///
    /// # Errors
    /// Rejects past or foreign ticks, a jack without a device for the input,
    /// an axis position its device cannot produce, reserved bits and a full
    /// queue.
    pub fn a5200_input(&mut self, at: Option<Time>, input: Input) -> Result<(), Error> {
        let cut = self.cut();
        let time = at.unwrap_or(cut);
        if time.domain != DOMAIN || time.edge < cut.edge || time.edge > u64::MAX - SLOT_TICKS {
            return Err(Error::InputTime);
        }
        let machine = &mut self.machine.sys;
        let config = machine.params.config;
        let accepted = match input {
            Input::Controller(pad) => {
                let device = config.device(usize::from(pad.port));
                device != Device::Disconnected
                    && device.produces(pad.axes)
                    && pad.keys & 0x8000 == 0
            }
            Input::Trackball { port, .. } => config.device(usize::from(port)) == Device::Trackball,
            Input::WarmReset => true,
        };
        if !accepted {
            return Err(Error::ControllerPort);
        }
        machine
            .board
            .push_input(StampedInput::new(time.edge, input))?;
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }

    /// Admit a host CX53 report with fire levels atomically. The returned
    /// controller record carries the keypad levels already scheduled at that
    /// tick. A zero delta releases held motion.
    ///
    /// # Errors
    /// Rejects an invalid timestamp, a non-CX53 jack or a full queue.
    pub fn a5200_trackball_report(
        &mut self,
        at: Time,
        port: u8,
        delta: [i16; 2],
        fire: [bool; 2],
    ) -> Result<Controller, Error> {
        let cut = self.cut();
        if at.domain != DOMAIN || at.edge < cut.edge || at.edge > u64::MAX - SLOT_TICKS {
            return Err(Error::InputTime);
        }
        let machine = &mut self.machine.sys;
        if machine.params.config.device(usize::from(port)) != Device::Trackball {
            return Err(Error::ControllerPort);
        }
        let board = &mut machine.board;
        if board.queue.len() - usize::from(board.queue_len) < 2 {
            return Err(Error::QueueFull);
        }
        let prior = board.controller_at(at.edge, port);
        let pad = Controller {
            port,
            axes: prior.axes,
            keys: prior.keys,
            lower_fire: fire[0],
            upper_fire: fire[1],
        };
        board.push_input(StampedInput::new(at.edge, Input::Controller(pad)))?;
        board.push_input(StampedInput::new(at.edge, Input::Trackball { port, delta }))?;
        self.debug_admissions = self.debug_admissions.wrapping_add(2);
        Ok(pad)
    }

    /// Replace the session's bank-aware cartridge overlays.
    pub fn a5200_replace_rom_patches(
        &mut self,
        writes: impl IntoIterator<Item = (u16, u8, u8)>,
    ) -> bool {
        self.machine.sys.cart.replace_patches(writes)
    }

    /// Write a byte to physical DRAM using the snapshot page barrier.
    pub fn a5200_write_dram(&mut self, address: u16, value: u8) -> bool {
        self.machine.sys.dram.set(usize::from(address), value)
    }

    #[must_use]
    pub fn a5200_dram(&self) -> &[u8] {
        self.machine.sys.dram.bytes()
    }

    #[must_use]
    pub fn a5200_device(&self, port: u8) -> Device {
        self.machine.sys.params.config.device(usize::from(port))
    }

    /// A side-effect-free inspect read using the CPU bus retain latch.
    /// The execution pass settles all pending chip clocks before returning.
    #[must_use]
    pub fn a5200_peek(&self, address: u16) -> u8 {
        let machine = &self.machine.sys;
        if select(address) == Select::Antic && address & 0x0f == 0x0b {
            return machine.antic.vcount_at(self.a5200_beam());
        }
        machine.bus_peek(address).unwrap_or(machine.board.cpu_bus)
    }

    #[must_use]
    pub fn a5200_registers(&self) -> Registers {
        self.machine.sys.cpu.registers()
    }
}
