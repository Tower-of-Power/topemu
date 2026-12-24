// SPDX-License-Identifier: MPL-2.0
//! PlayStation expansion regions: the parallel port connector, the boot
//! status register and the optional debug serial chip.
//!
//! # Used in
//!
//! - The connector is on boards PU-7 to PU-22
//!   ([`crate::clock::ConsoleProfile`]). Later boards decode the same
//!   regions with nothing attached \[1].
//!
//! # Overview
//!
//! Region 1 is 8 MiB at `0x1f00_0000` and belongs to the cartridge in the
//! parallel port. Region 2 is 8 KiB at `0x1f80_2000`. The firmware writes
//! its boot progress there, to a register that only a display on the
//! connector shows, and can talk to a serial chip that no console contains.
//! Region 3 is not used by any console. All of it is `doc (psx-spx)` \[1]
//! unless a line says otherwise.
//!
//! # Register / port map
//!
//! Region 1, the header the firmware looks for in a ROM:
//!
//! | Offset | Contents |
//! |---|---|
//! | `0x00` | address called while the logo shows |
//! | `0x04` | identification text, 44 bytes |
//! | `0x80` | address called right after reset |
//! | `0x84` | identification text, 44 bytes |
//!
//! Region 2:
//!
//! | Offset | Access | Register |
//! |---|---|---|
//! | `0x20`..`0x2f` | both | debug serial chip (SCN2681), if attached |
//! | `0x21` | read | its status for channel A: bit 2 ready for a byte, bit 3 transmitter empty |
//! | `0x23` | write | its transmit register for channel A |
//! | `0x41` | write | boot status, bits 3..0 |
//!
//! # Behaviour and quirks
//!
//! 1. An empty connector reads as all ones; writes go nowhere. Region 2
//!    reads as zero where nothing answers (`single-source (Mednafen)` \[2],
//!    U-4582).
//! 2. A ROM smaller than the region repeats through it: a cartridge leaves
//!    the upper address lines open (`choice`). The size must be a power of
//!    two.
//! 3. The debug serial chip is modelled as far as the firmware uses it to
//!    print: it is always ready and gives out each byte written to channel
//!    A at once. Every other register reads as zero (`choice`).
//!
//! # Known unknowns
//!
//! - U-4582: read values of addresses where nothing answers.
//!
//! # References
//!
//! 1. psx-spx, "Expansion Port (PIO)",
//!    <https://psx-spx.consoledev.net/expansionportpio/>. Community
//!    specification.
//! 2. Mednafen `psx`:
//!    `ref: beetle-psx-libretro@afb665d0b73fe47baac70106baf85802ac0f57a2:libretro.c:2389-2405`.
//!    Read for behaviour.

use crate::map::EXPANSION1_LEN;
use top_state::pod_struct;

/// Offset of the boot status register in region 2.
pub const BOOT_STATUS: u32 = 0x41;
/// Offset of the channel A status of the debug serial chip in region 2.
pub const SERIAL_STATUS: u32 = 0x21;
/// Offset of the channel A transmit register of the debug serial chip.
pub const SERIAL_DATA: u32 = 0x23;

/// Ready for a byte, and nothing left to send.
const SERIAL_IDLE: u8 = 0x0c;

/// What is in the parallel port.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ParallelPort<'a> {
    #[default]
    Empty,
    /// A cartridge that holds only a ROM.
    Rom(&'a [u8]),
}

impl<'a> ParallelPort<'a> {
    /// A cartridge with this ROM. `None` if the size is not a power of two
    /// or is larger than the region (quirk 2).
    #[must_use]
    pub const fn with_rom(rom: &'a [u8]) -> Option<Self> {
        if rom.len().is_power_of_two() && rom.len() <= EXPANSION1_LEN as usize {
            Some(Self::Rom(rom))
        } else {
            None
        }
    }

    /// Reads a byte of region 1 (quirks 1 and 2).
    #[must_use]
    pub const fn read(self, offset: u32) -> u8 {
        match self {
            Self::Empty => 0xff,
            Self::Rom(rom) => rom[offset as usize % rom.len()],
        }
    }
}

/// The registers of region 2.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Expansion2 {
    boot_status: u8,
    serial_chip: bool,
}

pod_struct!(Expansion2 { 1 => boot_status: u8, 2 => serial_chip: bool });

impl Expansion2 {
    /// The region with or without the debug serial chip.
    #[must_use]
    pub const fn new(serial_chip: bool) -> Self {
        Self {
            boot_status: 0,
            serial_chip,
        }
    }

    /// The last value the firmware wrote to the boot status register.
    #[must_use]
    pub const fn boot_status(&self) -> u8 {
        self.boot_status
    }

    /// Reads a byte (quirks 1 and 3).
    #[must_use]
    pub const fn read(&self, offset: u32) -> u8 {
        if self.serial_chip && offset == SERIAL_STATUS {
            SERIAL_IDLE
        } else {
            0
        }
    }

    /// Writes a byte. Returns the byte that leaves the debug serial chip,
    /// if this write sends one (quirk 3).
    pub const fn write(&mut self, offset: u32, value: u8) -> Option<u8> {
        match offset {
            BOOT_STATUS => {
                self.boot_status = value;
                None
            }
            SERIAL_DATA if self.serial_chip => Some(value),
            _ => None,
        }
    }
}
