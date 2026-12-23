// SPDX-License-Identifier: MPL-2.0
//! Address priority, `INPTCTRL` and the CPU cycle length, for the map
//! specified in `board.rs`.

use top_a2600::cart::Cartridge;
use top_bus::a7800::MemoryRegion;
use top_cart::a7800::mapper::BusMaster;
use top_maria::{DmaAccess, DmaMemory};
use top_state::Pod;
use top_time::A7800Timebase;

use crate::{board::Bus, cart::CartridgeInspect, guest::GuestRam};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Control {
    #[id(1)]
    pub bits: u8,
    #[id(2)]
    pub writes: u8,
}

impl Default for Control {
    fn default() -> Self {
        Self::COLD
    }
}

impl Control {
    /// Only a power cycle gives these values.
    pub const COLD: Self = Self {
        // `INPTCTRL` powers on unlocked, with MARIA off, the BIOS mapped and
        // MARIA's picture selected (`board.rs`, consensus [1][2][6]).
        bits: 0,
        // The `HALT` gate counts writes since power-on (`board.rs` quirk 11).
        writes: 0,
    };

    pub const fn locked(self) -> bool {
        self.bits & 1 != 0
    }

    pub const fn maria(self) -> bool {
        self.bits & 2 != 0
    }

    pub const fn dma_allowed(self) -> bool {
        self.maria() && self.writes == 2
    }

    pub const fn bios(self) -> bool {
        self.bits & 4 == 0
    }

    pub const fn tia_video(self) -> bool {
        self.bits & 8 != 0
    }

    pub const fn fallback(self) -> bool {
        self.locked() && !self.maria()
    }

    pub fn write(&mut self, data: u8) {
        self.bits = data & 15;
        self.writes = (self.writes + 1).min(2);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum Target {
    Tia = 0,
    Maria = 1,
    Sram = 2,
    Riot = 3,
    Bios = 4,
    Cart = 5,
    #[default]
    Open = 6,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct MemoryLocation {
    pub region: MemoryRegion,
    pub offset: usize,
}

/// Resolved DMA target and optional offset into the stripped cartridge payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DmaTarget {
    pub device: Target,
    pub device_address: u16,
    pub cart_rom: Option<usize>,
    pub memory: Option<MemoryLocation>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub struct Decode {
    #[id(1)]
    pub target: Target,
    #[id(2)]
    pub address: u16,
    #[id(3)]
    pub inptctrl: bool,
}

impl Decode {
    pub const fn new(control: Control, address: u16, master: BusMaster, read: bool) -> Self {
        let pins = address & 0x1fff;
        let (target, selected) = if control.maria() {
            match address {
                0..=0x31f if address & 0xe0 == 0 => (Target::Tia, address & 31),
                0x20..=0x33f if address & 0xe0 == 0x20 => (Target::Maria, address & 31),
                0x0040..=0x00ff | 0x0140..=0x01ff => (Target::Sram, address + 0x800),
                0x1800..=0x27ff => (Target::Sram, address - 0x1800),
                0x0280..=0x02ff | 0x0380..=0x03ff => (Target::Riot, 0x200 | (address & 0x7f)),
                0x0480..=0x04ff | 0x0580..=0x05ff => (Target::Riot, address & 0x7f),
                0xc000..=0xffff if read && control.bios() => (Target::Bios, address),
                _ => (Target::Cart, address),
            }
        } else if read && control.bios() && address >= 0xc000 {
            (Target::Bios, address)
        } else if pins & 0x1000 != 0 {
            if control.bios() {
                (Target::Open, pins)
            } else {
                (Target::Cart, pins)
            }
        } else if pins & 0x80 == 0 {
            (Target::Tia, pins & 0x3f)
        } else {
            (Target::Riot, pins)
        };
        let latch_window = if control.maria() {
            address & 0xfce0 == 0
        } else {
            pins & 0x1ce0 == 0
        };
        Self {
            target,
            address: selected,
            inptctrl: !read
                && matches!(master, BusMaster::Sally)
                && !control.locked()
                && latch_window,
        }
    }

    pub const fn period(self, control: Control) -> u64 {
        if !control.maria() || matches!(self.target, Target::Riot | Target::Tia) {
            A7800Timebase::CPU_SLOW
        } else {
            A7800Timebase::CPU_FAST
        }
    }
}

impl Bus {
    pub fn peek(&self, decode: Decode, master: BusMaster, maria_status: u8, at: u64) -> u8 {
        match decode.target {
            Target::Sram => self.ram.bytes()[usize::from(decode.address)],
            Target::Bios => self.bios.read(decode.address),
            Target::Tia => self.tia_read(decode.address, at),
            Target::Maria => {
                if decode.address == 8 {
                    maria_status
                } else {
                    0
                }
            }
            Target::Riot => self
                .riot
                .peek(decode.address, self.swcha(), self.ports.switches),
            Target::Cart if self.compat_cart.is_some() => {
                let pins = decode.address & 0x1fff;
                if pins & 0x1000 != 0 && !self.control.bios() {
                    self.compat_cart
                        .as_ref()
                        .map_or(self.residue, |cart| cart.peek(pins, self.residue))
                } else {
                    self.residue
                }
            }
            Target::Cart if self.control.fallback() => self.residue,
            Target::Cart => self
                .read_expansion(master, decode.address)
                .or_else(|| self.sound.read(decode.address))
                .or_else(|| self.cart.read(master, decode.address))
                .unwrap_or(self.residue),
            Target::Open => self.residue,
        }
    }

    pub fn read_expansion(&self, master: BusMaster, address: u16) -> Option<u8> {
        let hsc = self.hsc.as_ref().filter(|_| self.control.maria())?;
        match &self.xm {
            Some(xm) => xm.read(hsc, address, master),
            None => hsc.read(address),
        }
    }

    pub fn debug_cart_rom(&self, master: BusMaster, address: u16) -> Option<usize> {
        if self.compat_cart.is_some() {
            return (!self.control.bios())
                .then(|| self.rom_offset(master, address))
                .flatten();
        }
        if self.control.fallback() {
            return None;
        }
        if self.read_expansion(master, address).is_some() || self.sound.read(address).is_some() {
            None
        } else {
            self.cart.mapped_rom_offset(master, address)
        }
    }

    pub fn debug_memory(
        &self,
        decode: Decode,
        master: BusMaster,
        read: bool,
    ) -> Option<MemoryLocation> {
        use MemoryRegion::{Bios, ConsoleRam, HscRom, HscSram, Maria, RiotIo, RiotRam, TiaShadow};
        let address = decode.address;
        let offset = usize::from(address);
        let (region, offset) = match decode.target {
            Target::Sram => (ConsoleRam, offset),
            Target::Riot if address & 0x200 == 0 => (RiotRam, offset & 0x7f),
            Target::Riot => (RiotIo, offset & 0x1f),
            Target::Maria => (Maria, offset),
            Target::Tia
                if !read
                    && (self.control.fallback()
                        || address == 1
                        || (self.control.locked()
                            && self.control.maria()
                            && top_tia::audio::Audio::decodes(address.to_le_bytes()[0]))) =>
            {
                (TiaShadow, offset)
            }
            Target::Bios => (Bios, self.bios.bytes().len().checked_sub(0x10000 - offset)?),
            // XM should resolve its backing offset here before the cart.
            Target::Cart if self.control.maria() && self.hsc.is_some() => match address {
                0x1000..=0x17ff => (HscSram, offset & 0x07ff),
                0x3000..=0x3fff => {
                    if !read {
                        return None;
                    }
                    (HscRom, offset & 0x0fff)
                }
                _ => return self.debug_cartridge_memory(master, address, read),
            },
            Target::Cart => return self.debug_cartridge_memory(master, address, read),
            _ => return None,
        };
        Some(MemoryLocation { region, offset })
    }

    fn debug_cartridge_memory(
        &self,
        master: BusMaster,
        address: u16,
        read: bool,
    ) -> Option<MemoryLocation> {
        use MemoryRegion::{CartridgeRam, CartridgeRom};
        if let Some(cart) = &self.compat_cart {
            if self.control.bios() {
                return None;
            }
            let backing = cart.backing(address & 0x1fff, !read)?;
            let region = if backing.space == top_a2600::BACKING_ROM {
                CartridgeRom
            } else {
                CartridgeRam
            };
            return Some(MemoryLocation {
                region,
                offset: backing.offset as usize,
            });
        }
        if self.control.fallback() {
            return None;
        }
        let (region, offset) = if read {
            if self.sound.read(address).is_some() {
                return None;
            }
            if let Some(offset) = self.cart.ram_read_offset(master, address) {
                (CartridgeRam, offset)
            } else {
                (CartridgeRom, self.cart.rom_offset(master, address)?)
            }
        } else {
            if self.sound.selects_write(address) {
                return None;
            }
            (CartridgeRam, self.cart.ram_write_offset(address)?)
        };
        Some(MemoryLocation { region, offset })
    }

    pub fn dma_memory(&mut self, maria_status: u8, at: u64) -> MariaMemory<'_> {
        MariaMemory {
            bus: self,
            maria_status,
            at,
        }
    }
}

pub struct MariaMemory<'a> {
    bus: &'a mut Bus,
    maria_status: u8,
    at: u64,
}

impl MariaMemory<'_> {
    pub fn guest_storage(&self, access: DmaAccess) -> (Option<GuestRam>, bool) {
        if access.forced_zero() {
            return (None, false);
        }
        let decode = Decode::new(self.bus.control, access.address, BusMaster::Maria, true);
        self.bus.guest_storage(decode, BusMaster::Maria, true)
    }

    pub fn target(&self, access: DmaAccess) -> Option<DmaTarget> {
        if access.forced_zero() {
            return None;
        }
        let decode = Decode::new(self.bus.control, access.address, BusMaster::Maria, true);
        let memory = self.bus.debug_memory(decode, BusMaster::Maria, true);
        let cart_rom = memory
            .filter(|loc| loc.region == MemoryRegion::CartridgeRom)
            .map(|loc| loc.offset);
        Some(DmaTarget {
            device: decode.target,
            device_address: decode.address,
            cart_rom,
            memory,
        })
    }
}

impl DmaMemory for MariaMemory<'_> {
    fn read_dma(&mut self, access: DmaAccess) -> u8 {
        let decode = Decode::new(self.bus.control, access.address, BusMaster::Maria, true);
        let data = self
            .bus
            .peek(decode, BusMaster::Maria, self.maria_status, self.at);
        self.bus.residue = data;
        data
    }
}
