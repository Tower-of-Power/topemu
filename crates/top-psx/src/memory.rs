// SPDX-License-Identifier: MPL-2.0
//! The memories that a board fits on the PlayStation bus, and the choice of
//! the region that an address reaches.
//!
//! # Used in
//!
//! - Every console, as [`MemoryProfile::RETAIL`].
//! - The arcade boards that are built around the same processor package.
//!   They fit more RAM and a longer program ROM at the reset address.
//!
//! # Overview
//!
//! Two things decide what answers at an address. The registers of
//! [`crate::memctl`] say how large each RAM bank and each external region
//! looks. The chips on the board say how much is there. This module holds
//! the second part and joins the two. [`crate::map`] has the addresses that
//! no board can move.
//!
//! # Register / port map
//!
//! | Board | RAM, first and second bank | Program ROM |
//! |---|---|---|
//! | retail console | 2 MiB, none \[1] | 512 KiB \[1] |
//! | arcade boards | 4, 8 or 16 MiB in total \[2] | up to 4 MiB \[3] |
//!
//! # Behaviour and quirks
//!
//! 1. The RAM size register selects the bank first. The address inside the
//!    bank then repeats through the chips of that bank \[1] \[3].
//! 2. A second bank that is enabled but has no chips shows the first one,
//!    by the whole address. This is a `choice` (U-4581).
//! 3. RAM can answer in the first 8 MiB of a console. The boards with two
//!    banks of 8 MiB use the first 16 MiB \[3].
//! 4. A program ROM shorter than the window repeats through it \[3]. An
//!    access past the window raises a bus error and sets the address error
//!    flag of the region ([`crate::memctl`], quirk 6).
//! 5. On a console nothing answers from `0x1fc8_0000` up, whatever window
//!    the register has, and no flag is set (`choice`, U-4582).
//!
//! # Known unknowns
//!
//! - U-4581: reads of an enabled bank with no chips behind it.
//! - U-4582: read values and faults of unused addresses.
//!
//! # References
//!
//! 1. `psx-spx`, "Memory Map" and "Memory Control",
//!    <https://psx-spx.consoledev.net/memorymap/> and
//!    <https://psx-spx.consoledev.net/memorycontrol/>. Community
//!    specification.
//! 2. `docs/research/psx-arcade/README.md`, sections 3 to 7.
//! 3. MAME, read for behaviour:
//!    `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/devices/cpu/psx/psx.cpp:1354-1449`.

use crate::{
    map::{FIRMWARE_BASE, FIRMWARE_LEN, RAM_LEN, RAM_WINDOW, Region, decode_outside_memories},
    memctl::{MemoryControl, RamBanks},
};

/// The longest program ROM that the address range can show \[3].
pub const PROGRAM_SPAN: u32 = 0x0040_0000;
/// The largest RAM bank that the RAM size register can select \[1].
pub const LARGEST_BANK: u32 = 0x0080_0000;

/// The RAM and the program ROM of a board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoryProfile {
    /// Bytes fitted in each bank.
    banks: [u32; 2],
    /// The address where RAM ends whatever the register says (quirk 3).
    ram_limit: u32,
    /// Bytes of the program ROM.
    program: u32,
    /// Bytes from the reset address that can reach the program ROM.
    program_span: u32,
}

impl MemoryProfile {
    /// Every console.
    pub const RETAIL: Self = Self {
        banks: [RAM_LEN, 0],
        ram_limit: RAM_WINDOW,
        program: FIRMWARE_LEN,
        program_span: FIRMWARE_LEN,
    };

    /// A board with these bytes in the two RAM banks and this length of
    /// program ROM. `None` if a length is not a power of two, a bank is
    /// larger than the register can select, or the ROM is longer than its
    /// address range. Only the second bank can be empty.
    #[must_use]
    pub const fn board(banks: [u32; 2], program: u32) -> Option<Self> {
        let [first, second] = banks;
        if first.is_power_of_two()
            && first <= LARGEST_BANK
            && (second == 0 || second.is_power_of_two())
            && second <= LARGEST_BANK
            && program.is_power_of_two()
            && program <= PROGRAM_SPAN
        {
            Some(Self {
                banks,
                ram_limit: 2 * LARGEST_BANK,
                program,
                program_span: PROGRAM_SPAN,
            })
        } else {
            None
        }
    }

    /// Bytes of RAM on the board. The second bank follows the first.
    #[must_use]
    pub const fn ram_len(&self) -> u32 {
        self.banks[0] + self.banks[1]
    }

    /// Bytes of the program ROM.
    #[must_use]
    pub const fn program_len(&self) -> u32 {
        self.program
    }

    /// The first physical address after RAM while the register selects
    /// `enabled` (quirk 3).
    #[must_use]
    #[inline]
    pub const fn ram_end(&self, enabled: RamBanks) -> u32 {
        let end = enabled.end();
        if end < self.ram_limit {
            end
        } else {
            self.ram_limit
        }
    }

    /// The byte of RAM at a physical address before [`Self::ram_end`], while
    /// the register selects `enabled` (quirks 1 and 2).
    #[must_use]
    #[inline]
    pub const fn ram_fold(&self, physical: u32, enabled: RamBanks) -> u32 {
        let [first, second] = self.banks;
        if second == 0 || physical < enabled.first {
            physical & (first - 1)
        } else {
            first + ((physical - enabled.first) & (second - 1))
        }
    }

    /// The byte of RAM at a physical address while the register selects
    /// `enabled`, or `None` where no RAM answers (quirks 1 to 3).
    #[must_use]
    #[inline]
    pub const fn ram_offset(&self, physical: u32, enabled: RamBanks) -> Option<u32> {
        if physical < self.ram_end(enabled) {
            Some(self.ram_fold(physical, enabled))
        } else {
            None
        }
    }

    /// The region that a physical address reaches on this board with the
    /// present register values, or `None` if the access raises a bus error.
    /// Then the address error flag of the region is set (quirk 4). Offsets
    /// of RAM and of the program ROM count from the first byte of the chips.
    #[must_use]
    #[inline]
    pub fn select(&self, control: &mut MemoryControl, physical: u32) -> Option<Region> {
        if let Some(offset) = self.ram_offset(physical, control.ram_banks()) {
            return Some(Region::Ram(offset));
        }
        let program = physical.wrapping_sub(FIRMWARE_BASE);
        let region = if program < self.program_span {
            Region::Firmware(program)
        } else {
            decode_outside_memories(physical)
        };
        if region == Region::Unmapped {
            return None;
        }
        if control.in_window(region) {
            return Some(match region {
                Region::Firmware(offset) => Region::Firmware(offset & (self.program - 1)),
                other => other,
            });
        }
        if let Some(register) = MemoryControl::governing(region) {
            control.flag_address_error(register);
        }
        None
    }
}
