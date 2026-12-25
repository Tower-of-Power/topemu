// SPDX-License-Identifier: MPL-2.0
//! Host bridge and memory controller: the way into the configuration space
//! of the expansion bus, and the registers at `0xF8000000`.
//!
//! ## Configuration space
//!
//! Software writes the address register and then moves data through the data
//! register. The address, big-endian like the rest of the bridge:
//!
//! ```text
//! bits 1-0    0: a device beside the bridge; 1: device by bus and number
//! bits 7-2    register
//! bits 10-8   function
//! bits 15-11  device; with type 0 it counts from device 11
//! bits 23-16  bus, with type 1
//! ```
//!
//! 1. **Data lanes.** The configuration space is little-endian: the byte at
//!    offset `n` of the data register is byte `n` of the configuration
//!    register. Both registers repeat every four bytes.
//! 2. **Absent devices** read as ones and drop writes. The I/O controller,
//!    device 16, is the only device; with type 0 its function bits are not
//!    looked at, as in \[2].
//! 3. **The address register** reads back as it was written, as in \[3].
//!    \[2] returns its bytes in the opposite order (U-5027).
//!
//! ## I/O controller
//!
//! ```text
//! 0x00  vendor 0x106B, device 0x0002      0x08  revision 2, class 0xFF0000
//! 0x04  command; bit 1 opens the memory window
//! 0x10  base of 128 KiB of memory         0x3C  interrupt line, storage only
//! ```
//!
//! The rest reads as zero (U-5027). The controller answers nowhere until
//! software has given it a base and set the command bit, and only where the
//! bridge passes memory accesses on: `0x80000000`..`0xEFFFFFFF` and
//! `0xF3000000`..`0xF3FFFFFF`.
//!
//! ## Memory controller
//!
//! Thirty-two word registers, repeated in 2 KiB. The fields are in the top
//! byte.
//!
//! ```text
//! 0x10  board identification, 0x40010000    0x14  revision, 0x01000000
//! 0x18  size of the RAM banks, two bits each
//! 0x30  pins in   0x34  pin enable   0x38  pins out
//! ```
//!
//! 4. **The bank sizes** have no effect here, as in both references: a bank
//!    answers by the size of what is fitted (U-5022).
//! 5. **The pins.** A pin that is enabled as an output reads what software
//!    drives; the others read as on a console: 3, 4, 6 and 7 high, the rest
//!    low. What is connected to them is not known (U-5027).
//! 6. **Read back.** The bank sizes, the pin enable and the pins out read as
//!    written. The registers and this rule follow a dump that the owner of a
//!    console made of the 2 KiB, not the references, which return zero.

use top_ppc::Size;
use top_state::Pod;

use crate::map::{IO_BYTES, Unit};

/// Number of the I/O controller on the expansion bus.
const IO_DEVICE: u32 = 16;
/// First device that a type 0 address can select.
const FIRST_DEVICE: u32 = 11;

/// Command bit that opens the memory window of a device.
const MEMORY_ENABLE: u16 = 1 << 1;
/// Command bits that a device keeps.
const COMMAND: u16 = 0x01BF;

/// Registers of the configuration header.
mod header {
    pub const IDENTIFICATION: u32 = 0x00;
    pub const COMMAND: u32 = 0x04;
    pub const CLASS: u32 = 0x08;
    pub const BASE: u32 = 0x10;
    pub const INTERRUPT_LINE: u32 = 0x3C;
}

/// Registers of the memory controller.
mod register {
    pub const BOARD: u32 = 0x10;
    pub const REVISION: u32 = 0x14;
    pub const BANK_SIZES: u32 = 0x18;
    pub const PINS_IN: u32 = 0x30;
    pub const PIN_ENABLE: u32 = 0x34;
    pub const PINS_OUT: u32 = 0x38;
}

/// Level of each pin that nothing on the bridge's side drives (U-5027).
const PINS: u8 = 0b1101_1000;

/// Registers of the bridge, and the configuration of the I/O controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct HostBridge {
    #[id(1)]
    address: u32,
    /// What software wrote as the sizes of the RAM banks.
    #[id(2)]
    bank_sizes: u8,
    #[id(3)]
    pin_enable: u8,
    #[id(4)]
    io_command: u16,
    #[id(5)]
    io_base: u32,
    #[id(6)]
    io_interrupt_line: u8,
    #[id(7)]
    pins_out: u8,
}

/// The bytes that an access of `size` at `offset` moves.
fn lanes(offset: u32, size: Size) -> impl Iterator<Item = u32> {
    (0..size.bytes()).map(move |byte| offset + byte)
}

const fn lane(at: u32) -> usize {
    (at & 3) as usize
}

impl HostBridge {
    /// The bridge after a reset: the I/O controller has no address.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            address: 0,
            // Every bank at its largest size, 16 MiB.
            bank_sizes: 0b1010_1010,
            pin_enable: 0,
            io_command: 0,
            io_base: 0,
            io_interrupt_line: 0xFF,
            pins_out: 0,
        }
    }

    /// First address of the I/O controller, if it answers.
    #[must_use]
    pub const fn io_base(&self) -> Option<u32> {
        let base = self.io_base & !(IO_BYTES - 1);
        let passed = matches!(base >> 24, 0x80..=0xEF | 0xF3);
        if passed && self.io_command & MEMORY_ENABLE != 0 {
            Some(base)
        } else {
            None
        }
    }

    /// Whether software can have left these values, for a saved state.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.io_command & !COMMAND == 0 && self.io_base & (IO_BYTES - 1) == 0
    }

    /// The sizes that software gave the RAM banks, for the debugger.
    #[must_use]
    pub const fn bank_sizes(&self) -> u8 {
        self.bank_sizes
    }

    /// Read `size` bytes at `offset` of `unit`. `None` when the unit is not
    /// part of the bridge.
    #[must_use]
    pub fn read(&self, unit: Unit, offset: u32, size: Size) -> Option<u64> {
        let byte: fn(&Self, u32) -> u8 = match unit {
            Unit::PciConfigAddress => |bridge, at| bridge.address.to_be_bytes()[lane(at)],
            Unit::PciConfigData => Self::configuration,
            Unit::MemoryController => Self::register,
            _ => return None,
        };
        let value = lanes(offset, size).fold(0, |value, at| value << 8 | u64::from(byte(self, at)));
        Some(value)
    }

    /// Write the low `size` bytes of `value` at `offset` of `unit`. Returns
    /// `false` when the unit is not part of the bridge.
    pub fn write(&mut self, unit: Unit, offset: u32, size: Size, value: u64) -> bool {
        let store: fn(&mut Self, u32, u8) = match unit {
            Unit::PciConfigAddress => |bridge, at, byte| {
                let mut bytes = bridge.address.to_be_bytes();
                bytes[lane(at)] = byte;
                bridge.address = u32::from_be_bytes(bytes);
            },
            Unit::PciConfigData => Self::configure,
            Unit::MemoryController => Self::set_register,
            _ => return false,
        };
        let bytes = &value.to_be_bytes()[8 - size.bytes() as usize..];
        for (at, &byte) in lanes(offset, size).zip(bytes) {
            store(self, at, byte);
        }
        true
    }

    /// The register of the I/O controller that the address register names,
    /// or `None` when it names another device.
    const fn selected(&self) -> Option<u32> {
        let address = self.address;
        let device = (address >> 11) & 0x1F;
        let hit = match address & 3 {
            0 => device + FIRST_DEVICE == IO_DEVICE,
            // Bus and function are zero.
            1 => device == IO_DEVICE && address & 0x00FF_0700 == 0,
            _ => false,
        };
        if hit { Some(address & 0xFC) } else { None }
    }

    /// One register of the I/O controller's configuration header.
    const fn header(&self, register: u32) -> u32 {
        match register {
            header::IDENTIFICATION => 0x0002_106B,
            header::COMMAND => self.io_command as u32,
            header::CLASS => 0xFF00_0002,
            header::BASE => self.io_base,
            header::INTERRUPT_LINE => self.io_interrupt_line as u32,
            _ => 0,
        }
    }

    fn configuration(&self, at: u32) -> u8 {
        self.selected().map_or(0xFF, |register| {
            self.header(register).to_le_bytes()[lane(at)]
        })
    }

    fn configure(&mut self, at: u32, byte: u8) {
        let Some(register) = self.selected() else {
            return;
        };
        let mut bytes = self.header(register).to_le_bytes();
        bytes[lane(at)] = byte;
        let value = u32::from_le_bytes(bytes);
        match register {
            header::COMMAND => self.io_command = value as u16 & COMMAND,
            // The bits below the size read as zero, which tells the size.
            header::BASE => self.io_base = value & !(IO_BYTES - 1),
            header::INTERRUPT_LINE => self.io_interrupt_line = value as u8,
            _ => {}
        }
    }

    const fn pins_in(&self) -> u8 {
        self.pins_out & self.pin_enable | PINS & !self.pin_enable
    }

    fn register(&self, at: u32) -> u8 {
        let top = |field: u8| u32::from(field) << 24;
        let value = match at & 0x7C {
            register::BOARD => 0x4001_0000,
            register::REVISION => 0x0100_0000,
            register::BANK_SIZES => top(self.bank_sizes),
            register::PINS_IN => top(self.pins_in()),
            register::PIN_ENABLE => top(self.pin_enable),
            register::PINS_OUT => top(self.pins_out),
            _ => 0,
        };
        value.to_be_bytes()[lane(at)]
    }

    const fn set_register(&mut self, at: u32, byte: u8) {
        // Only the top byte of a register has a field.
        match at & 0x7F {
            register::BANK_SIZES => self.bank_sizes = byte,
            register::PIN_ENABLE => self.pin_enable = byte,
            register::PINS_OUT => self.pins_out = byte,
            _ => {}
        }
    }
}

impl Default for HostBridge {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::IO_BASE;

    /// Address of a register of the I/O controller, with type 0.
    const fn io(register: u32) -> u64 {
        (5 << 11 | register) as u64
    }

    fn select(bridge: &mut HostBridge, address: u64) {
        assert!(bridge.write(Unit::PciConfigAddress, 0, Size::Word, address));
    }

    fn data(bridge: &HostBridge, offset: u32, size: Size) -> u64 {
        bridge
            .read(Unit::PciConfigData, offset, size)
            .expect("bridge")
    }

    fn set(bridge: &mut HostBridge, register: u32, value: u32) {
        select(bridge, io(register));
        let value = value.swap_bytes().into();
        assert!(bridge.write(Unit::PciConfigData, 0, Size::Word, value));
    }

    #[test]
    fn the_io_controller_is_found_by_both_address_types() {
        let mut bridge = HostBridge::new();
        for address in [io(0), 0x8001, 0x8000_8001] {
            select(&mut bridge, address);
            assert_eq!(data(&bridge, 0, Size::Word), 0x6B10_0200);
        }
        assert_eq!(data(&bridge, 0, Size::Half), 0x6B10);
        assert_eq!(data(&bridge, 2, Size::Byte), 0x02);
        assert_eq!(data(&bridge, 0, Size::Double), 0x6B10_0200_6B10_0200);
        let address = bridge.read(Unit::PciConfigAddress, 4, Size::Word);
        assert_eq!(address, Some(0x8000_8001));
    }

    #[test]
    fn absent_devices_read_as_ones() {
        // Devices 11 and 17, bus 1, function 1, and two unused types.
        for address in [0, 0x3000, 0x0001_8001, 0x8101, 0x2802, 0x8003] {
            let mut bridge = HostBridge::new();
            select(&mut bridge, address);
            let before = bridge;
            assert_eq!(data(&bridge, 0, Size::Word), 0xFFFF_FFFF);
            assert!(bridge.write(Unit::PciConfigData, 0, Size::Word, 0));
            assert_eq!(bridge, before);
        }
    }

    #[test]
    fn the_base_register_tells_its_size_and_opens_the_window() {
        let mut bridge = HostBridge::new();
        set(&mut bridge, 0x10, u32::MAX);
        assert_eq!(data(&bridge, 0, Size::Word), 0x0000_FEFF);
        set(&mut bridge, 0x10, IO_BASE);
        assert_eq!(bridge.io_base(), None);
        select(&mut bridge, io(4));
        assert!(bridge.write(Unit::PciConfigData, 0, Size::Half, 0x0600));
        assert_eq!(bridge.io_base(), Some(IO_BASE));
        assert_eq!(data(&bridge, 0, Size::Word), 0x0600_0000);
        for (base, answers) in [
            (0x7FFE_0000, false),
            (0x8000_0000, true),
            (0xEFFE_0000, true),
            (0xF000_0000, false),
            (0xF3FE_0000, true),
            (0xF400_0000, false),
        ] {
            set(&mut bridge, 0x10, base);
            assert_eq!(bridge.io_base(), answers.then_some(base));
        }
    }

    #[test]
    fn fixed_registers_drop_writes() {
        let mut bridge = HostBridge::new();
        for register in [0x00, 0x08, 0x14, 0x2C] {
            let before = bridge.header(register);
            set(&mut bridge, register, 0x1234_5678);
            assert_eq!(bridge.header(register), before);
        }
        set(&mut bridge, 0x3C, 0x1234_5678);
        assert_eq!(bridge.header(0x3C), 0x78);
    }

    #[test]
    fn the_memory_controller_has_its_fields_at_the_top() {
        let mut bridge = HostBridge::new();
        let read = |bridge: &HostBridge, at, size| {
            bridge
                .read(Unit::MemoryController, at, size)
                .expect("bridge")
        };
        assert_eq!(read(&bridge, 0x10, Size::Word), 0x4001_0000);
        assert_eq!(read(&bridge, 0x90, Size::Double), 0x4001_0000_0100_0000);
        let write = |bridge: &mut HostBridge, at, size, value| {
            assert!(bridge.write(Unit::MemoryController, at, size, value));
        };
        write(&mut bridge, 0x18, Size::Word, 0x55FF_FFFF);
        write(&mut bridge, 0x34, Size::Byte, 0x81);
        write(&mut bridge, 0x35, Size::Byte, 0x42);
        assert_eq!(bridge.bank_sizes(), 0x55);
        assert_eq!(read(&bridge, 0x18, Size::Word), 0x5500_0000);
        assert_eq!(read(&bridge, 0x34, Size::Word), 0x8100_0000);
    }

    #[test]
    fn the_memory_controller_reads_as_on_a_console() {
        let mut bridge = HostBridge::new();
        for (at, value) in [(0x18, 0x45), (0x34, 0x20), (0x38, 0x20)] {
            assert!(bridge.write(Unit::MemoryController, at, Size::Byte, value));
        }
        for (at, value) in [
            (0x10, 0x4001_0000),
            (0x14, 0x0100_0000),
            (0x18, 0x4500_0000),
            (0x30, 0xF800_0000),
            (0x34, 0x2000_0000),
            (0x38, 0x2000_0000),
        ] {
            for at in [at, at + 0x80, at + 0x780] {
                let read = bridge.read(Unit::MemoryController, at, Size::Word);
                assert_eq!(read, Some(value), "{at:#x}");
            }
        }
    }

    #[test]
    fn a_pin_reads_what_drives_it() {
        let mut bridge = HostBridge::new();
        for (enable, out, pins) in [
            (0x00, 0xFF, 0xD8),
            (0xFF, 0x00, 0x00),
            (0xFF, 0x5A, 0x5A),
            (0x0F, 0xF5, 0xD5),
        ] {
            for (at, value) in [(0x34, enable), (0x38, out)] {
                assert!(bridge.write(Unit::MemoryController, at, Size::Byte, value));
            }
            let read = bridge.read(Unit::MemoryController, 0x30, Size::Byte);
            assert_eq!(read, Some(pins));
        }
    }

    #[test]
    fn other_units_are_not_the_bridge() {
        let mut bridge = HostBridge::new();
        for unit in [Unit::PciIo, Unit::PciSpecial, Unit::Video] {
            assert_eq!(bridge.read(unit, 0, Size::Word), None);
            assert!(!bridge.write(unit, 0, Size::Word, 0));
        }
    }
}
