// SPDX-License-Identifier: MPL-2.0
//! Request flops, priority and acknowledge of the cartridge boards (S-NG-SYS quirks 11, 13).
//!
//! Three independent flops, one per level. `VBlank` sets level 1, the raster
//! timer level 2, and level 3 is set once at power-on. The 68000's own
//! acknowledge cycle clears none of them: software clears them with a 16-bit
//! write to `$3C000C` (bit 2 `VBlank`, bit 1 raster, bit 0 power-on). The line
//! is re-evaluated each time a flop changes, and level 3 wins over 2 over 1.
//! Every level uses the autovector `24 + level` (addresses `$64`, `$68`, `$6C`).
//!
//! The NGCD routing (level 3 timer, vectors from a table) is not used here.

use top_state::pod_struct;

/// Flop and acknowledge-mask bit of the power-on request.
pub const POWER_ON: u8 = 1;
/// Flop and acknowledge-mask bit of the raster request.
pub const RASTER: u8 = 2;
/// Flop and acknowledge-mask bit of the `VBlank` request.
pub const VBLANK: u8 = 4;

/// The three request flops.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Interrupts {
    flops: u8,
}

pod_struct!(Interrupts { 1 => flops: u8 => 0..8 });

impl Interrupts {
    /// A cold power-on: the level-3 request is pending (quirk 13).
    #[must_use]
    pub const fn power_on() -> Self {
        Self { flops: POWER_ON }
    }

    /// A soft reset keeps the flops that are set and does not raise level 3.
    #[must_use]
    pub const fn flops(self) -> u8 {
        self.flops
    }

    pub fn vblank(&mut self) {
        self.flops |= VBLANK;
    }

    pub fn raster(&mut self) {
        self.flops |= RASTER;
    }

    /// The 16-bit write to `$3C000C`: clear the flops selected by bits 2..0.
    pub fn acknowledge(&mut self, mask: u16) {
        self.flops &= !(mask.to_le_bytes()[0] & 7);
    }

    /// The 68000 IPL level: 3 over 2 over 1, 0 when idle.
    #[must_use]
    pub const fn level(self) -> u8 {
        if self.flops & POWER_ON != 0 {
            3
        } else if self.flops & RASTER != 0 {
            2
        } else if self.flops & VBLANK != 0 {
            1
        } else {
            0
        }
    }

    /// The vector number of an interrupt acknowledge at level `level`
    /// (autovector). The bus does not clear a flop.
    #[must_use]
    pub const fn autovector(level: u8) -> u8 {
        24 + level
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn priority_is_three_over_two_over_one() {
        let mut irq = Interrupts::default();
        assert_eq!(irq.level(), 0);
        irq.vblank();
        assert_eq!(irq.level(), 1);
        irq.raster();
        assert_eq!(irq.level(), 2);
        let mut cold = Interrupts::power_on();
        cold.vblank();
        cold.raster();
        assert_eq!(cold.level(), 3);
    }

    #[test]
    fn the_acknowledge_write_clears_only_the_selected_flops() {
        let mut irq = Interrupts::power_on();
        irq.vblank();
        irq.raster();
        irq.acknowledge(0x0004); // VBlank.
        assert_eq!(irq.flops(), POWER_ON | RASTER);
        irq.acknowledge(0x0001);
        assert_eq!(irq.level(), 2);
        irq.acknowledge(0xfff8); // No defined bits.
        assert_eq!(irq.level(), 2);
        irq.acknowledge(0x0002);
        assert_eq!(irq.level(), 0);
    }

    #[test]
    fn a_pending_request_keeps_its_line_until_it_is_cleared() {
        let mut irq = Interrupts::default();
        irq.vblank();
        // Taking the interrupt is not an acknowledge: the vector comes from the
        // level, and the flop stays set (a handler that forgets the write re-enters).
        assert_eq!(Interrupts::autovector(irq.level()), 25);
        assert_eq!(irq.level(), 1);
        irq.acknowledge(4);
        assert_eq!(irq.level(), 0);
    }

    #[test]
    fn autovectors_are_the_standard_ones() {
        assert_eq!(
            [1, 2, 3].map(|level| u32::from(Interrupts::autovector(level)) * 4),
            [0x64, 0x68, 0x6c]
        );
    }
}
