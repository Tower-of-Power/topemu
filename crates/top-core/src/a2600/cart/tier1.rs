// SPDX-License-Identifier: MPL-2.0
//! Tier-1 cartridge windows and latches (cartridge specification §§1–5).

use alloc::{boxed::Box, collections::VecDeque};
use top_6502::{Direction, Proposal};
use top_state::{MemBlock, MemClass, MemId, Pod, file::PowerOn};

use super::{Bank, BankWindow, Cartridge, Hotspot, MapperError, Scheme};

const HOTSPOT_CAPACITY: usize = 64;

#[derive(Clone, Copy, Pod)]
pub struct Latches {
    #[id(1)]
    rom: [u8; 3],
    #[id(2)]
    high_ram: u8,
    #[id(3)]
    fe_armed: bool,
}

impl Latches {
    pub(in crate::a2600) fn valid(self, scheme: Scheme, bank_count: u16) -> bool {
        u16::from(self.rom[0]) < bank_count
            && if scheme == Scheme::E0 {
                self.rom[1] < 8 && self.rom[2] < 8
            } else {
                self.rom[1..] == [0, 0]
            }
            && if scheme == Scheme::E7 {
                self.high_ram < 4
            } else {
                self.high_ram == 0
            }
            && (!self.fe_armed || scheme == Scheme::Fe)
    }
}

/// A tier-1 cartridge with optional debugger history.
pub struct Mapper {
    scheme: Scheme,
    rom: Box<[u8]>,
    boot_latches: Latches,
    cv_ram_image: Option<Box<[u8]>>,
    pub(in crate::a2600) latches: Latches,
    pub(in crate::a2600) ram: Option<MemBlock>,
    hotspots: Option<VecDeque<Hotspot>>,
}

impl Mapper {
    /// Initialize documented boot banks and seed the physical RAM. Enabling
    /// boot bank variation derives movable banks from the same durable seed.
    ///
    /// # Errors
    /// Rejects unsupported schemes and images with invalid geometry.
    ///
    /// # Panics
    /// Panics if the allocated RAM disagrees with the validated geometry.
    pub fn new(
        scheme: Scheme,
        mut rom: Box<[u8]>,
        path: [u8; 4],
        power: PowerOn,
        vary_banks: bool,
    ) -> Result<Self, MapperError> {
        scheme.validate(&rom)?;
        let ram_len = match scheme {
            Scheme::Rom4KSc | Scheme::F8Sc | Scheme::F6Sc | Scheme::F4Sc => 128,
            Scheme::Fa => 256,
            Scheme::Cv => 1024,
            Scheme::E7 => 2048,
            _ => 0,
        };
        let ram = (ram_len != 0)
            .then(|| MemBlock::new(MemId { path, key: 1 }, MemClass::Volatile, ram_len));
        let cv_ram_image = (scheme == Scheme::Cv && rom.len() == 4096).then(|| rom[..1024].into());
        match (scheme, rom.len()) {
            (Scheme::Rom2K, 4096) => rom = rom[..2048].into(),
            (Scheme::Rom4K, 8192) => rom = rom[..4096].into(),
            (Scheme::Cv, 4096) => rom = rom[2048..].into(),
            (Scheme::Rom2K | Scheme::Cv, len) if !len.is_power_of_two() => {
                // R-CART specifies zero padding for 2K. CV follows it pending U-1459.
                let mut padded = rom.into_vec();
                padded.resize(len.next_power_of_two(), 0);
                rom = padded.into_boxed_slice();
            }
            _ => {}
        }
        let latches = Latches {
            rom: match scheme {
                Scheme::E0 => [4, 5, 6],
                Scheme::F8 | Scheme::F8Sc => [1, 0, 0],
                Scheme::Fa => [2, 0, 0],
                _ => [0; 3],
            },
            high_ram: 0,
            fe_armed: false,
        };
        let mut mapper = Self {
            scheme,
            rom,
            boot_latches: latches,
            cv_ram_image,
            latches,
            ram,
            hotspots: None,
        };
        if vary_banks {
            let windows = if scheme == Scheme::E0 { 3 } else { 1 };
            let count = mapper.bank_count();
            for (i, bank) in mapper.latches.rom[..windows].iter_mut().enumerate() {
                *bank = select_bank(power.byte(path, 2, 1, i as u64), count);
            }
            if scheme == Scheme::E7 {
                mapper.latches.high_ram = power.byte(path, 2, 2, 0) & 3;
            }
        }
        mapper.boot_latches = mapper.latches;
        mapper.power_cycle(power);
        Ok(mapper)
    }

    pub(in crate::a2600) fn power_cycle(&mut self, power: PowerOn) {
        self.restore(self.boot_latches);
        if let Some(ram) = &mut self.ram {
            if let Some(image) = &self.cv_ram_image {
                assert!(ram.write(0, image));
            } else {
                let path = ram.id().path;
                for i in 0..ram.len() {
                    assert!(ram.set(i, power.byte(path, 1, 1, i as u64)));
                }
            }
        }
    }

    pub(in crate::a2600) fn bank_count(&self) -> u16 {
        let size = match self.scheme {
            Scheme::Rom2K | Scheme::Cv => return 1,
            Scheme::E0 => 1024,
            Scheme::E7 | Scheme::ThreeF => 2048,
            _ => 4096,
        };
        u16::try_from(self.rom.len() / size).expect("at most 256 ROM banks")
    }

    fn last_bank(&self) -> u8 {
        u8::try_from(self.bank_count() - 1).expect("last ROM bank fits in a byte")
    }

    pub fn set_hotspot_logging(&mut self, enabled: bool) {
        if enabled != self.hotspots.is_some() {
            self.hotspots = enabled.then(|| VecDeque::with_capacity(HOTSPOT_CAPACITY));
        }
    }

    pub(in crate::a2600) fn restore(&mut self, latches: Latches) {
        self.latches = latches;
        if let Some(log) = self.hotspots.as_mut() {
            log.clear();
        }
    }

    fn log(&mut self, cycle: Proposal, window: BankWindow) {
        if let Some(log) = self.hotspots.as_mut() {
            if log.len() == HOTSPOT_CAPACITY {
                log.pop_front();
            }
            log.push_back(Hotspot { cycle, window });
        }
    }

    fn select_rom(&mut self, cycle: Proposal, slot: usize, bank: u8) {
        self.latches.rom[slot] = bank;
        let window = match self.scheme {
            Scheme::E0 => {
                let base = 0x1000 + u16::try_from(slot).expect("E0 slot") * 1024;
                rom_window(base, base + 1023, bank)
            }
            Scheme::E7 if bank == self.last_bank() => ram_window(0x1000, 0x17ff, 0),
            Scheme::E7 | Scheme::ThreeF => rom_window(0x1000, 0x17ff, bank),
            _ => rom_window(self.linear_rom_start(), 0x1fff, bank),
        };
        self.log(cycle, window);
    }

    fn linear_rom_start(&self) -> u16 {
        match self.scheme {
            Scheme::Rom4KSc | Scheme::F8Sc | Scheme::F6Sc | Scheme::F4Sc => 0x1100,
            Scheme::Fa => 0x1200,
            _ => 0x1000,
        }
    }

    fn ram_port(&self, address: u16) -> Option<Port> {
        match (self.scheme, address) {
            (Scheme::Rom4KSc | Scheme::F8Sc | Scheme::F6Sc | Scheme::F4Sc, 0x1000..=0x10ff) => {
                Some(split(address, 128, 0))
            }
            (Scheme::Fa, 0x1000..=0x11ff) => Some(split(address, 256, 0)),
            (Scheme::E7, 0x1000..=0x17ff) if self.latches.rom[0] == self.last_bank() => {
                Some(split(address, 1024, 0))
            }
            (Scheme::E7, 0x1800..=0x19ff) => Some(split(
                address,
                256,
                1024 + usize::from(self.latches.high_ram) * 256,
            )),
            (Scheme::Cv, 0x1000..=0x17ff) => Some(split(address ^ 0x0400, 1024, 0)),
            _ => None,
        }
    }

    fn rom_offset(&self, address: u16) -> usize {
        let addr = usize::from(address);
        let low_bank = usize::from(self.latches.rom[0]);
        match self.scheme {
            Scheme::Rom2K | Scheme::Cv => addr & (self.rom.len() - 1),
            Scheme::E0 => {
                let slot = (addr >> 10) & 3;
                let bank = self.latches.rom.as_slice().get(slot).copied().unwrap_or(7);
                usize::from(bank) * 1024 + (addr & 1023)
            }
            Scheme::E7 | Scheme::ThreeF => {
                let bank = if addr & 2048 == 0 {
                    low_bank
                } else {
                    usize::from(self.last_bank())
                };
                bank * 2048 + (addr & 2047)
            }
            _ => low_bank * 4096 + (addr & 4095),
        }
    }
}

fn select_bank(byte: u8, count: u16) -> u8 {
    // The remainder cannot exceed the byte supplied by the bus.
    (u16::from(byte) % count).to_le_bytes()[0]
}

enum Port {
    Read(usize),
    Write(usize),
}

fn split(address: u16, size: usize, base: usize) -> Port {
    let addr = usize::from(address);
    let offset = base + (addr & (size - 1));
    if addr & size == 0 {
        Port::Write(offset)
    } else {
        Port::Read(offset)
    }
}

const fn rom_window(start: u16, end: u16, bank: u8) -> BankWindow {
    BankWindow {
        start,
        end,
        bank: Bank::Rom(bank),
    }
}

const fn ram_window(start: u16, end: u16, bank: u8) -> BankWindow {
    BankWindow {
        start,
        end,
        bank: Bank::Ram(bank),
    }
}

impl Cartridge for Mapper {
    fn address(&mut self, cycle: Proposal) {
        let addr = cycle.pin_address;
        let bank = match (self.scheme, addr) {
            (Scheme::F8 | Scheme::F8Sc | Scheme::Fa, 0x1ff8..=0x1ffa)
                if addr != 0x1ffa || self.scheme == Scheme::Fa =>
            {
                addr - 0x1ff8
            }
            (Scheme::F6 | Scheme::F6Sc, 0x1ff6..=0x1ff9) => addr - 0x1ff6,
            (Scheme::F4 | Scheme::F4Sc, 0x1ff4..=0x1ffb) => addr - 0x1ff4,
            (Scheme::E0, 0x1fe0..=0x1ff7) => {
                self.select_rom(cycle, usize::from((addr - 0x1fe0) >> 3), (addr & 7) as u8);
                return;
            }
            (Scheme::E7, 0x1fe0..=0x1fe7) => match (self.bank_count(), addr & 7) {
                (4, 0..=3) => return,
                (4, index) => index - 4,
                (6, 0..=1) => addr & 1,
                (6, index) => index - 2,
                (_, index) => index,
            },
            (Scheme::E7, 0x1fe8..=0x1feb) => {
                self.latches.high_ram = (addr & 3) as u8;
                self.log(cycle, ram_window(0x1800, 0x19ff, 1 + self.latches.high_ram));
                return;
            }
            (Scheme::Ua | Scheme::UaSw, _) => {
                let bank = match addr & 0x1260 {
                    0x0220 => 0,
                    0x0240 => 1,
                    _ => return,
                };
                bank ^ u16::from(self.scheme == Scheme::UaSw)
            }
            (Scheme::S0840, _) => match addr & 0x1840 {
                0x0800 => 0,
                0x0840 => 1,
                _ => return,
            },
            _ => return,
        };
        self.select_rom(cycle, 0, bank.to_le_bytes()[0]);
    }

    fn read(&mut self, address: u16, residue: u8) -> u8 {
        self.peek(address, residue)
    }

    fn peek(&self, address: u16, residue: u8) -> u8 {
        if address & 0x1000 == 0 {
            return residue;
        }
        match self.ram_port(address) {
            Some(Port::Read(offset)) => self.ram()[offset],
            Some(Port::Write(_)) => residue,
            None => self.rom[self.rom_offset(address)],
        }
    }

    fn data(&mut self, cycle: Proposal, byte: u8) {
        if let Some(Port::Write(offset)) = self.ram_port(cycle.pin_address) {
            assert!(
                self.ram
                    .as_mut()
                    .expect("decoded cartridge RAM")
                    .set(offset, byte)
            );
        }
        match self.scheme {
            Scheme::Fe if self.latches.fe_armed => {
                self.latches.fe_armed = false;
                self.select_rom(cycle, 0, u8::from(byte & 0x20 == 0));
            }
            Scheme::Fe => self.latches.fe_armed = cycle.pin_address == 0x01fe,
            Scheme::ThreeF
                if cycle.pin_address <= 0x003f
                    && matches!(cycle.direction, Direction::Write(_)) =>
            {
                self.select_rom(cycle, 0, select_bank(byte, self.bank_count()));
            }
            _ => {}
        }
    }

    fn banks(&self) -> [Option<BankWindow>; 4] {
        let mut windows = [None; 4];
        let mut slots = windows.iter_mut();
        let mut visit = |window| *slots.next().expect("mapper window capacity") = Some(window);
        let start = self.linear_rom_start();
        let low = self.latches.rom[0];
        let last = self.last_bank();
        match self.scheme {
            Scheme::E0 => {
                for (i, bank) in self.latches.rom.into_iter().chain([7]).enumerate() {
                    let base = 0x1000 + u16::try_from(i).expect("E0 slot") * 1024;
                    visit(rom_window(base, base + 1023, bank));
                }
            }
            Scheme::E7 => {
                visit(if low == last {
                    ram_window(0x1000, 0x17ff, 0)
                } else {
                    rom_window(0x1000, 0x17ff, low)
                });
                visit(ram_window(0x1800, 0x19ff, 1 + self.latches.high_ram));
                visit(rom_window(0x1a00, 0x1fff, last));
            }
            Scheme::ThreeF => {
                visit(rom_window(0x1000, 0x17ff, low));
                visit(rom_window(0x1800, 0x1fff, last));
            }
            Scheme::Cv => {
                visit(ram_window(0x1000, 0x17ff, 0));
                visit(rom_window(0x1800, 0x1fff, 0));
            }
            _ => {
                if start > 0x1000 {
                    visit(ram_window(0x1000, start - 1, 0));
                }
                visit(rom_window(start, 0x1fff, low));
            }
        }
        windows
    }

    fn ram(&self) -> &[u8] {
        self.ram.as_ref().map_or(&[], MemBlock::bytes)
    }

    fn hotspots(&self) -> Option<&VecDeque<Hotspot>> {
        self.hotspots.as_ref()
    }
}
