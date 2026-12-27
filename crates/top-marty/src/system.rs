// SPDX-License-Identifier: MPL-2.0
//! Reset, power, identification and the small latches of the board, and the
//! ports of the memory map \[1, sections 1 and 5].
//!
//! [`System`] answers the ports of [`Device::Reset`], [`Device::Capability`],
//! [`Device::MachineId`], [`Device::SerialId`], [`Device::Mapping`],
//! [`Device::Latch`], [`Device::Expansion`], [`Device::SettingsRam`] and
//! [`Device::Open`]. The other devices answer their own.

use top_state::{Pod, StateError};

use crate::clock::MICROSECOND;
use crate::map::RamSize;
use crate::memory::Memory;
use crate::port::{Device, RAM_SIZE, decode_for, settings_offset};

/// Machine identification at `0030h` and `0031h`: an 80386SX console.
pub const MACHINE_ID: u16 = 0x4a03;
/// Time after power-on in which bit 7 of `0031h` reads as one.
const ID_SETTLE: u64 = 300 * MICROSECOND;

/// Active-low capability bits at `0024h`: only bit 4, the free-running
/// counter, and the undefined high bits are clear.
const CAPABILITY: u8 = 0x2f;
/// Port `0025h`.
const CAPABILITY_HIGH: u8 = 0x7f;
/// Processor clocks of the wait port, at `05EDh`.
const WAIT_CLOCKS: u8 = 16;

const CONTROL_PROTECT: u8 = 0x80;
const CONTROL_POWER_OFF: u8 = 0x40;
const CONTROL_RESET: u8 = 0x01;

const SERIAL_RESET: u8 = 0x80;
const SERIAL_CLOCK: u8 = 0x40;
/// Chip select, active low.
const SERIAL_DESELECT: u8 = 0x20;

/// Size of the serial identification ROM.
pub const SERIAL_ROM_SIZE: usize = 32;

/// The identification that the board shows when the user has no dump: the
/// maker's name, the machine identification and a serial number of zero.
#[must_use]
pub const fn blank_serial_rom() -> [u8; SERIAL_ROM_SIZE] {
    let mut rom = [0xff; SERIAL_ROM_SIZE];
    // Four zero bits, then the name, so each byte holds two half characters.
    let name = b"FUJITSU";
    let mut left = 0;
    let mut i = 0;
    while i < name.len() {
        rom[i] = left << 4 | name[i] >> 4;
        left = name[i] & 0x0f;
        i += 1;
    }
    rom[i] = left << 4 | 0x0f;
    let mut i = 21;
    while i < SERIAL_ROM_SIZE {
        rom[i] = 0;
        i += 1;
    }
    let [low, high] = MACHINE_ID.to_le_bytes();
    rom[23] = high;
    rom[24] = low;
    rom
}

/// Why the processor was reset. Port `0020h` reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetCause {
    /// Write to port `0020h`.
    Software,
    /// The processor shut down.
    Shutdown,
}

impl ResetCause {
    const fn bit(self) -> u8 {
        match self {
            Self::Software => 1,
            Self::Shutdown => 2,
        }
    }
}

/// Latches of [`System`]. All zero at power-on, `single-source (Geartowns)`.
/// The machine that owns the board saves them and calls [`Self::validate`]
/// before it takes a loaded copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct SystemState {
    /// Causes not read yet, one bit each.
    #[id(1)]
    reset_cause: u8,
    /// The processor must be reset at the next instruction boundary.
    #[id(2)]
    reset_pending: bool,
    #[id(3)]
    power_off: bool,
    /// Bit 0 of port `0028h`.
    #[id(4)]
    nmi_mask: bool,
    /// Bit 3 of port `05C0h`.
    #[id(5)]
    expansion_nmi: bool,
    /// Last write to port `0032h`.
    #[id(6)]
    serial_control: u8,
    /// Bit of the serial ROM on the data line.
    #[id(7)]
    serial_bit: u8,
    /// Ports `0487h`, `0488h`, `0494h` and `0496h` (U-4713).
    #[id(8)]
    latches: [u8; 4],
}

impl SystemState {
    /// At power-on.
    pub const POWER_ON: Self = Self {
        reset_cause: 0,
        reset_pending: false,
        power_off: false,
        nmi_mask: false,
        expansion_nmi: false,
        serial_control: 0,
        serial_bit: 0,
        latches: [0; 4],
    };

    /// # Errors
    /// A latch has a bit that its port does not store.
    pub fn validate(&self) -> Result<(), StateError> {
        let latches = self.latches.iter().zip(LATCHES);
        if self.reset_cause & !3 == 0
            && latches
                .into_iter()
                .all(|(value, (_, mask))| value & !mask == 0)
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

/// The latches without a known function: port and stored bits.
const LATCHES: [(u16, u8); 4] = [
    (0x0487, 0x0f),
    (0x0488, 0x01),
    (0x0494, 0x03),
    (0x0496, 0xf0),
];

fn latch(port: u16) -> Option<(usize, u8)> {
    let index = LATCHES.iter().position(|(at, _)| *at == port)?;
    Some((index, LATCHES[index].1))
}

/// Reset, power, identification and latches.
pub struct System {
    serial_rom: [u8; SERIAL_ROM_SIZE],
    /// What a savestate keeps.
    pub state: SystemState,
}

impl System {
    /// A board just powered on. [`blank_serial_rom`] replaces a missing dump.
    #[must_use]
    pub fn new(serial_rom: [u8; SERIAL_ROM_SIZE]) -> Self {
        Self {
            serial_rom,
            state: SystemState::POWER_ON,
        }
    }

    /// The same chip stays on the board through a power cycle.
    #[must_use]
    pub const fn serial_rom(&self) -> [u8; SERIAL_ROM_SIZE] {
        self.serial_rom
    }

    /// Ask for a processor reset. The cause stays until port `0020h` is read.
    pub const fn request_reset(&mut self, cause: ResetCause) {
        self.state.reset_cause |= cause.bit();
        self.state.reset_pending = true;
    }

    /// Whether a processor reset is queued for the next boundary.
    #[must_use]
    pub const fn reset_pending(&self) -> bool {
        self.state.reset_pending
    }

    /// Whether the owner must reset the processor now. Clears the request and
    /// puts the low view back, so the reset vector is in the ROM.
    pub fn take_reset(&mut self, memory: &mut Memory) -> bool {
        let pending = core::mem::take(&mut self.state.reset_pending);
        if pending {
            memory.latches.processor_reset();
        }
        pending
    }

    /// Whether software switched the console off.
    #[must_use]
    pub const fn power_off(&self) -> bool {
        self.state.power_off
    }

    /// Read a byte port. `uptime` counts grid ticks since power-on. None: the
    /// port belongs to another device.
    pub fn read(&mut self, port: u16, uptime: u64, memory: &Memory) -> Option<u8> {
        let value = self.peek(port, uptime, memory)?;
        if port == 0x0020 {
            self.state.reset_cause = 0;
        }
        Some(value)
    }

    /// Side-effect-free read of a byte port. Does not clear the reset cause.
    #[must_use]
    pub fn peek(&self, port: u16, uptime: u64, memory: &Memory) -> Option<u8> {
        let state = &self.state;
        let value = match decode_for(memory.roms().model(), port) {
            Device::Reset if port == 0x0020 => state.reset_cause,
            Device::Capability => match port {
                0x0024 => CAPABILITY,
                0x0025 => CAPABILITY_HIGH,
                0x0028 => 0xfe | u8::from(state.nmi_mask),
                _ => WAIT_CLOCKS,
            },
            Device::MachineId => {
                let [low, high] = MACHINE_ID.to_le_bytes();
                if port == 0x0030 {
                    low
                } else {
                    high | u8::from(uptime < ID_SETTLE) << 7
                }
            }
            Device::SerialId => {
                let bit = state.serial_bit;
                // The last byte goes out first, each from its lowest bit.
                let byte = self.serial_rom[SERIAL_ROM_SIZE - 1 - usize::from(bit >> 3)];
                state.serial_control & (SERIAL_RESET | SERIAL_CLOCK) | (byte >> (bit & 7)) & 1
            }
            Device::Mapping => memory.latches.switches.read(port)?,
            Device::Latch => state.latches[latch(port)?.0],
            // No board is on the expansion bus, so its status stays clear.
            Device::Expansion if port == 0x05c0 => u8::from(state.expansion_nmi) << 3,
            Device::Expansion => 0,
            Device::SettingsRam => memory.setting(settings_offset(port)),
            // The card drives the total size in MiB on an otherwise open port.
            Device::Open if port == RAM_SIZE && memory.ram_size() == RamSize::Expanded => 4,
            Device::Reset | Device::Open => 0xff,
            _ => return None,
        };
        Some(value)
    }

    /// Write a byte port. False: the port belongs to another device.
    pub fn write(&mut self, port: u16, value: u8, memory: &mut Memory) -> bool {
        match decode_for(memory.roms().model(), port) {
            Device::Reset => {
                self.state.power_off |= value & CONTROL_POWER_OFF != 0;
                if port == 0x0020 {
                    memory.latches.protect_vector = value & CONTROL_PROTECT != 0;
                    if value & CONTROL_RESET != 0 {
                        self.request_reset(ResetCause::Software);
                    }
                }
            }
            Device::Capability if port == 0x0028 => self.state.nmi_mask = value & 1 != 0,
            Device::SerialId => self.write_serial(value),
            Device::Mapping => return memory.latches.switches.write(port, value),
            Device::Latch => {
                if let Some((index, mask)) = latch(port) {
                    self.state.latches[index] = value & mask;
                }
            }
            Device::Expansion if port == 0x05c0 => self.state.expansion_nmi = value & 8 != 0,
            Device::SettingsRam => memory.set_setting(settings_offset(port), value),
            Device::Capability | Device::MachineId | Device::Expansion | Device::Open => {}
            _ => return false,
        }
        true
    }

    /// With the ROM selected, a falling reset goes back to the first bit and a
    /// rising clock, reset low, goes to the next. The bit number wraps.
    const fn write_serial(&mut self, value: u8) {
        let state = &mut self.state;
        let rose = value & !state.serial_control;
        let fell = state.serial_control & !value;
        if value & SERIAL_DESELECT == 0 {
            if fell & SERIAL_RESET != 0 {
                state.serial_bit = 0;
            } else if value & SERIAL_RESET == 0 && rose & SERIAL_CLOCK != 0 {
                state.serial_bit = state.serial_bit.wrapping_add(1);
            }
        }
        state.serial_control = value;
    }
}

#[cfg(test)]
mod tests;
