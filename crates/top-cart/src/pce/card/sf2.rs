// SPDX-License-Identifier: MPL-2.0
//! Street Fighter II′ bank latch, board specification note 7.
//!
//! Pages `00`–`3F` are fixed. A write at physical `001FF0`–`001FFF` (page 00
//! only) latches the four low address bits, whatever the data, and pages
//! `40`–`7F` follow. `1FF0`–`1FF3` is documented; the other twelve strobes and
//! the four-bit latch are single-source (U-1646). Power and board reset select
//! bank 0.

use super::super::{CardPlan, PageTarget, sf2_source_page};

/// Values the latch can hold.
pub(super) const LATCHES: u8 = 16;

const SELECT: core::ops::RangeInclusive<usize> = 0x1ff0..=0x1fff;
const WINDOW: usize = 0x40;

#[derive(Default)]
pub(super) struct Sf2 {
    latch: u8,
}

impl Sf2 {
    pub const fn latch(&self) -> u8 {
        self.latch
    }

    pub const fn load(&mut self, latch: u8) {
        self.latch = latch;
    }

    pub const fn reset(&mut self) {
        self.latch = 0;
    }

    /// The plan shows latch 0; the window follows the live latch.
    pub fn target(&self, plan: &CardPlan, page: usize) -> PageTarget {
        match u8::try_from(page) {
            Ok(window) if page >= WINDOW => PageTarget::Rom(sf2_source_page(window, self.latch)),
            _ => plan.pages[page],
        }
    }

    pub fn write(&mut self, address: usize) {
        if SELECT.contains(&address) {
            self.latch = u8::try_from(address - *SELECT.start()).unwrap_or_default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selector_is_page_zero_only() {
        let mut card = Sf2::default();
        for address in [0x1fef, 0x2000, 0x3ff1, 0x08_1ff1] {
            card.write(address);
            assert_eq!(card.latch(), 0, "{address:#x}");
        }
        card.write(0x1ff3);
        assert_eq!(card.latch(), 3);
    }
}
