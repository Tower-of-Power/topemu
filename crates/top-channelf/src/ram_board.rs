// SPDX-License-Identifier: MPL-2.0
//! The two cartridge boards with a 1-bit static RAM (plan ticket CHF-CART2).
//!
//! A row of 3851 chips plus one 2102, a 1024 × 1 bit static RAM. The RAM is
//! not on the data bus: its address, data and read/write lines hang on the
//! two I/O ports of the first chip, and the program moves one bit at a time.
//! One board has the ports at `20`/`21`, the other at `24`/`25`.
//!
//! ```text
//! Port      Bit   7     6    5    4    3        2    1    0
//! first           out   -    -    -    data in  A2   A3   1 = write
//! second          A9    A8   A7   A1   A6       A5   A4   A0
//! ```
//!
//! Behaviour: a write to the first port with bit 0 set stores bit 3 at the
//! address on the two ports. While bit 0 is clear, bit 7 of the first port
//! reads the addressed bit, wired with the port's latch like any 3851 input.
//!
//! The wiring is from two emulators \[1]\[2] and no board drawing (U-4100).
//! The RAM starts filled with zero; the real contents are arbitrary.
//!
//! References, read for behaviour only:
//!
//! 1. MAME at commit `43299ee947b34307404b8c726a19cefd1357d1ad`,
//!    `src/devices/bus/chanf/rom.cpp`, the helpers for the 2102, and
//!    `src/mame/fairchild/channelf.cpp` for the port numbers.
//! 2. `FreeChaF` at commit `76c7a84f1f7e80f3e6f2bba96fe100cb24e99124`,
//!    `src/f2102.c`.

use top_f8::Romc;
use top_state::{MemBlock, MemClass, MemId};

use crate::slot::{Cartridge, PsuSet};

/// Bits in the RAM. The block stores one byte per bit.
pub const RAM_BITS: usize = 1024;

const FIRST_WRITE: u8 = 0x01;
const FIRST_DATA_IN: u8 = 0x08;

/// Which pair of ports the RAM hangs on.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum RamPorts {
    /// Ports `20` and `21`.
    At20,
    /// Ports `24` and `25`.
    At24,
}

impl RamPorts {
    /// The first of the two port addresses.
    const fn first(self) -> u8 {
        match self {
            Self::At20 => 0x20,
            Self::At24 => 0x24,
        }
    }
}

/// 3851 chips with a 1-bit RAM on the first chip's ports.
pub struct RamBoard {
    chips: PsuSet,
    ports: RamPorts,
    ram: MemBlock,
}

impl RamBoard {
    /// Builds the board from a raw image whose first byte is at `0800`.
    /// `ram` names the RAM block.
    #[must_use]
    pub fn from_image(image: &[u8], ports: RamPorts, ram: MemId) -> Self {
        Self {
            chips: PsuSet::with_ports(image, ports.first() >> 2),
            ports,
            ram: MemBlock::new(ram, MemClass::Volatile, RAM_BITS),
        }
    }

    #[must_use]
    pub const fn chips(&self) -> &PsuSet {
        &self.chips
    }

    /// Savestate and debugger access.
    pub fn chips_mut(&mut self) -> &mut PsuSet {
        &mut self.chips
    }

    /// The RAM, one byte (0 or 1) per bit.
    #[must_use]
    pub const fn ram(&self) -> &MemBlock {
        &self.ram
    }

    /// Savestate and debugger access.
    pub fn ram_mut(&mut self) -> &mut MemBlock {
        &mut self.ram
    }

    /// The first chip's two port latches.
    fn latches(&self) -> [u8; 2] {
        self.chips.chip(0).map_or([0; 2], |psu| psu.state().port)
    }

    /// The RAM address on the two ports.
    fn address(latches: [u8; 2]) -> usize {
        let [first, second] = latches.map(usize::from);
        (second & 0x01)
            | (second & 0x10) >> 3
            | (first & 0x04)
            | (first & 0x02) << 2
            | (second & 0x0e) << 3
            | (second & 0xe0) << 2
    }
}

impl Cartridge for RamBoard {
    fn drive(&self, romc: Romc) -> Option<u8> {
        let latches = self.latches();
        let out = if latches[0] & FIRST_WRITE == 0 {
            (self.ram.get(Self::address(latches)).unwrap_or(0) & 1) << 7
        } else {
            0
        };
        self.chips.drive_with(romc, [out, 0])
    }

    fn commit(&mut self, romc: Romc, phi: u8, data: u8) {
        let addressed = self.chips.chip(0).map(|psu| psu.state().bus_latch);
        self.chips.commit(romc, phi, data);
        if romc == Romc::PortWrite && addressed == Some(self.ports.first()) {
            let latches = self.latches();
            if latches[0] & FIRST_WRITE != 0 {
                let bit = u8::from(latches[0] & FIRST_DATA_IN != 0);
                let stored = self.ram.set(Self::address(latches), bit);
                debug_assert!(stored, "ten address lines keep the index in range");
            }
        }
    }

    fn int_req(&self) -> bool {
        self.chips.int_req()
    }
}
