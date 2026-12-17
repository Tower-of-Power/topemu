// SPDX-License-Identifier: MPL-2.0
//! Boards with timers, flash, SWCHA snooping and a decoded previous cycle:
//! WD/WDSW, FA2, CM and 4A50 (cartridge specification notes 6 to 8).

use alloc::boxed::Box;
use top_6502::{Direction, Proposal};
use top_state::{MemBlock, MemClass, MemId};

use super::{BankWindow, FLAG, Latches, Mapper, Port, Scheme, ram_window, rom_window, split};

/// ROM bank of each 1 KiB window, in ascending CPU address order, for the
/// eight WD layouts (note 6).
const WD_LAYOUTS: [[u8; 4]; 8] = [
    [0, 0, 1, 3],
    [0, 1, 2, 3],
    [4, 5, 6, 7],
    [7, 4, 2, 3],
    [0, 0, 6, 7],
    [0, 1, 7, 6],
    [2, 3, 4, 5],
    [6, 0, 5, 1],
];

/// CPU cycles a layout request stays pending after its hotspot read (note 6).
const WD_DELAY: u64 = 3;
/// FA2 flash budgets in CPU cycles, 0.5 ms and 101 ms at the NTSC CPU clock
/// (note 7). A PAL console runs the same count about one per cent slower.
const FA2_READ_CYCLES: u64 = 597;
const FA2_WRITE_CYCLES: u64 = 120_512;
const FA2_FLASH: usize = 256;
/// 4A50 windows' RAM flags in `Latches::flags`.
const LOW_RAM: u8 = 1;
const MID_RAM: u8 = 2;
const HIGH_RAM: u8 = 4;
const H_BASE: usize = 65_536;

impl Latches {
    /// Bounds for the latches of the boards below. `None` leaves the decision
    /// to the generic checks, which then require these fields to be zero.
    pub(super) fn valid_tier2(self, scheme: Scheme, banks: u16) -> Option<bool> {
        let single = self.rom[1..] == [0, 0];
        let idle = self.last_addr == 0 && self.last_data == 0;
        match scheme {
            Scheme::Wd | Scheme::WdSw => Some(
                single
                    && idle
                    && self.rom[0] < 8
                    && self.seg == [self.seg[0], 0, 0, 0]
                    && self.seg[0] < 8
                    && self.flags & !FLAG == 0
                    && (self.flags & FLAG != 0 || (self.seg[0] == 0 && self.mark == 0))
                    && self.mark <= self.stamp,
            ),
            Scheme::Fa2 => Some(
                single
                    && idle
                    && u16::from(self.rom[0]) < banks
                    && self.seg[0] <= 2
                    && self.seg[1..] == [0; 3]
                    && self.flags & !FLAG == 0
                    && (self.flags & FLAG != 0) == (self.seg[0] != 0)
                    && (self.flags & FLAG != 0 || self.mark == 0),
            ),
            Scheme::Ar => Some(self.valid_supercharger(banks)),
            Scheme::Cm => Some(
                single
                    && idle
                    && self.rom[0] < 4
                    && self.seg == [0; 4]
                    && self.flags & !3 == 0
                    && (self.flags & 2 == 0 || self.flags & 1 != 0)
                    && self.stamp == 0
                    && self.mark == 0,
            ),
            Scheme::S4A50 => {
                let [low, mid, high, spare] = self.seg;
                let slice = |off: u16, ram: bool| {
                    off % 2048 == 0 && off <= if ram { 0x7800 } else { 0xf800 }
                };
                let page = |off: u16, ram: bool| off % 256 == 0 && (!ram || off < 0x8000);
                Some(
                    self.rom == [0; 3]
                        && spare == 0
                        && slice(low, self.flags & LOW_RAM != 0)
                        && slice(mid, self.flags & MID_RAM != 0)
                        && page(high, self.flags & HIGH_RAM != 0)
                        && self.flags & !7 == 0
                        && self.last_addr < 0x2000
                        && self.stamp == 0
                        && self.mark == 0,
                )
            }
            _ => None,
        }
    }
}

/// Where a 4A50 CPU address lands.
pub(super) enum Loc {
    Rom(usize),
    Ram(usize),
}

impl Mapper {
    /// Normalize an image for the board it will run: mirror a short 4A50
    /// image to 128 KiB, drop FA2's loader prefix and padding, and reorder
    /// the dump blocks of a swapped WD image.
    pub(super) fn normalize(scheme: Scheme, rom: Box<[u8]>) -> Box<[u8]> {
        match scheme {
            Scheme::S4A50 => rom.repeat(131_072 / rom.len()).into_boxed_slice(),
            Scheme::Dpc => Self::dpc_image(&rom),
            Scheme::Fa2 => match rom.len() {
                24_576 | 28_672 => rom,
                _ => rom[1024..1024 + 28_672].into(),
            },
            Scheme::WdSw => {
                // Dump blocks 2 and 3 of the first 8 KiB trade places. The
                // last three bytes map nothing.
                let mut image = rom[..8192].to_vec();
                let (a, b) = (rom[2048..3072].to_vec(), rom[3072..4096].to_vec());
                image[2048..3072].copy_from_slice(&b);
                image[3072..4096].copy_from_slice(&a);
                image.into()
            }
            _ => rom,
        }
    }

    pub(super) fn flash_block(scheme: Scheme, path: [u8; 4]) -> Option<MemBlock> {
        (scheme == Scheme::Fa2).then(|| {
            let mut flash = MemBlock::new(MemId { path, key: 2 }, MemClass::Durable, FA2_FLASH);
            // Erased flash reads $FF.
            assert!(flash.write(0, &[0xff; FA2_FLASH]));
            flash
        })
    }

    const fn timed(&self) -> bool {
        matches!(self.scheme, Scheme::Wd | Scheme::WdSw | Scheme::Fa2)
    }

    /// Per-cycle work done as the cycle's address is seen.
    pub(super) fn tier2_address(&mut self, cycle: Proposal) {
        if !self.timed() {
            return;
        }
        self.latches.stamp = self.latches.stamp.wrapping_add(1);
        let addr = cycle.pin_address;
        match self.scheme {
            Scheme::Wd | Scheme::WdSw if cycle.direction == Direction::Read => {
                let l = &mut self.latches;
                if l.flags & FLAG != 0 && l.stamp.wrapping_sub(l.mark) > WD_DELAY {
                    // First read strictly more than three cycles later, even
                    // in TIA space, sees the new layout.
                    let layout = u8::try_from(l.seg[0]).expect("WD layout");
                    l.rom[0] = layout;
                    l.seg[0] = 0;
                    l.mark = 0;
                    l.flags &= !FLAG;
                    self.log(cycle, rom_window(0x1000, 0x1fff, layout));
                }
                if (0x30..=0x3f).contains(&addr) {
                    let l = &mut self.latches;
                    l.seg[0] = (addr & 15) % 8;
                    l.mark = l.stamp;
                    l.flags |= FLAG;
                }
            }
            Scheme::Fa2 if addr == 0x1ff4 && self.bank_count() == 7 => self.flash_access(),
            _ => {}
        }
    }

    /// Any access to FA2's $1FF4 starts, polls or completes a flash command
    /// held in RAM offset 255 (note 7, U-1443).
    fn flash_access(&mut self) {
        let now = self.latches.stamp;
        if self.latches.flags & FLAG != 0 && now >= self.latches.mark {
            let write = self.latches.seg[0] == 2;
            let ram = self.ram.as_mut().expect("FA2 RAM");
            let flash = self.flash.as_mut().expect("FA2 flash");
            if write {
                let copy: [u8; FA2_FLASH] = ram.bytes().try_into().expect("256 bytes");
                assert!(flash.write(0, &copy));
            } else {
                let copy: [u8; FA2_FLASH] = flash.bytes().try_into().expect("256 bytes");
                assert!(ram.write(0, &copy));
            }
            assert!(ram.set(255, 0));
            self.latches.flags &= !FLAG;
            self.latches.seg[0] = 0;
            self.latches.mark = 0;
        }
        if self.latches.flags & FLAG == 0 {
            let command = self.ram.as_ref().expect("FA2 RAM").bytes()[255];
            if matches!(command, 1 | 2) {
                self.latches.flags |= FLAG;
                self.latches.seg[0] = u16::from(command);
                self.latches.mark = now
                    + if command == 2 {
                        FA2_WRITE_CYCLES
                    } else {
                        FA2_READ_CYCLES
                    };
            }
        }
    }

    /// Value read from FA2's flash port: D6 reports busy, the rest is ROM.
    pub(super) fn fa2_status(&self, address: u16) -> Option<u8> {
        (self.scheme == Scheme::Fa2 && address == 0x1ff4 && self.bank_count() == 7).then(|| {
            let rom = self.rom[self.rom_offset(address)];
            (rom & !0x40) | (u8::from(self.latches.flags & FLAG != 0) << 6)
        })
    }

    /// FA2 hotspots $1FF5–$1FFB; a six-bank image wraps $1FFB onto bank 0.
    pub(super) fn fa2_bank(&self, address: u16) -> Option<u16> {
        (self.scheme == Scheme::Fa2 && (0x1ff5..=0x1ffb).contains(&address))
            .then(|| (address - 0x1ff5) % self.bank_count())
    }

    pub(super) fn wd_ram_port(&self, address: u16) -> Option<Port> {
        // R $1000–103F, W $1040–107F, over every layout.
        (matches!(self.scheme, Scheme::Wd | Scheme::WdSw) && (0x1000..=0x107f).contains(&address))
            .then(|| split(address ^ 0x0040, 64, 0))
    }

    pub(super) fn cm_ram_port(&self, address: u16) -> Option<Port> {
        (self.scheme == Scheme::Cm && address >= 0x1800 && self.latches.flags & 1 != 0)
            .then(|| Port::Both(usize::from(address & 0x7ff), self.latches.flags & 2 != 0))
    }

    /// 4A50 address translation for the four CPU windows.
    pub(super) fn loc_4a50(&self, address: u16) -> Loc {
        let [low, mid, high, _] = self.latches.seg.map(usize::from);
        let flags = self.latches.flags;
        let a = usize::from(address & 0xfff);
        let pick = |ram: bool, rom_base: usize, off: usize| {
            if ram {
                Loc::Ram(off)
            } else {
                Loc::Rom(rom_base + off)
            }
        };
        match a {
            0..=0x7ff => pick(flags & LOW_RAM != 0, 0, low + a),
            0x800..=0xdff => pick(flags & MID_RAM != 0, H_BASE, mid + a - 0x800),
            0xe00..=0xeff => pick(flags & HIGH_RAM != 0, H_BASE, high + (a & 0xff)),
            _ => Loc::Rom(H_BASE + 0xff00 + (a & 0xff)),
        }
    }

    pub(super) fn s4a50_ram_port(&self, address: u16) -> Option<Port> {
        match (self.scheme == Scheme::S4A50).then(|| self.loc_4a50(address)) {
            Some(Loc::Ram(offset)) => Some(Port::Both(offset, true)),
            _ => None,
        }
    }

    /// SWCHA writes select CM's bank and map or write-enable its RAM.
    pub(super) fn cm_data(&mut self, cycle: Proposal, byte: u8) {
        if cycle.pin_address == 0x0280 && matches!(cycle.direction, Direction::Write(_)) {
            let mapped = byte & 0x10 == 0;
            self.latches.rom[0] = byte & 3;
            self.latches.flags = u8::from(mapped) | (u8::from(mapped && byte & 0x20 != 0) << 1);
            self.log(cycle, rom_window(0x1000, 0x1fff, self.latches.rom[0]));
        }
    }

    /// 4A50 decode of the cycle just resolved, effective for the next cycle.
    pub(super) fn s4a50_data(&mut self, cycle: Proposal, byte: u8) {
        let a = cycle.pin_address;
        let l = &self.latches;
        let armed =
            (l.last_addr & 0x1e00 == 0 || l.last_addr & 0x1000 != 0) && l.last_data & 0xe0 == 0x60;
        let before = (l.seg, l.flags);
        let l = &mut self.latches;
        let slice = |index: u16| index * 2048;
        if a & 0x1000 == 0 {
            if armed {
                match (a & 0x0f00, a & 0x0f40, a & 0x0f50) {
                    (0x0c00, ..) => {
                        l.seg[2] = (a & 0xff) * 256;
                        l.flags &= !HIGH_RAM;
                    }
                    (0x0d00, ..) => {
                        l.seg[2] = (a & 0x7f) * 256;
                        l.flags |= HIGH_RAM;
                    }
                    (_, 0x0e00, _) => {
                        l.seg[0] = slice(a & 0x1f);
                        l.flags &= !LOW_RAM;
                    }
                    (_, 0x0e40, _) => {
                        l.seg[0] = slice(a & 0xf);
                        l.flags |= LOW_RAM;
                    }
                    (_, 0x0f00, _) => {
                        l.seg[1] = slice(a & 0x1f);
                        l.flags &= !MID_RAM;
                    }
                    (.., 0x0f40) => {
                        l.seg[1] = slice(a & 0xf);
                        l.flags |= MID_RAM;
                    }
                    (0x0400, ..) => l.seg[0] ^= 0x0800,
                    (0x0500, ..) => l.seg[0] ^= 0x1000,
                    (0x0800, ..) => l.seg[1] ^= 0x0800,
                    (0x0900, ..) => l.seg[1] ^= 0x1000,
                    _ => {}
                }
            }
            match a & 0x0f75 {
                0x0074 => {
                    l.seg[2] = u16::from(byte) * 256;
                    l.flags &= !HIGH_RAM;
                }
                0x0075 => {
                    l.seg[2] = u16::from(byte & 0x7f) * 256;
                    l.flags |= HIGH_RAM;
                }
                _ => {}
            }
            if a & 0x0f7c == 0x0078 {
                let index = u16::from(byte & 15);
                match byte >> 4 {
                    0 => {
                        l.seg[0] = slice(index);
                        l.flags &= !LOW_RAM;
                    }
                    4 => {
                        l.seg[0] = slice(index);
                        l.flags |= LOW_RAM;
                    }
                    9 => {
                        l.seg[1] = slice(index + 16);
                        l.flags &= !MID_RAM;
                    }
                    0xc => {
                        l.seg[1] = slice(index);
                        l.flags |= MID_RAM;
                    }
                    _ => {}
                }
            }
        } else if armed && a >= 0x1f00 {
            // A fixed-page access rewrites the low four bits of the high page.
            let page = (l.seg[2] >> 8) & !0xf | ((a >> 3) & 1) << 3 | ((a >> 4) & 7);
            l.seg[2] = page << 8;
        }
        l.last_addr = a;
        l.last_data = byte;
        let (seg, flags) = (self.latches.seg, self.latches.flags);
        for (i, mask) in [LOW_RAM, MID_RAM, HIGH_RAM].into_iter().enumerate() {
            if seg[i] != before.0[i] || (flags ^ before.1) & mask != 0 {
                let window = self.window_4a50(i);
                self.log(cycle, window);
            }
        }
    }

    fn window_4a50(&self, window: usize) -> BankWindow {
        let (start, end, ram, bank) = match window {
            0 => (0x1000, 0x17ff, LOW_RAM, self.latches.seg[0] >> 11),
            1 => (0x1800, 0x1dff, MID_RAM, self.latches.seg[1] >> 11),
            _ => (0x1e00, 0x1eff, HIGH_RAM, self.latches.seg[2] >> 8),
        };
        let bank = bank.to_le_bytes()[0];
        if self.latches.flags & ram != 0 {
            ram_window(start, end, bank)
        } else {
            rom_window(start, end, bank)
        }
    }

    /// Windows for the debugger on the boards above.
    pub(super) fn tier2_banks(&self, visit: &mut impl FnMut(BankWindow)) -> bool {
        match self.scheme {
            Scheme::Wd | Scheme::WdSw => {
                // The RAM ports overlay the first 128 bytes of window 0.
                for (i, bank) in WD_LAYOUTS[usize::from(self.latches.rom[0])]
                    .into_iter()
                    .enumerate()
                {
                    let start = 0x1000 + u16::try_from(i).expect("WD window") * 1024;
                    visit(rom_window(start, start + 1023, bank));
                }
                true
            }
            Scheme::Cm => {
                let bank = self.latches.rom[0];
                visit(rom_window(0x1000, 0x17ff, bank));
                visit(if self.latches.flags & 1 != 0 {
                    ram_window(0x1800, 0x1fff, 0)
                } else {
                    rom_window(0x1800, 0x1fff, bank)
                });
                true
            }
            Scheme::S4A50 => {
                for window in 0..3 {
                    visit(self.window_4a50(window));
                }
                visit(rom_window(0x1f00, 0x1fff, 255));
                true
            }
            _ => false,
        }
    }

    pub(super) fn wd_offset(&self, addr: usize) -> usize {
        let bank = WD_LAYOUTS[usize::from(self.latches.rom[0])][(addr >> 10) & 3];
        usize::from(bank) * 1024 + (addr & 1023)
    }
}
