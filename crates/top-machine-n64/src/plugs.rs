// SPDX-License-Identifier: MPL-2.0
//! What is plugged into the console: the cartridge, the controllers and their
//! paks (crate note 12).

use alloc::boxed::Box;

use sha2::{Digest, Sha256};
use top_bus::DevicePath;
use top_core::gb::cart::GbCart;
use top_joybus::{
    Answer, CONTROLLER_PAK_BYTES, CartridgeSlot, Clock, Command, Connector, Controller,
    ControllerPak, MAX_CONTROLLER_PAK_BANKS, Pak as JoybusPak, Reply, Request, RumblePak,
    TransferPak,
};
use top_n64::cartridge::{Chips, SaveKind, Slot};
use top_n64::pi::CartridgeBus;
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};
use top_time::civil::CivilTime;

/// Controller ports.
pub(crate) const PORTS: usize = 4;
/// Joybus channel of the cartridge.
const CARTRIDGE_CHANNEL: usize = 4;
/// Socket number of the connector in a controller.
pub const CONNECTOR: u8 = 1;

/// A pak for the connector of a controller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pak<'a> {
    /// A Controller Pak with these contents (1 to [`MAX_CONTROLLER_PAK_BANKS`]
    /// banks of [`CONTROLLER_PAK_BYTES`]).
    Memory(&'a [u8]),
    Rumble,
}

/// The path names no socket of this console, or nothing is there that takes
/// what was asked.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PathError;

/// The saved kind of a pak.
mod kind {
    pub const NONE: u8 = 0;
    pub const MEMORY: u8 = 1;
    pub const RUMBLE: u8 = 2;
}

/// The state of a connector without the bytes of a Controller Pak.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct PakState {
    /// See [`kind`].
    #[id(1)]
    kind: u8,
    #[id(2)]
    rumble: RumblePak,
    #[id(3)]
    pak: ControllerPak,
}

impl Default for PakState {
    fn default() -> Self {
        Self::blank()
    }
}

impl PakState {
    /// The value before anything has happened.
    fn blank() -> Self {
        Self {
            kind: 0,
            rumble: RumblePak::default(),
            pak: ControllerPak::default(),
        }
    }
}

impl PakState {
    pub(crate) const fn is_valid(self) -> bool {
        self.kind <= kind::RUMBLE
    }

    pub(crate) const fn has_pak(self) -> bool {
        self.kind != kind::NONE
    }

    pub(crate) const fn motor(self) -> Option<bool> {
        if self.kind == kind::RUMBLE {
            Some(self.rumble.motor)
        } else {
            None
        }
    }
}

/// Everything that the player can take out.
pub(crate) struct Plugs {
    pub rom: Box<[u8]>,
    pub kind: SaveKind,
    pub chips: Chips,
    pub save: MemBlock,
    pub clock_present: bool,
    pub clock: Clock,
    /// RCP cycles accumulated toward the next whole second of [`Self::clock`].
    pub clock_cycles: u32,
    /// Tick up to which [`Self::clock`] has been caught up.
    pub clock_time: u64,
    pub controllers: [Option<Controller>; PORTS],
    pub paks: [PakState; PORTS],
    pub pak_memory: [MemBlock; PORTS],
    pub transfers: [TransferSlot; PORTS],
}

/// The kernel fixes block geometry at power-on. Reserve the largest supported
/// cartridge (MBC6 SRAM, flash and hidden bytes) per connector. Unused pages
/// stay zero and take no page payload in a file.
const TRANSFER_BYTES: usize = 0x8000 + 0x10_0000 + 256;

pub(crate) struct TransferSlot {
    pub pak: Option<TransferPak>,
    pub unit: Option<[u8; 32]>,
    pub identity: Option<[u8; 32]>,
    pub cart: Option<Box<GbCart>>,
    pub memory: MemBlock,
}

impl TransferSlot {
    fn new(port: usize) -> Self {
        let id = MemId {
            path: [8, u8::try_from(port + 1).unwrap_or(1), 2, 0],
            key: 1,
        };
        Self {
            pak: None,
            unit: None,
            identity: None,
            cart: None,
            memory: MemBlock::new(id, MemClass::Durable, TRANSFER_BYTES),
        }
    }

    fn remove(&mut self) -> Option<Box<GbCart>> {
        self.pak = None;
        self.unit = None;
        self.identity = None;
        let _ = self.memory.fill(0, self.memory.len(), 0);
        self.cart.take()
    }

    fn mount(&mut self, cart: Option<Box<GbCart>>, unit: Option<[u8; 32]>) {
        self.remove();
        self.pak = Some(TransferPak::new());
        self.unit = unit;
        self.identity = cart.as_ref().map(|cart| {
            let config = cart.config();
            let mut hash = Sha256::new();
            hash.update([
                config.mapper as u8,
                u8::from(config.battery),
                u8::from(config.menu_at_start),
            ]);
            hash.update((config.ram_bytes as u64).to_be_bytes());
            hash.update(cart.rom());
            hash.finalize().into()
        });
        self.cart = cart;
        self.sync_memory();
    }

    /// The Joybus adapter is the only writer between mount and restore.
    fn sync_memory(&mut self) {
        if let Some(ram) = self.cart.as_ref().and_then(|cart| cart.ram_block()) {
            let copied = self.memory.write(0, ram.bytes());
            debug_assert!(copied);
        }
    }

    fn keep(&mut self, before: &Self) -> Result<(), StateError> {
        if before.pak.is_none() {
            return Ok(());
        }
        let cart = if let Some(old) = &before.cart {
            let mut cart = Box::new(
                GbCart::with_config(old.config(), old.rom().into(), None, self.memory.id())
                    .map_err(|_| StateError::Layout)?,
            );
            if let Some(block) = cart.ram_block_mut() {
                let _ = block.write(0, &before.memory.bytes()[..block.len()]);
            }
            cart.restore(&old.scalars())?;
            cart.reset();
            Some(cart)
        } else {
            None
        };
        self.mount(cart, before.unit);
        Ok(())
    }
}

/// Adapts a Game Boy [`GbCart`] to the Transfer Pak's 64 KiB cartridge bus.
struct GbCartWindow<'a>(&'a mut GbCart);

impl CartridgeSlot for GbCartWindow<'_> {
    fn read(&mut self, address: u16) -> u8 {
        match address {
            0x0000..=0x7fff => self.0.read_rom(address),
            0xa000..=0xbfff => self.0.read_ram(address, 0xff),
            _ => 0xff,
        }
    }

    fn write(&mut self, address: u16, value: u8) {
        match address {
            0x0000..=0x7fff => self.0.write_rom(address, value),
            0xa000..=0xbfff => self.0.write_ram(address, value),
            _ => {}
        }
    }
}

/// Adapts a [`TransferPak`] and optional [`GbCart`] to [`top_joybus::Pak`].
struct TransferPort<'a> {
    pak: &'a mut TransferPak,
    cart: Option<&'a mut GbCart>,
}

impl JoybusPak for TransferPort<'_> {
    fn read(&mut self, address: u16, data: &mut [u8]) {
        if let Some(cart) = self.cart.as_mut() {
            let mut window = GbCartWindow(cart);
            self.pak.read(address, data, Some(&mut window));
        } else {
            self.pak.read(address, data, None::<&mut GbCartWindow<'_>>);
        }
    }

    fn write(&mut self, address: u16, data: &[u8]) {
        if let Some(cart) = self.cart.as_mut() {
            let mut window = GbCartWindow(cart);
            self.pak.write(address, data, Some(&mut window));
        } else {
            self.pak.write(address, data, None::<&mut GbCartWindow<'_>>);
        }
    }
}

/// Runs `op` on all bytes of a block, which may be empty.
fn with_block<T>(block: &mut MemBlock, op: impl FnOnce(&mut [u8]) -> T) -> Option<T> {
    let mut result = None;
    let updated = block.update(0, block.len(), |bytes| result = Some(op(bytes)));
    debug_assert!(updated, "the range is the whole block");
    result
}

impl Plugs {
    pub(crate) fn new(
        rom: Box<[u8]>,
        kind: SaveKind,
        pak_banks: [u8; PORTS],
        clock_present: bool,
        clock_start: CivilTime,
        clock_away: Option<u64>,
    ) -> Self {
        let save = MemId {
            path: [7, 1, 0, 0],
            key: 1,
        };
        let mut save = MemBlock::new(save, MemClass::Durable, kind.bytes());
        // An erased chip.
        let _ = with_block(&mut save, |bytes| bytes.fill(0xff));
        let mut clock = Clock::default();
        if clock_present {
            clock.set_date(clock_start);
            if let Some(away) = clock_away {
                clock.advance(away);
            }
        }
        let pak_memory = core::array::from_fn(|index| {
            let banks = usize::from(pak_banks[index]).clamp(1, MAX_CONTROLLER_PAK_BANKS);
            let port = u8::try_from(index + 1).unwrap_or(1);
            let id = MemId {
                path: [8, port, 1, 0],
                key: 1,
            };
            MemBlock::new(id, MemClass::Durable, banks * CONTROLLER_PAK_BYTES)
        });
        Self {
            rom,
            kind,
            chips: Chips::new(kind),
            save,
            clock_present,
            clock,
            clock_cycles: 0,
            clock_time: 0,
            controllers: [None; PORTS],
            paks: [PakState::default(); PORTS],
            pak_memory,
            transfers: core::array::from_fn(TransferSlot::new),
        }
    }

    /// Number of 32 KiB banks allocated for each port's Controller Pak.
    pub(crate) fn pak_banks(&self) -> [u8; PORTS] {
        core::array::from_fn(|port| {
            let banks = self.pak_memory[port].len() / CONTROLLER_PAK_BYTES;
            u8::try_from(banks).unwrap_or(1)
        })
    }

    /// The port of a path to a controller.
    pub(crate) fn port(path: DevicePath) -> Result<usize, PathError> {
        let port = usize::try_from(path.port).map_err(|_| PathError)?;
        if port < PORTS && path.sockets == [0; 3] {
            Ok(port)
        } else {
            Err(PathError)
        }
    }

    /// The port of a path to the connector of a controller.
    pub(crate) fn connector(path: DevicePath) -> Result<usize, PathError> {
        if path.sockets == [CONNECTOR, 0, 0] {
            Self::port(DevicePath::port(path.port))
        } else {
            Err(PathError)
        }
    }

    /// Plugs a pak into the controller in a port, or takes it out.
    pub(crate) fn set_pak(&mut self, port: usize, pak: Option<Pak<'_>>) -> Result<(), PathError> {
        let expected = self.pak_memory[port].len();
        if matches!(pak, Some(Pak::Memory(contents)) if contents.len() != expected) {
            return Err(PathError);
        }
        let controller = self.controllers[port].as_mut().ok_or(PathError)?;
        controller.set_pak(pak.is_some());
        let (kind, contents) = match pak {
            None => (kind::NONE, None),
            Some(Pak::Memory(contents)) => (kind::MEMORY, Some(contents)),
            Some(Pak::Rumble) => (kind::RUMBLE, None),
        };
        self.transfers[port].remove();
        self.paks[port] = PakState {
            kind,
            rumble: RumblePak::default(),
            pak: ControllerPak::default(),
        };
        let _ = with_block(&mut self.pak_memory[port], |bytes| match contents {
            Some(contents) => bytes.copy_from_slice(contents),
            None => bytes.fill(0),
        });
        Ok(())
    }

    /// Mounts a Transfer Pak (with or without a Game Boy cartridge) in the
    /// controller in `port`. Call [`Self::set_pak`] with `None` to remove it.
    pub(crate) fn set_transfer_pak(
        &mut self,
        port: usize,
        cart: Option<GbCart>,
        unit: Option<[u8; 32]>,
    ) -> Result<(), PathError> {
        if cart
            .as_ref()
            .and_then(GbCart::ram_block)
            .is_some_and(|block| block.len() > TRANSFER_BYTES)
        {
            return Err(PathError);
        }
        let controller = self.controllers[port].as_mut().ok_or(PathError)?;
        controller.set_pak(true);
        self.paks[port] = PakState::default();
        let _ = with_block(&mut self.pak_memory[port], |bytes| bytes.fill(0));
        self.transfers[port].mount(cart.map(Box::new), unit);
        Ok(())
    }

    /// Whether a Transfer Pak is mounted in `port`.
    pub(crate) const fn has_transfer_pak(&self, port: usize) -> bool {
        self.transfers[port].pak.is_some()
    }

    /// The Game Boy cartridge mounted inside the Transfer Pak in `port`, if any.
    pub(crate) fn transfer_pak_cartridge(&self, port: usize) -> Option<&GbCart> {
        self.transfers[port].cart.as_deref()
    }

    /// Unmounts the Transfer Pak in `port` (if any) and returns its Game Boy
    /// cartridge so the host can retain any RAM written through the pak.
    pub(crate) fn take_transfer_pak(&mut self, port: usize) -> Result<Option<GbCart>, PathError> {
        if !self.has_transfer_pak(port) {
            return Ok(None);
        }
        let controller = self.controllers[port].as_mut().ok_or(PathError)?;
        controller.set_pak(false);
        Ok(self.transfers[port].remove().map(|cart| *cart))
    }

    /// Plugs in what another console has in its controller ports and keeps the
    /// battery-backed cartridge clock. The controllers, Rumble Paks and bank
    /// registers lose their power, including those of a Transfer Pak.
    pub(crate) fn keep(&mut self, before: &Self) -> Result<(), StateError> {
        if self.clock_present && before.clock_present {
            self.clock = before.clock;
            self.clock_cycles = before.clock_cycles;
            self.clock_time = 0;
        }
        for (port, controller) in before.controllers.iter().enumerate() {
            self.controllers[port] = controller.map(|before_ctrl| {
                let mut controller = Controller {
                    buttons: before_ctrl.buttons,
                    stick_x: before_ctrl.stick_x,
                    stick_y: before_ctrl.stick_y,
                    ..Controller::default()
                };
                controller.set_pak(before_ctrl.pak_present);
                controller
            });
            self.paks[port] = PakState {
                kind: before.paks[port].kind,
                rumble: RumblePak::default(),
                pak: ControllerPak::default(),
            };
            self.transfers[port].keep(&before.transfers[port])?;
            let _ = self.pak_memory[port].write(0, before.pak_memory[port].bytes());
        }
        Ok(())
    }

    /// The bytes of the Controller Pak in a port, if there is one.
    pub(crate) fn pak_bytes(&self, port: usize) -> Option<&[u8]> {
        (self.paks[port].kind == kind::MEMORY).then(|| self.pak_memory[port].bytes())
    }

    /// Answers on the joybus.
    pub(crate) fn answer(
        &mut self,
        channel: usize,
        request: Request<'_>,
        reply: &mut Reply,
    ) -> Answer {
        if channel == CARTRIDGE_CHANNEL {
            let (kind, chips) = (self.kind, &mut self.chips);
            let clock = self.clock_present.then_some(&mut self.clock);
            return with_block(&mut self.save, |save| {
                Slot {
                    rom: &[],
                    kind,
                    save,
                    chips,
                    clock,
                }
                .answer(request, reply)
            })
            .unwrap_or(Answer::NoDevice);
        }
        let Some(Some(controller)) = self.controllers.get_mut(channel) else {
            return Answer::NoDevice;
        };
        let Request::Command(sent) = request else {
            controller.recentre();
            return Answer::Silent;
        };
        let slot = &mut self.transfers[channel];
        let length = if let Some(pak) = &mut slot.pak {
            let mut port = TransferPort {
                pak,
                cart: slot.cart.as_deref_mut(),
            };
            let length = controller.answer(sent, reply, &mut port);
            if sent.first().copied().and_then(Command::decode) == Some(Command::WritePak) {
                slot.sync_memory();
            }
            length
        } else {
            let state = &mut self.paks[channel];
            let uses_pak = matches!(
                sent.first().copied().and_then(Command::decode),
                Some(Command::ReadPak | Command::WritePak)
            );
            match state.kind {
                kind::MEMORY if uses_pak => with_block(&mut self.pak_memory[channel], |bytes| {
                    controller.answer(sent, reply, &mut Connector::Memory(&mut state.pak, bytes))
                })
                .flatten(),
                kind::RUMBLE => {
                    controller.answer(sent, reply, &mut Connector::Rumble(&mut state.rumble))
                }
                _ => controller.answer(sent, reply, &mut Connector::Empty),
            }
        };
        length.into()
    }

    /// The cartridge without its save bytes.
    fn slot(&mut self) -> Slot<'_> {
        Slot {
            rom: &self.rom,
            kind: self.kind,
            save: &mut [],
            chips: &mut self.chips,
            clock: None,
        }
    }

    /// Runs `op` on the cartridge with its save bytes.
    fn with_save<T>(&mut self, op: impl FnOnce(&mut Slot<'_>) -> T) -> Option<T> {
        let (rom, kind, chips) = (&self.rom, self.kind, &mut self.chips);
        with_block(&mut self.save, |save| {
            op(&mut Slot {
                rom,
                kind,
                save,
                chips,
                clock: None,
            })
        })
    }

    const fn reaches_save(address: u32) -> bool {
        matches!(address >> 24, 0x08..=0x0f)
    }
}

impl CartridgeBus for Plugs {
    fn latch(&mut self, address: u32) {
        self.slot().latch(address);
    }

    fn read(&mut self, address: u32) -> u16 {
        let saved = if Self::reaches_save(address) {
            self.with_save(|slot| slot.read(address))
        } else {
            None
        };
        saved.unwrap_or_else(|| self.slot().read(address))
    }

    fn write(&mut self, address: u32, value: u16) {
        if Self::reaches_save(address) {
            let _ = self.with_save(|slot| slot.write(address, value));
        }
    }
}
