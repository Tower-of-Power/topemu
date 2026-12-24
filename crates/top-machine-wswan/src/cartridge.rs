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

use top_wswan::{
    cart::{Banks, Footer, Mapper, SaveType},
    eeprom::{self, Part},
    flash::{self, Flash},
    map::port,
    rtc::{Clock, Interface},
};

/// Smallest image that can start: one 64 KiB bank.
pub const SMALLEST_ROM: usize = 0x1_0000;

/// The image has fewer than [`SMALLEST_ROM`] bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageTooSmall;

/// A serial EEPROM behind its five ports: data, command, control.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SerialEeprom {
    pub(crate) port: eeprom::Port,
    /// Data word as last written.
    data: u16,
    internal: bool,
    /// Content, two bytes per word, low byte first.
    pub memory: Box<[u8]>,
}

impl SerialEeprom {
    /// `internal` is the console's own part.
    #[must_use]
    pub const fn new(port: eeprom::Port, internal: bool, memory: Box<[u8]>) -> Self {
        Self {
            port,
            data: 0,
            internal,
            memory,
        }
    }

    /// Reads port `offset` (0..=4) of the interface.
    #[must_use]
    pub const fn read(&self, offset: u8) -> u8 {
        match offset {
            0 => self.port.read_data() as u8,
            1 => (self.port.read_data() >> 8) as u8,
            2 => self.port.command() as u8,
            3 => (self.port.command() >> 8) as u8,
            _ => self.port.status(self.internal),
        }
    }

    /// Writes port `offset` (0..=4). `part` gives the command format.
    pub fn write(&mut self, offset: u8, value: u8, part: Part) {
        let replace = |word: u16| {
            let mut bytes = word.to_le_bytes();
            bytes[usize::from(offset & 1)] = value;
            u16::from_le_bytes(bytes)
        };
        match offset {
            0 | 1 => {
                self.data = replace(self.data);
                self.port.write_data(self.data);
            }
            2 | 3 => self.port.write_command(replace(self.port.command())),
            _ => self
                .port
                .write_control(value, self.internal, part, &mut self.memory),
        }
    }
}

/// A cartridge.
pub struct Cartridge {
    rom: Box<[u8]>,
    pub mapper: Mapper,
    pub banks: Banks,
    /// Battery-backed RAM, empty when the board has none.
    pub save: Box<[u8]>,
    pub eeprom: Option<(Part, SerialEeprom)>,
    /// Ports `0xCC` and `0xCD`: a one makes the pin an output, and its level.
    pin_direction: u8,
    pin_level: u8,
    /// Ports `0xCA` and `0xCB`, used on a 2003 only.
    pub rtc: Interface,
    /// Port `0xCE` bit 0: the save window shows the ROM.
    rom_in_save_window: bool,
    flash: Option<Flash>,
    /// Processor clocks from power-on to the start of the current step.
    now: u64,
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
        let cleared = |bytes: u32| alloc::vec![0; bytes as usize].into_boxed_slice();
        let (ram, part) = match save {
            SaveType::None | SaveType::Unknown(_) => (0, None),
            SaveType::Ram { bytes } => (bytes, None),
            SaveType::Eeprom(part) => (0, Some(part)),
        };
        Self {
            rom,
            mapper,
            banks: Banks::default(),
            save: cleared(ram),
            eeprom: part.map(|part| {
                let memory = cleared(part.bytes());
                (part, SerialEeprom::new(eeprom::Port::new(), false, memory))
            }),
            pin_direction: 0,
            pin_level: 0,
            rtc: Interface::new((mapper == Mapper::Bandai2003).then(Clock::default)),
            rom_in_save_window: false,
            flash: None,
            now: 0,
        }
    }

    /// Makes the ROM the flash part of the development cartridge. Returns
    /// false, and changes nothing, unless the image has the size of the part.
    pub fn fit_flash(&mut self, protected: u16) -> bool {
        let fits = self.rom.len() == flash::BYTES;
        if fits {
            self.flash = Some(Flash::new(protected));
        }
        fits
    }

    /// The ROM image, or the content of the flash.
    #[must_use]
    pub fn rom(&self) -> &[u8] {
        &self.rom
    }

    /// Lets `clocks` processor clocks pass.
    pub fn advance(&mut self, clocks: u32) {
        self.now += u64::from(clocks);
        if self.is_2003() {
            self.rtc.run(self.now);
        }
        if let Some(flash) = &mut self.flash {
            flash.run(self.now, &mut self.rom);
        }
    }

    /// Level of the cartridge interrupt after the last [`Self::advance`].
    #[must_use]
    pub fn interrupt(&self) -> bool {
        self.is_2003() && self.rtc.interrupt(self.now)
    }

    fn rom_byte(&mut self, offset: usize, clock: u32) -> u8 {
        match &mut self.flash {
            Some(flash) if !flash.is_quiet() => {
                let time = self.now + u64::from(clock);
                flash.read(offset as u32, time, &mut self.rom)
            }
            _ => self.rom[offset],
        }
    }

    /// The footer, if the image has one.
    #[must_use]
    pub fn footer(&self) -> Option<Footer> {
        Footer::from_rom(&self.rom)
    }

    /// Byte of the ROM windows, `0x20000-0xFFFFF`. `clock` counts from the
    /// start of the processor step, here and below.
    pub fn read_rom(&mut self, address: u32, clock: u32) -> Option<u8> {
        self.banks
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
        self.banks.rom_offset(self.rom.len(), start)
    }

    /// Word at an even address of the ROM windows, low byte first.
    pub fn read_rom_word(&mut self, address: u32, clock: u32) -> [Option<u8>; 2] {
        // The bytes are neighbours in the image too, but for the edges of an
        // image of an odd size.
        if self.flash.as_ref().is_none_or(Flash::is_quiet)
            && let Some(offset) = self.banks.rom_offset(self.rom.len(), address)
            && let Some(&[low, high]) = self.rom.get(offset..offset + 2)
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
        if self.rom_in_save_window {
            return self
                .banks
                .rom_offset_in_save_window(self.rom.len(), address)
                .map(|offset| self.rom_byte(offset, clock));
        }
        self.banks
            .ram_offset(self.save.len(), address)
            .map(|offset| self.save[offset])
    }

    pub fn write_save(&mut self, address: u32, value: u8, clock: u32) {
        if self.rom_in_save_window {
            if let Some(flash) = &mut self.flash
                && let Some(offset) = self
                    .banks
                    .rom_offset_in_save_window(self.rom.len(), address)
            {
                let time = self.now + u64::from(clock);
                flash.write(offset as u32, value, time, &mut self.rom);
            }
            return;
        }
        if let Some(offset) = self.banks.ram_offset(self.save.len(), address) {
            self.save[offset] = value;
        }
    }

    const fn is_2003(&self) -> bool {
        matches!(self.mapper, Mapper::Bandai2003)
    }

    /// Reads port `index`, `0xC0-0xFF`, or `None` when nothing answers.
    pub fn read_port(&mut self, index: u8, clock: u32) -> Option<u8> {
        let banks = &self.banks;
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
            port::CART_FLASH_ENABLE => u8::from(self.rom_in_save_window),
            port::CART_GPO_DIRECTION => self.pin_direction,
            // The chip pulls a pin set as input down (U-4380).
            port::CART_GPO_DATA => self.pin_level & self.pin_direction,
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
            0xC0..=0xC3 | port::CART_BANK_LINEAR_MIRROR => self.banks.write_low(index, value),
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
            port::CART_FLASH_ENABLE => self.rom_in_save_window = value & 0x01 != 0,
            port::CART_GPO_DIRECTION => self.pin_direction = value & 0x0F,
            port::CART_GPO_DATA => self.pin_level = value & 0x0F,
            // The low bytes are the registers 0xC1-0xC3.
            0xD0 => self.banks.write_low(0xC1, value),
            0xD2 => self.banks.write_low(0xC2, value),
            0xD4 => self.banks.write_low(0xC3, value),
            0xD1 | 0xD3 | 0xD5 => self.banks.write_high(index, value),
            _ => {}
        }
    }
}
