// SPDX-License-Identifier: MPL-2.0
//! Nintendo 64 Transfer Pak (NUS-019) protocol and register map.
//!
//! # Overview
//!
//! The Transfer Pak plugs into a controller's accessory connector and bridges
//! the 16-bit pak address space to a 64 KiB Game Boy cartridge bus through a
//! 16 KiB banked window (`doc-verified` \[1]\[2]\[3]).
//!
//! This module implements only the Transfer Pak's own registers and window
//! decoding. The Game Boy cartridge itself is supplied through
//! [`CartridgeSlot`] so `top-joybus` remains independent of any Game Boy
//! cartridge crate.
//!
//! # Register / port map
//!
//! ```text
//! Address           Read                                 Write (last byte of 32-byte payload)
//! 0x0000 to 0x7FFF  0x00                                 ignored
//! 0x8000 to 0x8FFF  0x84 when powered, 0x00 when off     0x84 power on, 0xFE power off
//! 0x9000 to 0x9FFF  0x00                                 ignored
//! 0xA000 to 0xAFFF  bank (0..=3) when powered, else 0x00 bank = value & 0x03 (when powered)
//! 0xB000 to 0xBFFF  status byte (see below)              access mode = value & 0x01 (when powered)
//! 0xC000 to 0xFFFF  GB bus[(bank << 14) | (addr & 3FFF)] GB bus write (when powered & access mode)
//! ```
//!
//! Status byte returned by `0xB000..=0xBFFF` (`doc-verified` \[1]\[2]\[3]):
//!
//! ```text
//! Bit   Mask  Name               Meaning
//! 7     0x80  CARTRIDGE_PRESENT  Game Boy cartridge inserted (when powered)
//! 6     0x40  NO_CARTRIDGE       no Game Boy cartridge inserted (when powered)
//! 3     0x08  RESET_RELEASED     cartridge out of reset
//! 2     0x04  RESETTING          cartridge resetting (cleared after first read)
//! 0     0x01  ACCESS_MODE        0xC000..=0xFFFF window enabled
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Writing `0x84` to `0x8000..=0x8FFF` turns cartridge power on and flags a
//!    reset pulse (`resetting = true`). Writing `0xFE` powers the cartridge off
//!    and clears `bank`, `access_mode`, and `resetting`. Other values are
//!    ignored (U-5198).
//! 2. While powered off, reads of `0x8000..=0xFFFF` return `0x00` and writes
//!    above `0x8FFF` are ignored (`doc-verified` \[1]\[2]).
//! 3. With a Game Boy cartridge inserted and power on, the first read of
//!    `0xB000..=0xBFFF` returns `0x8C` (or `0x8D` if access mode is enabled)
//!    and clears `RESETTING`, so subsequent reads return `0x88` (or `0x89`)
//!    (`single-source` \[1]; exact timing is U-5198).
//! 4. With no Game Boy cartridge inserted and power on, `0xB000..=0xBFFF`
//!    returns `0x40` and window accesses return `0x00` (`doc-verified` \[1]\[2]).
//! 5. Reads and writes in `0xC000..=0xFFFF` reach the Game Boy cartridge only
//!    when power is on, a cartridge is present, and `access_mode` is set.
//!    Addresses are mapped byte-by-byte to
//!    `(u16::from(bank) << 14) | (((address & 0x3FFF) + offset) & 0x3FFF)`,
//!    wrapping within the selected 16 KiB bank.
//!
//! # Known unknowns
//!
//! - U-5198: unrecognized power writes, exact `0xB000` reset bit timing,
//!   register mirroring in `0x8000..=0xBFFF`, sampled payload byte, bank reset
//!   behaviour, unmapped Game Boy bus pull-up value, and clocked mappers.
//!
//! # References
//!
//! 1. `TransferPakReference.md` (N64 Transfer Pak / NUS-019 hardware notes,
//!    <https://github.com/N64Homebrew/n64brew-docs> / community reference).
//!    Read 2026-12-25.
//! 2. libdragon, <https://github.com/DragonMinded/libdragon>,
//!    `src/joybus/tpak.c` (Transfer Pak power, bank, status, and window
//!    commands). Read 2026-12-25 for behaviour; no code was taken.
//! 3. N64brew wiki, *Transfer Pak*,
//!    <https://n64brew.dev/wiki/Transfer_Pak>. Read 2026-12-25.

/// Status bits returned from Transfer Pak register `0xB000..=0xBFFF`.
pub mod transfer_status {
    /// A Game Boy cartridge is inserted while the Transfer Pak is powered.
    pub const CARTRIDGE_PRESENT: u8 = 0x80;
    /// No Game Boy cartridge is inserted while the Transfer Pak is powered.
    pub const NO_CARTRIDGE: u8 = 0x40;
    /// The Game Boy cartridge is out of reset.
    pub const RESET_RELEASED: u8 = 0x08;
    /// The Game Boy cartridge is coming out of reset.
    pub const RESETTING: u8 = 0x04;
    /// Access to the `0xC000..=0xFFFF` Game Boy cartridge window is enabled.
    pub const ACCESS_MODE: u8 = 0x01;
}

/// Byte written to `0x8000..=0x8FFF` to power the Game Boy cartridge on.
pub const POWER_ON: u8 = 0x84;
/// Byte written to `0x8000..=0x8FFF` to power the Game Boy cartridge off.
pub const POWER_OFF: u8 = 0xFE;

/// A Game Boy cartridge bus plugged into a [`TransferPak`].
pub trait CartridgeSlot {
    fn read(&mut self, address: u16) -> u8;
    fn write(&mut self, address: u16, value: u8);
}

/// Dummy open-bus cartridge slot (returns `0xFF` and ignores writes), for
/// tests and callers that want an inserted-but-unmapped bus. A missing
/// cartridge is passed as `None` instead (which reads `0x00`).
impl CartridgeSlot for () {
    fn read(&mut self, _address: u16) -> u8 {
        0xFF
    }

    fn write(&mut self, _address: u16, _value: u8) {}
}

/// State of a Nintendo 64 Transfer Pak (NUS-019).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TransferPak {
    /// Whether power to the Game Boy cartridge slot is enabled.
    pub powered: bool,
    /// Selected 16 KiB bank (`0..=3`) of the 64 KiB Game Boy cartridge bus.
    pub bank: u8,
    /// Whether `0xC000..=0xFFFF` forwards reads and writes to the cartridge.
    pub access_mode: bool,
    /// Whether the next status read reports [`transfer_status::RESETTING`].
    pub resetting: bool,
}

impl TransferPak {
    /// Creates a powered-off Transfer Pak.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            powered: false,
            bank: 0,
            access_mode: false,
            resetting: false,
        }
    }

    /// Reads a block from `address`, optionally forwarding `0xC000..=0xFFFF`
    /// to `cart`.
    pub fn read(&mut self, address: u16, data: &mut [u8], cart: Option<&mut impl CartridgeSlot>) {
        match address {
            0x8000..=0x8FFF => data.fill(if self.powered { POWER_ON } else { 0 }),
            0xA000..=0xAFFF => data.fill(if self.powered { self.bank & 0x03 } else { 0 }),
            0xB000..=0xBFFF => data.fill(self.read_status(cart.is_some())),
            0xC000..=0xFFFF if self.powered && self.access_mode => {
                let Some(cart) = cart else {
                    data.fill(0);
                    return;
                };
                let bank_base = u16::from(self.bank & 0x03) << 14;
                let offset_base = address & 0x3FFF;
                for (index, slot) in (0u16..).zip(data.iter_mut()) {
                    let gb_address = bank_base | (offset_base.wrapping_add(index) & 0x3FFF);
                    *slot = cart.read(gb_address);
                }
            }
            _ => data.fill(0),
        }
    }

    /// Writes a block to `address`, optionally forwarding `0xC000..=0xFFFF`
    /// to `cart`.
    pub fn write(&mut self, address: u16, data: &[u8], cart: Option<&mut impl CartridgeSlot>) {
        match address {
            0x8000..=0x8FFF => {
                let Some(&value) = data.last() else {
                    return;
                };
                match value {
                    POWER_ON => {
                        self.powered = true;
                        self.resetting = true;
                    }
                    POWER_OFF => {
                        *self = Self::new();
                    }
                    _ => {}
                }
            }
            0xA000..=0xAFFF if self.powered => {
                if let Some(&value) = data.last() {
                    self.bank = value & 0x03;
                }
            }
            0xB000..=0xBFFF if self.powered => {
                if let Some(&value) = data.last() {
                    self.access_mode = value & 0x01 != 0;
                }
            }
            0xC000..=0xFFFF if self.powered && self.access_mode => {
                let Some(cart) = cart else {
                    return;
                };
                let bank_base = u16::from(self.bank & 0x03) << 14;
                let offset_base = address & 0x3FFF;
                for (index, &byte) in (0u16..).zip(data.iter()) {
                    let gb_address = bank_base | (offset_base.wrapping_add(index) & 0x3FFF);
                    cart.write(gb_address, byte);
                }
            }
            _ => {}
        }
    }

    /// Computes the status byte for `0xB000..=0xBFFF` and clears the transient
    /// resetting bit once observed with a cartridge present.
    fn read_status(&mut self, has_cart: bool) -> u8 {
        if !self.powered {
            return 0;
        }
        if !has_cart {
            return transfer_status::NO_CARTRIDGE;
        }
        let mut status = transfer_status::CARTRIDGE_PRESENT | transfer_status::RESET_RELEASED;
        if self.resetting {
            self.resetting = false;
            status |= transfer_status::RESETTING;
        }
        if self.access_mode {
            status |= transfer_status::ACCESS_MODE;
        }
        status
    }
}
