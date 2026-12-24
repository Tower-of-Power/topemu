// SPDX-License-Identifier: MPL-2.0
//! The bank registers of the external bus (crate header, quirk 9).
//!
//! `official` \[2] pp. 45, 46.

use top_state::Pod;

/// Bytes of one banked window and of one page.
pub const PAGE_LEN: usize = 0x2000;

/// MMU0..MMU4. MMU1..MMU4 give the 8 KiB page of the windows at `2000h`,
/// `4000h`, `6000h` and `8000h`. A write to MMU0 replaces the internal ROM
/// at `1000h..1FFFh` with the upper half of its page until the next reset.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct Mmu {
    #[id(1)]
    pub registers: [u8; 5],
    /// MMU0 was written: the internal ROM is off.
    #[id(2)]
    pub external_boot: bool,
}

impl Mmu {
    /// The state after a hardware reset.
    pub const RESET: Self = Self {
        registers: [0; 5],
        external_boot: false,
    };
}

impl Mmu {
    /// Write one register.
    pub fn write(&mut self, window: usize, value: u8) {
        self.registers[window] = value;
        self.external_boot |= window == 0;
    }

    /// The address on the external bus for a CPU address, or `None` where
    /// the CPU reaches something inside the chip or on another bus.
    #[must_use]
    pub fn external_address(self, address: u16) -> Option<usize> {
        let window = usize::from(address >> 13);
        match window {
            0 if self.external_boot && address >= 0x1000 => {}
            1..=4 => {}
            _ => return None,
        }
        let page = usize::from(self.registers[window]);
        Some(page * PAGE_LEN + usize::from(address) % PAGE_LEN)
    }
}
