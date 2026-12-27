// SPDX-License-Identifier: MPL-2.0
//! DMA of the board \[1, section 6]: the controller at ports `00A0h`-`00AFh`,
//! the two devices that use it, and the way its addresses reach the 24-bit bus.
//!
//! The controller gives 24 address bits. The board adds a high byte for each
//! channel at port `00A7h`, because software writes the 32-bit device
//! addresses of the computers (quirk 22).

use top_state::Pod;
use top_upd71071::{DmaBus, DmaState, Step};

use crate::memory::{Memory, Windows};

/// Register offset of the board's high address byte.
const HIGH_ADDRESS: u8 = 7;
/// Register offset of the low byte of the controller's device control.
const CONTROL: u8 = 8;
/// Register offset of the status: requests in bits 7-4.
const STATUS: u8 = 11;
/// Device control bit: the request inputs are active low.
const REQUEST_LOW: u8 = 0x40;

/// Devices with a request line. The SCSI controller of channel 1 is absent,
/// and nothing on the console requests channel 2, the printer: their inputs
/// are inactive under either polarity (`choice`), so only software requests
/// start those channels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Floppy controller, channel 0.
    Floppy,
    /// CD controller, channel 3.
    Cd,
}

impl Source {
    /// The channel of the device.
    #[must_use]
    pub const fn channel(self) -> u8 {
        match self {
            Self::Floppy => 0,
            Self::Cd => 3,
        }
    }

    /// The device on a channel.
    #[must_use]
    pub const fn on(channel: u8) -> Option<Self> {
        match channel {
            0 => Some(Self::Floppy),
            3 => Some(Self::Cd),
            _ => None,
        }
    }
}

/// Data side of the devices, selected by the acknowledge of their channel.
pub trait Devices {
    /// The device puts a byte (`word` clear) or a word on the bus.
    fn read(&mut self, source: Source, word: bool) -> u16;
    /// The device takes a byte or a word from the bus.
    fn write(&mut self, source: Source, value: u16, word: bool);
}

/// Bus address of a DMA address with its high byte.
///
/// The high bytes that the computers use for devices go to the console's
/// windows. Any other value is ignored: the bus has 24 address lines.
/// The list is `consensus`; the windows of 512 KiB repeat, so that an offset
/// never leaves its window, `single-source (Marty_MiSTer)`, U-4710.
#[must_use]
pub const fn translate(high: u8, address: u32) -> u32 {
    let address = address & 0x00ff_ffff;
    let (base, size) = match (high, address >> 20) {
        // Video memory, two layers and one layer.
        (0x80, 0) => (0xa0_0000, 0x10_0000),
        (0x80, 1) => (0xb0_0000, 0x10_0000),
        // Sprite memory.
        (0x81, 0) => (0xc0_0000, 0x8_0000),
        // Expansion.
        (0x40, 0) => (0xc8_0000, 0x8_0000),
        // IC card, 16 MiB on the computers.
        (0xc0, _) => (0xd0_0000, 0x10_0000),
        // Operating system and dictionary ROM, fonts and settings, wave memory.
        (0xc2, 0) => (0xe0_0000, 0x10_0000),
        (0xc2, 1) => (0xf0_0000, 0x10_0000),
        (0xc2, 2) => (0xf8_0000, 0x8_0000),
        _ => return address,
    };
    base | address & (size - 1)
}

/// The controller and the high address bytes.
///
/// The owner sets the request lines, asks [`Self::bus_request`] and calls
/// [`Self::step`] when the controller has the bus, and once more after it gives
/// the bus back: only then does the controller look at the requests again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Dma {
    #[id(1)]
    chip: DmaState,
    /// Address bits 31-24 of each channel.
    #[id(2)]
    high: [u8; 4],
}

impl Dma {
    /// At power-on.
    pub const POWER_ON: Self = Self {
        chip: DmaState::new(),
        high: [0; 4],
    };

    /// Read a register byte. Reading the status clears its end flags.
    pub fn read(&mut self, port: u16) -> u8 {
        match register(port) {
            HIGH_ADDRESS => self.high[self.selected()],
            register => self.chip.read(register),
        }
    }

    /// A register byte, without the effect of a read.
    #[must_use]
    pub fn peek(&self, port: u16) -> u8 {
        match register(port) {
            HIGH_ADDRESS => self.high[self.selected()],
            register => self.chip.peek(register),
        }
    }

    /// Write a register byte.
    pub fn write(&mut self, port: u16, value: u8) {
        match register(port) {
            HIGH_ADDRESS => self.high[self.selected()] = value,
            register => self.chip.write(register, value),
        }
        // The polarity bit inverts all four inputs. The two without a device
        // follow it, so that they never request.
        self.disconnect(1);
        self.disconnect(2);
    }

    fn disconnect(&mut self, channel: u8) {
        let idle = self.chip.peek(CONTROL) & REQUEST_LOW != 0;
        self.chip.set_request(channel, idle);
    }

    /// An absent drive cannot request service under either input polarity.
    /// Software requests still reach the open data bus.
    pub fn disconnect_floppy(&mut self) {
        self.disconnect(Source::Floppy.channel());
    }

    /// Channel that the register window shows. The chip reads it back one-hot.
    fn selected(&self) -> usize {
        (self.chip.peek(1) & 0x0f).trailing_zeros() as usize & 3
    }

    /// Set the request line of a device.
    pub fn set_request(&mut self, source: Source, active: bool) {
        self.chip.set_request(source.channel(), active);
    }

    /// Whether the controller asks for the bus or keeps it.
    #[must_use]
    pub fn bus_request(&self) -> bool {
        self.chip.bus_request()
    }

    /// The controller and the four board address extensions in channel order.
    #[must_use]
    pub const fn controller(&self) -> (&DmaState, [u8; 4]) {
        (&self.chip, self.high)
    }

    /// Advance the controller by one unit, or through the idle boundary after
    /// it gives the bus back. The result has the channel, the controller's own
    /// 24-bit address, the clocks and the terminal count.
    pub fn step(
        &mut self,
        memory: &mut Memory,
        windows: &mut impl Windows,
        devices: &mut impl Devices,
    ) -> Step {
        let page = self
            .chip
            .next_channel()
            .map_or(0, |channel| self.high[usize::from(channel & 3)]);
        self.chip.step(&mut Cycle {
            memory,
            windows,
            devices,
            page,
            copy_page: self.high[1],
        })
    }

    /// Check a loaded state.
    #[must_use]
    pub fn valid(&self) -> bool {
        // The inputs of channels 1 and 2 are inactive.
        self.chip.valid() && self.chip.peek(STATUS) & 0x60 == 0
    }
}

const fn register(port: u16) -> u8 {
    (port & 0x0f) as u8
}

/// The bus during one unit.
struct Cycle<'a, W, D> {
    memory: &'a mut Memory,
    windows: &'a mut W,
    devices: &'a mut D,
    /// High address byte of the channel in service.
    page: u8,
    /// High address byte of the destination of a memory copy, channel 1.
    copy_page: u8,
}

impl<W: Windows, D: Devices> Cycle<'_, W, D> {
    fn load(&mut self, address: u32, word: bool) -> u16 {
        let address = translate(self.page, address);
        // Only a copy writes memory after it read memory.
        self.page = self.copy_page;
        self.memory.read(address, word, self.windows)
    }

    fn store(&mut self, address: u32, value: u16, word: bool) {
        let address = translate(self.page, address);
        self.memory.write(address, value, word, self.windows);
    }

    /// Nothing drives the bus for a channel without a device.
    fn take(&mut self, channel: u8, word: bool) -> u16 {
        Source::on(channel).map_or(0xffff, |source| self.devices.read(source, word))
    }

    fn give(&mut self, channel: u8, value: u16, word: bool) {
        if let Some(source) = Source::on(channel) {
            self.devices.write(source, value, word);
        }
    }
}

impl<W: Windows, D: Devices> DmaBus for Cycle<'_, W, D> {
    fn read_mem8(&mut self, address: u32) -> u8 {
        self.load(address, false) as u8
    }

    fn read_mem16(&mut self, address: u32) -> u16 {
        self.load(address, true)
    }

    fn write_mem8(&mut self, address: u32, value: u8) {
        self.store(address, u16::from(value), false);
    }

    fn write_mem16(&mut self, address: u32, value: u16) {
        self.store(address, value, true);
    }

    fn read_io8(&mut self, channel: u8) -> u8 {
        self.take(channel, false) as u8
    }

    fn read_io16(&mut self, channel: u8) -> u16 {
        self.take(channel, true)
    }

    fn write_io8(&mut self, channel: u8, value: u8) {
        self.give(channel, u16::from(value), false);
    }

    fn write_io16(&mut self, channel: u8, value: u16) {
        self.give(channel, value, true);
    }
}

#[cfg(test)]
mod tests;
