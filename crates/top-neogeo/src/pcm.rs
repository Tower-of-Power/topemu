// SPDX-License-Identifier: MPL-2.0
//! The cartridge sample buses as the OPNB's [`PcmBus`] (OPNB §8.2).

use top_cart::neogeo::pcm_buses::PcmRegions;
use top_opnb::PcmBus;

/// The two logical buses of one cartridge.
#[derive(Clone, Copy, Debug)]
pub struct CartridgePcm<'a>(pub PcmRegions<'a>);

impl PcmBus for CartridgePcm<'_> {
    fn read_a(&self, address: u32) -> u8 {
        self.0.read_a(address)
    }

    fn read_b(&self, address: u32) -> u8 {
        self.0.read_b(address)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_adapter_forwards_both_buses() {
        let a = [1u8, 2];
        let b = [7u8];
        let shared = CartridgePcm(PcmRegions { a: &a, b: None });
        assert_eq!((shared.read_a(1), shared.read_b(1)), (2, 2));
        let separate = CartridgePcm(PcmRegions { a: &a, b: Some(&b) });
        assert_eq!((separate.read_a(1), separate.read_b(0)), (2, 7));
    }
}
