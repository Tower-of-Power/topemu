// SPDX-License-Identifier: MPL-2.0
//! The bank registers of the external bus (crate header, quirk 9).
//!
//! `single-source (MAME)` \[4].

use top_state::Pod;

/// Bytes of one banked window and of one page.
pub const PAGE_LEN: usize = 0x2000;

/// MMU0..MMU4. MMU0 can replace the internal ROM; no software is known to
/// write it, and it has no effect here. MMU1..MMU4 give the 8 KiB page of
/// the windows at `2000h`, `4000h`, `6000h` and `8000h`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Pod)]
pub struct Mmu {
    #[id(1)]
    pub registers: [u8; 5],
}

impl Mmu {
    /// The address on the external bus for a CPU address in
    /// `2000h..9FFFh`, or `None` outside the windows.
    #[must_use]
    pub fn external_address(self, address: u16) -> Option<usize> {
        let window = usize::from(address >> 13);
        if !(1..=4).contains(&window) {
            return None;
        }
        let page = usize::from(self.registers[window]);
        Some(page * PAGE_LEN + usize::from(address) % PAGE_LEN)
    }
}
