// SPDX-License-Identifier: MPL-2.0
//! Address decode, `INPTCTRL` and the CPU cycle length, for the map specified
//! in `top-core/src/a7800/board.rs`.

use top_bus::a7800::MemoryRegion;
use top_cart::a7800::mapper::BusMaster;
use top_state::Pod;
use top_time::A7800Timebase;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub struct Control {
    #[id(1)]
    pub bits: u8,
    #[id(2)]
    pub writes: u8,
}

impl Control {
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
