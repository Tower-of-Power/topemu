// SPDX-License-Identifier: MPL-2.0
//! What is in the slot: ROM, mapper registers, save RAM or serial EEPROM.
//!
//! The mapper chips and the footer are specified in `top_wswan::cart`, the
//! EEPROM interface in `top_wswan::eeprom`, the clock in `top_wswan::rtc` and
//! the flash in `top_wswan::flash`. A Bandai 2001 answers ports `0xC0-0xC3`,
//! `0xC4-0xC8` with an EEPROM, and `0xCF`. The clock port, the ROM in the
//! save window, the wide bank registers and the output pins are on the 2003
//! only. The KARNAK ports are not connected yet (plan ticket CART6).

use alloc::boxed::Box;

use top_state::{MemBlock, MemClass, MemId, Pod};
use top_wswan::{
    cart::{Banks, Footer, Mapper, SaveType},
    eeprom::{self, Part},
    flash::{self, Flash},
    map::port,
    rtc::{Interface, new_clock},
};

/// Smallest image that can start: one 64 KiB bank.
pub const SMALLEST_ROM: usize = 0x1_0000;

/// Paths of the save memory and of the flash in a state (ADR-0051 §3).
pub(crate) const SAVE_PATH: [u8; 4] = [8, 1, 0, 0];
pub(crate) const FLASH_PATH: [u8; 4] = [8, 3, 0, 0];

pub(crate) const fn memory_id(path: [u8; 4]) -> MemId {
    MemId { path, key: 1 }
}

/// The image has fewer than [`SMALLEST_ROM`] bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageTooSmall;

/// A serial EEPROM behind its five ports: data, command, control.
pub struct SerialEeprom {
    pub(crate) latches: Latches,
    internal: bool,
    /// Content, two bytes per word, low byte first.
    pub memory: MemBlock,
}

/// What the ports of a [`SerialEeprom`] hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(crate) struct Latches {
    #[id(1)]
    pub(crate) port: eeprom::Port,
    /// Data word as last written.
    #[id(2)]
    data: u16,
}

impl Default for Latches {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl Latches {
    /// The part at rest and the data word at zero.
    pub(crate) const POWER_ON: Self = Self {
        port: eeprom::Port::new(),
        data: 0,
    };
}

impl SerialEeprom {
    /// `internal` is the console's own part.
    #[must_use]
    pub const fn new(port: eeprom::Port, internal: bool, memory: MemBlock) -> Self {
        Self {
            latches: Latches { port, data: 0 },
            internal,
            memory,
        }
    }

    /// Port-side state without side effects.
    #[must_use]
    pub const fn port(&self) -> &eeprom::Port {
        &self.latches.port
    }

    /// Reads port `offset` (0..=4) of the interface.
    #[must_use]
    pub const fn read(&self, offset: u8) -> u8 {
        let port = &self.latches.port;
        match offset {
            0 => port.read_data() as u8,
            1 => (port.read_data() >> 8) as u8,
            2 => port.command() as u8,
            3 => (port.command() >> 8) as u8,
            _ => port.status(self.internal),
        }
    }

    /// Writes port `offset` (0..=4). `part` gives the command format.
    pub fn write(&mut self, offset: u8, value: u8, part: Part) {
        let replace = |word: u16| {
            let mut bytes = word.to_le_bytes();
            bytes[usize::from(offset & 1)] = value;
            u16::from_le_bytes(bytes)
        };
        let Latches { port, data } = &mut self.latches;
        match offset {
            0 | 1 => {
                *data = replace(*data);
                port.write_data(*data);
            }
            2 | 3 => port.write_command(replace(port.command())),
            _ => {
                let bytes = self.memory.len();
                let stored = self.memory.update(0, bytes, |memory| {
                    port.write_control(value, self.internal, part, memory);
                });
                debug_assert!(stored);
            }
        }
    }
}

/// A cartridge.
pub struct Cartridge {
    rom: Box<[u8]>,
    pub mapper: Mapper,
    pub(crate) registers: MapperState,
    /// Battery-backed RAM, empty when the board has none.
    pub save: MemBlock,
    pub eeprom: Option<(Part, SerialEeprom)>,
    /// Ports `0xCA` and `0xCB`, used on a 2003 only.
    pub rtc: Interface,
    /// The flash and its content, which stands in for the ROM.
    pub(crate) flash: Option<(Flash, MemBlock)>,
    /// Processor clocks from power-on to the start of the current step.
    pub(crate) now: u64,
}

/// Registers of the mapper chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(crate) struct MapperState {
    #[id(1)]
    banks: Banks,
    /// Ports `0xCC` and `0xCD`: a one makes the pin an output, and its level.
    #[id(2)]
    pin_direction: u8,
    #[id(3)]
    pin_level: u8,
    /// Port `0xCE` bit 0: the save window shows the ROM.
    #[id(4)]
    rom_in_save_window: bool,
}

impl Default for MapperState {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl MapperState {
    /// Banks at their start values, every pin an input.
    pub(crate) const POWER_ON: Self = Self {
        banks: Banks::POWER_ON,
        pin_direction: 0,
        pin_level: 0,
        rom_in_save_window: false,
    };

    pub(crate) const fn valid(&self) -> bool {
        (self.pin_direction | self.pin_level) < 0x10
    }
}

impl Cartridge {
    /// The board the footer of an image describes. A save type the page does
    /// not list gives no save hardware, and an unlisted mapper the ports of a
    /// 2001. `single-source (Mesen2)`:
    /// `ref: Mesen2@b9fa69dd:Core/WS/WsConsole.cpp:35-72`.
    ///
    /// # Errors
    ///
    /// The image is too small to hold the reset vector's bank.
    pub fn from_rom(rom: Box<[u8]>) -> Result<Self, ImageTooSmall> {
        let footer = Footer::from_rom(&rom).ok_or(ImageTooSmall)?;
        if rom.len() < SMALLEST_ROM {
            return Err(ImageTooSmall);
        }
        let mapper = footer.mapper().unwrap_or(Mapper::Bandai2001);
        Ok(Self::new(rom, mapper, footer.save_type()))
    }

    /// A board with the parts given. Save memory starts cleared. A 2003 gets a
    /// clock chip whose battery is new; the footer does not tell the boards
    /// without one, which have no `rtc.clock`.
    #[must_use]
    pub fn new(rom: Box<[u8]>, mapper: Mapper, save: SaveType) -> Self {
        let cleared =
            |bytes: u32| MemBlock::new(memory_id(SAVE_PATH), MemClass::Durable, bytes as usize);
        let (ram, part) = match save {
            SaveType::None | SaveType::Unknown(_) => (0, None),
            SaveType::Ram { bytes } => (bytes, None),
            SaveType::Eeprom(part) => (0, Some(part)),
        };
        Self {
            rom,
            mapper,
            registers: MapperState::default(),
            save: cleared(ram),
            eeprom: part.map(|part| {
                let memory = cleared(part.bytes());
                (part, SerialEeprom::new(eeprom::Port::new(), false, memory))
            }),
            rtc: Interface::new((mapper == Mapper::Bandai2003).then(new_clock)),
            flash: None,
            now: 0,
        }
    }

    /// Raw cartridge memory, low byte first for serial EEPROM. Empty on a
    /// cartridge without memory, including one with only a clock.
    #[must_use]
    pub fn battery(&self) -> &[u8] {
        self.eeprom
            .as_ref()
            .map_or(&self.save, |(_, chip)| &chip.memory)
            .bytes()
    }

    /// Install a complete battery image before power-on. A mismatched length
    /// leaves the cartridge unchanged.
    pub fn load_battery(&mut self, bytes: &[u8]) -> bool {
        let memory = self
            .eeprom
            .as_mut()
            .map_or(&mut self.save, |(_, chip)| &mut chip.memory);
        bytes.len() == memory.len() && memory.write(0, bytes)
    }

    /// Makes the ROM the flash part of the development cartridge. Returns
    /// false, and changes nothing, unless the image has the size of the part.
    pub fn fit_flash(&mut self, protected: u16) -> bool {
        let fits = self.rom.len() == flash::BYTES;
        if fits {
            let content = MemBlock::media_backed(memory_id(FLASH_PATH), self.rom.clone());
            self.flash = Some((Flash::new(protected), content));
        }
        fits
    }

    /// The ROM image, or the content of the flash.
    #[must_use]
    pub fn rom(&self) -> &[u8] {
        match &self.flash {
            Some((_, content)) => content.bytes(),
            None => &self.rom,
        }
    }

    /// The image the cartridge was made from.
    pub(crate) fn image(&self) -> &[u8] {
        &self.rom
    }

    /// Lets `clocks` processor clocks pass.
    pub fn advance(&mut self, clocks: u32) {
        self.now += u64::from(clocks);
        if self.is_2003() {
            self.rtc.run(self.now);
        }
        if let Some((flash, content)) = &mut self.flash {
            flash.run(self.now, content);
        }
    }

    /// Level of the cartridge interrupt after the last [`Self::advance`].
    #[must_use]
    pub fn interrupt(&self) -> bool {
        self.is_2003() && self.rtc.interrupt(self.now)
    }

    fn rom_byte(&mut self, offset: usize, clock: u32) -> u8 {
        match &mut self.flash {
            Some((flash, content)) => {
                let time = self.now + u64::from(clock);
                flash.read(offset as u32, time, content)
            }
            None => self.rom[offset],
        }
    }

    /// The footer, if the image has one.
    #[must_use]
    pub fn footer(&self) -> Option<Footer> {
        Footer::from_rom(self.rom())
    }

    /// Byte of the ROM windows, `0x20000-0xFFFFF`. `clock` counts from the
    /// start of the processor step, here and below.
    pub fn read_rom(&mut self, address: u32, clock: u32) -> Option<u8> {
        self.registers
            .banks
            .rom_offset(self.rom.len(), address)
            .map(|offset| self.rom_byte(offset, clock))
    }

    /// Place in [`Self::rom`] of the 64 KiB of the ROM windows at `address`,
    /// when they are one piece of plain ROM.
    #[must_use]
    pub fn plain_rom(&self, address: u32) -> Option<usize> {
        const BANK: usize = 0x1_0000;
        let start = address & !(BANK as u32 - 1);
        if self.flash.is_some() || self.rom.len() % BANK != 0 {
            return None;
        }
        self.registers.banks.rom_offset(self.rom.len(), start)
    }

    /// Word at an even address of the ROM windows, low byte first.
    pub fn read_rom_word(&mut self, address: u32, clock: u32) -> [Option<u8>; 2] {
        // The bytes are neighbours in the image too, but for the edges of an
        // image of an odd size.
        if self
            .flash
            .as_ref()
            .is_none_or(|(flash, _)| flash.is_quiet())
            && let Some(offset) = self.registers.banks.rom_offset(self.rom.len(), address)
            && let Some(&[low, high]) = self.rom().get(offset..offset + 2)
        {
            return [Some(low), Some(high)];
        }
        [
            self.read_rom(address, clock),
            self.read_rom(address + 1, clock),
        ]
    }

    /// Byte of the save RAM window, `0x10000-0x1FFFF`.
    pub fn read_save(&mut self, address: u32, clock: u32) -> Option<u8> {
        if self.registers.rom_in_save_window {
            return self
                .registers
                .banks
                .rom_offset_in_save_window(self.rom.len(), address)
                .map(|offset| self.rom_byte(offset, clock));
        }
        self.registers
            .banks
            .ram_offset(self.save.len(), address)
            .and_then(|offset| self.save.get(offset))
    }

    pub fn write_save(&mut self, address: u32, value: u8, clock: u32) {
        if self.registers.rom_in_save_window {
            if let Some((flash, content)) = &mut self.flash
                && let Some(offset) = self
                    .registers
                    .banks
                    .rom_offset_in_save_window(self.rom.len(), address)
            {
                let time = self.now + u64::from(clock);
                flash.write(offset as u32, value, time, content);
            }
            return;
        }
        if let Some(offset) = self.registers.banks.ram_offset(self.save.len(), address) {
            let stored = self.save.set(offset, value);
            debug_assert!(stored);
        }
    }

    const fn is_2003(&self) -> bool {
        matches!(self.mapper, Mapper::Bandai2003)
    }

    /// Bank registers without side effects.
    #[must_use]
    pub const fn banks(&self) -> Banks {
        self.registers.banks
    }

    /// General-purpose output pin direction latch (port `0xCC`).
    #[must_use]
    pub const fn pin_direction(&self) -> u8 {
        self.registers.pin_direction
    }

    /// General-purpose output pin level latch (port `0xCD`).
    #[must_use]
    pub const fn pin_level(&self) -> u8 {
        self.registers.pin_level
    }

    /// Whether port `0xCE` bit 0 maps ROM/flash into the save window.
    #[must_use]
    pub const fn rom_in_save_window(&self) -> bool {
        self.registers.rom_in_save_window
    }

    /// Flash controller state, if the development flash part is fitted.
    #[must_use]
    pub const fn flash_state(&self) -> Option<Flash> {
        match self.flash {
            Some((flash, _)) => Some(flash),
            None => None,
        }
    }

    /// Byte of the ROM windows (`0x20000-0xFFFFF`) without side effects.
    /// On a flash development cartridge this reads the underlying flash
    /// array directly rather than toggling status or product-ID latches.
    #[must_use]
    pub fn peek_rom(&self, address: u32) -> Option<u8> {
        self.registers
            .banks
            .rom_offset(self.rom.len(), address)
            .and_then(|offset| self.rom().get(offset).copied())
    }

    /// Byte of the save RAM window (`0x10000-0x1FFFF`) without side effects.
    /// When ROM/flash is mapped into the save window, this reads the
    /// underlying flash array directly without toggling status bits.
    #[must_use]
    pub fn peek_save(&self, address: u32) -> Option<u8> {
        if self.registers.rom_in_save_window {
            return self
                .registers
                .banks
                .rom_offset_in_save_window(self.rom.len(), address)
                .and_then(|offset| self.rom().get(offset).copied());
        }
        self.registers
            .banks
            .ram_offset(self.save.len(), address)
            .and_then(|offset| self.save.get(offset))
    }

    /// Reads port `index` (`0xC0-0xFF`) without side effects, or `None` when
    /// nothing answers.
    #[must_use]
    pub fn peek_port(&self, index: u8) -> Option<u8> {
        let registers = &self.registers;
        let banks = &registers.banks;
        Some(match index {
            port::CART_BANK_LINEAR | port::CART_BANK_LINEAR_MIRROR => banks.linear,
            port::CART_BANK_RAM => banks.ram as u8,
            port::CART_BANK_ROM0 => banks.rom0 as u8,
            port::CART_BANK_ROM1 => banks.rom1 as u8,
            port::CART_EEPROM_DATA..=port::CART_EEPROM_CONTROL => {
                let (_, eeprom) = self.eeprom.as_ref()?;
                eeprom.read(index - port::CART_EEPROM_DATA)
            }
            _ if !self.is_2003() => return None,
            port::CART_RTC_COMMAND => self.rtc.peek_status(),
            port::CART_RTC_DATA => self.rtc.peek_data(),
            port::CART_FLASH_ENABLE => u8::from(registers.rom_in_save_window),
            port::CART_GPO_DIRECTION => registers.pin_direction,
            port::CART_GPO_DATA => registers.pin_level & registers.pin_direction,
            0xD0 => banks.ram as u8,
            0xD1 => (banks.ram >> 8) as u8,
            0xD2 => banks.rom0 as u8,
            0xD3 => (banks.rom0 >> 8) as u8,
            0xD4 => banks.rom1 as u8,
            0xD5 => (banks.rom1 >> 8) as u8,
            _ => return None,
        })
    }

    /// Reads port `index`, `0xC0-0xFF`, or `None` when nothing answers.
    pub fn read_port(&mut self, index: u8, clock: u32) -> Option<u8> {
        let registers = &self.registers;
        let banks = &registers.banks;
        Some(match index {
            port::CART_BANK_LINEAR | port::CART_BANK_LINEAR_MIRROR => banks.linear,
            port::CART_BANK_RAM => banks.ram as u8,
            port::CART_BANK_ROM0 => banks.rom0 as u8,
            port::CART_BANK_ROM1 => banks.rom1 as u8,
            port::CART_EEPROM_DATA..=port::CART_EEPROM_CONTROL => {
                let (_, eeprom) = self.eeprom.as_ref()?;
                eeprom.read(index - port::CART_EEPROM_DATA)
            }
            _ if !self.is_2003() => return None,
            port::CART_RTC_COMMAND => self.rtc.read_status(self.now + u64::from(clock)),
            port::CART_RTC_DATA => self.rtc.read_data(self.now + u64::from(clock)),
            port::CART_FLASH_ENABLE => u8::from(registers.rom_in_save_window),
            port::CART_GPO_DIRECTION => registers.pin_direction,
            // The chip pulls a pin set as input down (U-4380).
            port::CART_GPO_DATA => registers.pin_level & registers.pin_direction,
            0xD0 => banks.ram as u8,
            0xD1 => (banks.ram >> 8) as u8,
            0xD2 => banks.rom0 as u8,
            0xD3 => (banks.rom0 >> 8) as u8,
            0xD4 => banks.rom1 as u8,
            0xD5 => (banks.rom1 >> 8) as u8,
            _ => return None,
        })
    }

    /// Writes port `index`, `0xC0-0xFF`.
    pub fn write_port(&mut self, index: u8, value: u8, clock: u32) {
        match index {
            0xC0..=0xC3 | port::CART_BANK_LINEAR_MIRROR => {
                self.registers.banks.write_low(index, value);
            }
            port::CART_EEPROM_DATA..=port::CART_EEPROM_CONTROL => {
                if let Some((part, eeprom)) = &mut self.eeprom {
                    eeprom.write(index - port::CART_EEPROM_DATA, value, *part);
                }
            }
            _ if !self.is_2003() => {}
            port::CART_RTC_COMMAND => {
                self.rtc.write_command(value, self.now + u64::from(clock));
            }
            port::CART_RTC_DATA => self.rtc.write_data(value, self.now + u64::from(clock)),
            port::CART_FLASH_ENABLE => self.registers.rom_in_save_window = value & 0x01 != 0,
            port::CART_GPO_DIRECTION => self.registers.pin_direction = value & 0x0F,
            port::CART_GPO_DATA => self.registers.pin_level = value & 0x0F,
            // The low bytes are the registers 0xC1-0xC3.
            0xD0 => self.registers.banks.write_low(0xC1, value),
            0xD2 => self.registers.banks.write_low(0xC2, value),
            0xD4 => self.registers.banks.write_low(0xC3, value),
            0xD1 | 0xD3 | 0xD5 => self.registers.banks.write_high(index, value),
            _ => {}
        }
    }
}
