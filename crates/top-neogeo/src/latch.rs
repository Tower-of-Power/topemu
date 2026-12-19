// SPDX-License-Identifier: MPL-2.0
//! The system latch at `$3A0001..=$3A001F` (S-NG-SYS "System latch", quirks 2, 6, 7, 20).
//!
//! Eight bits, each written clear (address bit 4 = 0) or set (address bit 4 = 1)
//! by an odd-byte write. The data bus is ignored. The stored bit is the value
//! the address selected, except that bit 7 follows the Geolith and `FBNeo`
//! polarity of quirk 6: the *set* address selects palette bank 0 and the
//! *clear* address selects bank 1. Power-on shows bank 0 (U-2404).

use top_state::pod_struct;

/// Latch bit 0: screen shadow.
pub const Q_SHADOW: u8 = 0;
/// Latch bit 1: vector table source (0 BIOS, 1 cartridge).
pub const Q_VECTORS: u8 = 1;
/// Latch bit 2: memory card write lock 1 (clear = unlocked).
pub const Q_CARD_LOCK_1: u8 = 2;
/// Latch bit 3: memory card write lock 2 (set = unlocked).
pub const Q_CARD_LOCK_2: u8 = 3;
/// Latch bit 4: memory card register select.
pub const Q_CARD_REGISTER: u8 = 4;
/// Latch bit 5: fix layer and Z80 ROM source (0 board SFIX and SM1, 1 cartridge).
pub const Q_CARTRIDGE_SOURCE: u8 = 5;
/// Latch bit 6: battery SRAM write enable.
pub const Q_SRAM_WRITE: u8 = 6;
/// Latch bit 7: palette bank, in the Geolith polarity.
pub const Q_PALETTE: u8 = 7;

/// The latch outputs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SystemLatch {
    bits: u8,
}

pod_struct!(SystemLatch { 1 => bits: u8 });

impl Default for SystemLatch {
    fn default() -> Self {
        Self::power_on()
    }
}

/// One decoded latch write.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LatchWrite {
    /// The latch bit, `0..=7`.
    pub bit: u8,
    /// The value the address selected (address bit 4).
    pub value: bool,
}

impl SystemLatch {
    /// Power-on: BIOS vectors, shadow off, card lock 1 clear, lock 2 clear,
    /// board fix and SM1, SRAM protected, palette bank 0 (quirk 2).
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            bits: 1 << Q_PALETTE,
        }
    }

    /// A reset returns the vector selector and the fix and Z80 ROM source to
    /// the board, as both Geolith and MAME do. The other bits keep their value
    /// (U-2413).
    pub fn reset(&mut self) {
        self.bits &= !((1 << Q_VECTORS) | (1 << Q_CARTRIDGE_SOURCE));
    }

    /// The raw output bits.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.bits
    }

    #[must_use]
    pub const fn get(self, bit: u8) -> bool {
        self.bits >> bit & 1 != 0
    }

    /// Decode an access to `$3A0000..=$3BFFFF`. Only an odd-byte address acts
    /// (quirk 20). The register mirrors every 32 bytes.
    #[must_use]
    pub const fn decode(address: u32) -> Option<LatchWrite> {
        if address & 1 == 0 {
            return None;
        }
        Some(LatchWrite {
            bit: (address >> 1 & 7) as u8,
            value: address >> 4 & 1 != 0,
        })
    }

    /// Apply a decoded write and return it.
    pub fn write(&mut self, address: u32) -> Option<LatchWrite> {
        let write = Self::decode(address)?;
        let mask = 1u8 << write.bit;
        if write.value {
            self.bits |= mask;
        } else {
            self.bits &= !mask;
        }
        Some(write)
    }

    #[must_use]
    pub const fn shadow(self) -> bool {
        self.get(Q_SHADOW)
    }

    /// Whether the first 128 bytes of the 68000 space show the cartridge.
    #[must_use]
    pub const fn cartridge_vectors(self) -> bool {
        self.get(Q_VECTORS)
    }

    /// Whether the fix layer and the Z80's low 32 KiB come from the cartridge.
    /// An AES always uses the cartridge (quirk 12): the caller passes its board.
    #[must_use]
    pub const fn cartridge_source(self, has_system_pair: bool) -> bool {
        !has_system_pair || self.get(Q_CARTRIDGE_SOURCE)
    }

    #[must_use]
    pub const fn sram_writable(self) -> bool {
        self.get(Q_SRAM_WRITE)
    }

    /// The palette bank the 68000 aperture and the display select.
    #[must_use]
    pub const fn palette_bank(self) -> bool {
        !self.get(Q_PALETTE)
    }

    /// The card is writable only while lock 1 is clear and lock 2 is set.
    #[must_use]
    pub const fn card_writable(self) -> bool {
        !self.get(Q_CARD_LOCK_1) && self.get(Q_CARD_LOCK_2)
    }

    /// Whether latch Q4 selects the card's normal data space (set) rather than
    /// its attribute/register space (clear) (S-NG-MVS card quirk 5).
    #[must_use]
    pub const fn card_normal_space(self) -> bool {
        self.get(Q_CARD_REGISTER)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_bit_four_is_the_data_and_bits_one_to_three_the_latch_bit() {
        assert_eq!(
            SystemLatch::decode(0x3a_0003),
            Some(LatchWrite {
                bit: 1,
                value: false
            })
        );
        assert_eq!(
            SystemLatch::decode(0x3a_0013),
            Some(LatchWrite {
                bit: 1,
                value: true
            })
        );
        assert_eq!(
            SystemLatch::decode(0x3a_001f),
            Some(LatchWrite {
                bit: 7,
                value: true
            })
        );
        // The range mirrors every 32 bytes.
        assert_eq!(
            SystemLatch::decode(0x3b_ffe1),
            SystemLatch::decode(0x3a_0001)
        );
    }

    #[test]
    fn even_bytes_do_not_act() {
        let mut latch = SystemLatch::power_on();
        for address in [0x3a_0000, 0x3a_0012, 0x3a_001e] {
            assert_eq!(latch.write(address), None);
        }
        assert_eq!(latch, SystemLatch::power_on());
    }

    #[test]
    fn power_on_state_follows_the_mame_defaults_with_palette_bank_zero() {
        let latch = SystemLatch::power_on();
        assert!(!latch.cartridge_vectors());
        assert!(!latch.shadow());
        assert!(!latch.sram_writable());
        assert!(!latch.palette_bank());
        assert!(!latch.card_writable());
        assert!(!latch.cartridge_source(true));
    }

    #[test]
    fn writes_set_and_clear_the_selected_bit_only() {
        let mut latch = SystemLatch::power_on();
        latch.write(0x3a_0013); // Q1 set: cartridge vectors.
        assert!(latch.cartridge_vectors());
        latch.write(0x3a_001b); // Q5 set: cartridge source.
        latch.write(0x3a_001d); // Q6 set: SRAM writable.
        assert!(latch.cartridge_source(true) && latch.sram_writable());
        latch.write(0x3a_0003);
        assert!(!latch.cartridge_vectors());
        assert!(latch.sram_writable());
    }

    #[test]
    fn palette_bank_uses_the_geolith_polarity() {
        let mut latch = SystemLatch::power_on();
        latch.write(0x3a_000f); // Clear address selects bank 1.
        assert!(latch.palette_bank());
        latch.write(0x3a_001f); // Set address selects bank 0.
        assert!(!latch.palette_bank());
    }

    #[test]
    fn the_card_needs_lock_one_clear_and_lock_two_set() {
        let mut latch = SystemLatch::power_on();
        latch.write(0x3a_0017); // Q3 set.
        assert!(latch.card_writable());
        latch.write(0x3a_0015); // Q2 set: locked.
        assert!(!latch.card_writable());
    }

    #[test]
    fn card_register_select_starts_in_attribute_space_and_tracks_q4() {
        let mut latch = SystemLatch::power_on();
        assert!(!latch.card_normal_space());
        latch.write(0x3a_0019); // Q4 set: normal space.
        assert!(latch.card_normal_space());
        latch.reset();
        assert!(latch.card_normal_space(), "reset keeps Q4 (U-2413)");
        latch.write(0x3a_0009); // Q4 clear: attribute/register space.
        assert!(!latch.card_normal_space());
    }

    #[test]
    fn the_aes_always_uses_the_cartridge_source() {
        let latch = SystemLatch::power_on();
        assert!(latch.cartridge_source(false));
    }

    #[test]
    fn reset_returns_the_vectors_and_the_source_to_the_board() {
        let mut latch = SystemLatch::power_on();
        latch.write(0x3a_0013);
        latch.write(0x3a_001b);
        latch.write(0x3a_001d);
        latch.reset();
        assert!(!latch.cartridge_vectors());
        assert!(!latch.cartridge_source(true));
        assert!(latch.sram_writable());
    }
}
