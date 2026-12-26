// SPDX-License-Identifier: MPL-2.0

use alloc::boxed::Box;
use core::num::NonZeroU64;

use sha1::{Digest, Sha1};
use top_6502::{Cpu, Registers, Sally};
pub(super) use top_a5200::board::{BIOS_LEN, Select, select};
pub use top_a5200::board::{Config, FirmwareRole, Model};
use top_a5200::board::{DRAM_LEN, STOCK_BIOS, cold_dram};
use top_antic::{Antic, Timing};
use top_cart::a5200::{Cartridge, CartridgeError, Scheme};
use top_gtia::Gtia;
use top_pokey::Pokey;
use top_state::{MemBlock, MemClass, MemId, PAGE, StateError, Synced};
use top_time::Time;

use super::controller::Device;
use super::gtia::NTSC_GTIA;
use super::owner::KEY;
use super::state::{BoardState, Parameters, StampedInput};
use super::{A5200, A5200Ext, A5200RunExt, Controller, DOMAIN, SLOT_TICKS};
use crate::System;

pub(super) const DRAM: MemId = MemId {
    path: [0; 4],
    key: 1,
};
// Nominal three-line sync interval. See U-1959 for the unresolved board edges.
pub(super) const NTSC_SYNC: core::ops::Range<u16> = 251..254;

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
    pub(super) memory_dma: usize,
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

impl A5200 {
    /// Cold start with a normalized linear cartridge and explicit firmware.
    ///
    /// # Errors
    /// Rejects missing or invalid stock firmware, bad fixed geometry and invalid state layouts.
    pub fn power_on(
        config: Config,
        scheme: Scheme,
        cart: &[u8],
        role: FirmwareRole,
        firmware: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, Error> {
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
        let board = BoardState::power_on(bus);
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
        Ok(System::from_synced(machine))
    }
}

impl Machine {
    /// Validate and queue a host input. A refusal leaves the queue unchanged.
    fn submit_input(&mut self, cut: Time, at: Option<Time>, input: Input) -> Result<(), Error> {
        let time = at.unwrap_or(cut);
        if time.domain != DOMAIN || time.edge < cut.edge || time.edge > u64::MAX - SLOT_TICKS {
            return Err(Error::InputTime);
        }
        let config = self.params.config;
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
        self.board.push_input(StampedInput::new(time.edge, input))
    }

    /// Queue the fire levels of a CX53 report once its motion also has room.
    fn submit_trackball_fire(
        &mut self,
        cut: Time,
        at: Time,
        port: u8,
        fire: [bool; 2],
    ) -> Result<Controller, Error> {
        if at.domain != DOMAIN || at.edge < cut.edge || at.edge > u64::MAX - SLOT_TICKS {
            return Err(Error::InputTime);
        }
        if self.params.config.device(usize::from(port)) != Device::Trackball {
            return Err(Error::ControllerPort);
        }
        let board = &mut self.board;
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
        Ok(pad)
    }
}

impl A5200Ext for System<A5200> {
    fn a5200_power_on(
        config: Config,
        scheme: Scheme,
        cart: &[u8],
        role: FirmwareRole,
        firmware: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, Error> {
        A5200::power_on(config, scheme, cart, role, firmware, instance)
    }

    fn a5200_input(&mut self, at: Option<Time>, input: Input) -> Result<(), Error> {
        let cut = self.cut();
        self.access(&KEY)
            .admit_with(Error::State, |machine| machine.submit_input(cut, at, input))
    }

    fn a5200_trackball_report(
        &mut self,
        at: Time,
        port: u8,
        delta: [i16; 2],
        fire: [bool; 2],
    ) -> Result<Controller, Error> {
        let cut = self.cut();
        let mut access = self.access(&KEY);
        // A report is two queued inputs and counts as two admissions. The
        // first refuses the report unless the queue has room for both.
        let pad = access.admit_with(Error::State, |machine| {
            machine.submit_trackball_fire(cut, at, port, fire)
        })?;
        access.admit_with(Error::State, |machine| {
            machine
                .board
                .push_input(StampedInput::new(at.edge, Input::Trackball { port, delta }))
        })?;
        Ok(pad)
    }

    fn a5200_replace_rom_patches(
        &mut self,
        writes: impl IntoIterator<Item = (u16, u8, u8)>,
    ) -> bool {
        // The overlays belong to the host and are not machine state.
        self.access(&KEY)
            .with_auxiliary(|machine| machine.cart.replace_patches(writes))
    }

    fn a5200_write_dram(&mut self, address: u16, value: u8) -> bool {
        // A recurring host patch, so it keeps the debugger's history.
        let offset = usize::from(address);
        let start = offset - offset % PAGE;
        let mut page = [0; PAGE];
        let Some(current) = self.a5200_dram().get(start..start + PAGE) else {
            return false;
        };
        page.copy_from_slice(current);
        page[offset - start] = value;
        self.access(&KEY)
            .patch_page(DRAM, start / PAGE, &page)
            .is_ok()
    }

    fn a5200_dram(&self) -> &[u8] {
        self.machine().dram.bytes()
    }

    fn a5200_device(&self, port: u8) -> Device {
        self.machine().params.config.device(usize::from(port))
    }

    fn a5200_controller(&self, port: u8) -> Controller {
        let pad = self.machine().board.controller_at(self.cut().edge, port);
        Controller {
            port,
            axes: pad.axes,
            keys: pad.keys,
            lower_fire: pad.lower_fire,
            upper_fire: pad.upper_fire,
        }
    }

    fn a5200_peek(&self, address: u16) -> u8 {
        let machine = self.machine();
        if select(address) == Select::Antic && address & 0x0f == 0x0b {
            return machine.antic.vcount_at(self.a5200_beam());
        }
        machine.bus_peek(address).unwrap_or(machine.board.cpu_bus)
    }

    fn a5200_registers(&self) -> Registers {
        self.machine().cpu.registers()
    }
}
