// SPDX-License-Identifier: MPL-2.0
//! Address priority and INPTCTRL routing for the map specified in `board.rs`.

use top_6502::{Direction, Proposal};
use top_a2600::cart::Cartridge;
use top_bus::a7800::MemoryRegion;
use top_maria::{DmaAccess, DmaMemory};
use top_state::Pod;
use top_time::A7800Timebase;

use super::{BusMaster, CartridgeInspect, Machine, board::Bus, guest::GuestRam, video::FrameEnd};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub(super) struct Control {
    #[id(1)]
    pub(super) bits: u8,
    #[id(2)]
    pub(super) writes: u8,
}

impl Control {
    pub(super) const fn locked(self) -> bool {
        self.bits & 1 != 0
    }

    pub(super) const fn maria(self) -> bool {
        self.bits & 2 != 0
    }

    pub(super) const fn dma_allowed(self) -> bool {
        self.maria() && self.writes == 2
    }

    pub(super) const fn bios(self) -> bool {
        self.bits & 4 == 0
    }

    pub(super) const fn tia_video(self) -> bool {
        self.bits & 8 != 0
    }

    pub(super) const fn fallback(self) -> bool {
        self.locked() && !self.maria()
    }

    fn write(&mut self, data: u8) {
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub(super) struct Decode {
    #[id(1)]
    pub(super) target: Target,
    #[id(2)]
    pub(super) address: u16,
    #[id(3)]
    pub(super) inptctrl: bool,
}

impl Decode {
    pub(super) const fn new(control: Control, address: u16, master: BusMaster, read: bool) -> Self {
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

    pub(super) const fn period(self, control: Control) -> u64 {
        if !control.maria() || matches!(self.target, Target::Riot | Target::Tia) {
            A7800Timebase::CPU_SLOW
        } else {
            A7800Timebase::CPU_FAST
        }
    }
}

impl Bus {
    fn peek(&self, decode: Decode, master: BusMaster, maria_status: u8, at: u64) -> u8 {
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

    pub(super) fn read_expansion(&self, master: BusMaster, address: u16) -> Option<u8> {
        let hsc = self.hsc.as_ref().filter(|_| self.control.maria())?;
        match &self.xm {
            Some(xm) => xm.read(hsc, address, master),
            None => hsc.read(address),
        }
    }

    pub(super) fn debug_cart_rom(&self, master: BusMaster, address: u16) -> Option<usize> {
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

    pub(super) fn debug_memory(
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

    pub(super) fn dma_memory(&mut self, maria_status: u8, at: u64) -> MariaMemory<'_> {
        MariaMemory {
            bus: self,
            maria_status,
            at,
        }
    }
}

pub(super) struct MariaMemory<'a> {
    bus: &'a mut Bus,
    maria_status: u8,
    at: u64,
}

impl MariaMemory<'_> {
    pub(super) fn guest_storage(&self, access: DmaAccess) -> (Option<GuestRam>, bool) {
        if access.forced_zero() {
            return (None, false);
        }
        let decode = Decode::new(self.bus.control, access.address, BusMaster::Maria, true);
        self.bus.guest_storage(decode, BusMaster::Maria, true)
    }

    pub(super) fn target(&self, access: DmaAccess) -> Option<super::DmaTarget> {
        if access.forced_zero() {
            return None;
        }
        let decode = Decode::new(self.bus.control, access.address, BusMaster::Maria, true);
        let memory = self.bus.debug_memory(decode, BusMaster::Maria, true);
        let cart_rom = memory
            .filter(|loc| loc.region == MemoryRegion::CartridgeRom)
            .map(|loc| loc.offset);
        Some(super::DmaTarget {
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

impl Machine {
    pub(super) fn peek(&self, decode: Decode, address: u16, master: BusMaster, at: u64) -> u8 {
        if matches!(master, BusMaster::Maria) && address < 0x20 {
            return 0;
        }
        let maria_status = if decode.target == Target::Maria && decode.address == 8 {
            self.maria.read_register(8)
        } else {
            0
        };
        self.bus.peek(decode, master, maria_status, at)
    }

    pub(super) fn transfer_cpu(&mut self, decoded: Decode, mut proposal: Proposal, at: u64) -> u8 {
        if self.bus.compat_cart.is_none() || self.bus.control.bios() {
            return self.transfer(decoded, proposal.pin_address, proposal.direction, at);
        }
        let address = proposal.pin_address;
        proposal.pin_address &= 0x1fff;
        let cart = self.bus.compat_cart.as_mut().expect("connected cartridge");
        cart.clock(at, self.parameters.timebase.ticks_per_second());
        cart.address(proposal);
        let data = if decoded.target == Target::Cart
            && proposal.pin_address & 0x1000 != 0
            && proposal.direction == Direction::Read
        {
            cart.read(proposal.pin_address, self.bus.residue)
        } else {
            self.transfer(decoded, address, proposal.direction, at)
        };
        if let Some(cart) = &mut self.bus.compat_cart {
            cart.data(proposal, data);
        }
        self.bus.residue = data;
        data
    }

    pub(super) fn transfer(
        &mut self,
        decoded: Decode,
        address: u16,
        direction: Direction,
        at: u64,
    ) -> u8 {
        let data = match direction {
            Direction::Read if decoded.target == Target::Riot => {
                let bus = &mut self.bus;
                bus.riot
                    .read(decoded.address, bus.swcha(), bus.ports.switches)
            }
            Direction::Read => self.peek(decoded, address, BusMaster::Sally, at),
            Direction::Write(data) => {
                self.write(decoded, data, at);
                data
            }
        };
        self.bus.residue = data;
        data
    }

    fn write(&mut self, decoded: Decode, data: u8, at: u64) {
        let control = self.bus.control;
        if decoded.inptctrl {
            self.bus.control.write(data);
            self.maria.set_board_enabled(self.bus.control.dma_allowed());
            if !self.bus.control.dma_allowed() {
                self.board.dma_grant = None;
                self.board.nmi_edge = false;
            }
            let tia = self.bus.control.tia_video();
            self.board.tia_selected |= tia;
            self.board.maria_selected |= !tia;
            if self.bus.control.fallback() {
                self.board.handoff = Some(at + 1);
                self.bus.tia.video.timing.restart_field_detection();
                self.board
                    .end_frame(at + 1, FrameEnd::Atari2600HandOff, false, tia);
            }
        }
        match decoded.target {
            Target::Sram => {
                assert!(self.bus.ram.set(usize::from(decoded.address), data));
            }
            Target::Maria => self.maria.write_register(decoded.address, data),
            Target::Riot => {
                let before = self.bus.riot.port_a_outputs();
                self.bus.riot.write(decoded.address, data);
                self.bus
                    .port_a_changed(before, at, self.parameters.timebase);
            }
            Target::Tia => {
                let register = u8::try_from(decoded.address).expect("decoded TIA register");
                if control.fallback()
                    || register == 1
                    || (control.locked()
                        && control.maria()
                        && top_tia::audio::Audio::decodes(register))
                {
                    self.bus.tia.pending = Some([register, data]);
                }
            }
            Target::Cart if self.bus.compat_cart.is_none() && !control.fallback() => {
                let expansion_claimed = control.maria()
                    && self
                        .bus
                        .hsc
                        .as_mut()
                        .is_some_and(|hsc| match &mut self.bus.xm {
                            Some(xm) => xm.write(hsc, decoded.address, data),
                            None => hsc.write(decoded.address, data),
                        });
                if !(expansion_claimed || self.bus.sound.write(decoded.address, data)) {
                    self.bus.cart.write(decoded.address, data);
                }
                #[cfg(test)]
                if let Some((pokey, _)) = &mut self.bus.test_pokey
                    && decoded.address == 0x044e
                {
                    pokey.write(14, data);
                }
            }
            Target::Bios | Target::Open | Target::Cart => {}
        }
        self.bus.publish_triggers();
    }
}
