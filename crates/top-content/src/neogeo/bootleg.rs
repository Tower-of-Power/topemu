// SPDX-License-Identifier: MPL-2.0
//! Neo Geo bootleg graphics wiring for cartridges with a separate FIX ROM (#972).
//!
//! # Used in
//!
//! The `garoubl` and `mslug3b6` AES/MVS cartridge recipes \[1]. Both have
//! their own S member and use unbanked FIX tiles \[2]. Confidence is
//! `single-source` (MAME) throughout. The software list and arcade driver
//! belong to the same project.
//!
//! # Overview
//!
//! Model the mapping from assembled ROMs to the bytes consumed by the
//! graphics hardware. It depends only on the address and data, so the
//! importer can apply it once, after lane assembly and before checking
//! normalized hashes. There is no clock or mutable state in this model.
//!
//! # Register / port map
//!
//! No additional CPU ports on either cartridge in the reference \[2]\[3].
//!
//! ```text
//! Recipe     FIX source          Sprite source
//! garoubl    boot-s-d0-d5        boot-c-a6
//! mslug3b6   boot-s-d0-d5        cmc42-c-ad
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. In S, exchange data bits 0 and 5 of each byte. All other bits
//!    and the byte address are unchanged. Neither board takes S from
//!    the tail of C \[1]\[3]\[4].
//! 2. In the interleaved C region of `garoubl`, address bit 6 has the
//!    opposite sense. Each 128-byte sprite tile therefore has its two
//!    64-byte halves exchanged. Lane parity is preserved \[3]\[4].
//! 3. In `mslug3b6`, sprites instead follow the existing CMC42 mapping
//!    with parameter `0xad` \[3]\[5]. Neither recipe inherits its parent's
//!    SMA program mapping or runtime device \[2]\[3].
//! 4. Each S member supplies 128 KiB. The software list reserves 256 KiB
//!    while the arcade driver specifies 128 KiB \[1]\[6]. The importer
//!    keeps the catalogue's zero-filled tail. Swapping two bits of zero
//!    preserves it. This is a file layout convention (U-2441).
//!
//! # Known unknowns
//!
//! - U-2441 tracks physical signal routing and the extent of the S decode.
//!
//! # References
//!
//! MAME at `7713cf7196a5f412c206117ce2c0d01320e5379f`
//! (<https://github.com/mamedev/mame/tree/7713cf7196a5f412c206117ce2c0d01320e5379f>).
//!
//! 1. Cartridge layouts, `hash/neogeo.xml:10218-10250,10254-10292`.
//! 2. Cartridge interfaces, `src/devices/bus/neogeo/boot_misc.h:14-26,44-50,148-160`.
//! 3. Board mappings, `src/devices/bus/neogeo/boot_misc.cpp:69-73,205-209`.
//! 4. Graphics permutations, `src/devices/bus/neogeo/prot_misc.cpp:48-81`.
//! 5. CMC42 parameter, `src/devices/bus/neogeo/prot_cmc.h:15`.
//! 6. Arcade layouts, `src/mame/snk/neogeo.cpp:10627-10648,10651-10676`.

use super::Region;
use super::recipe::{PlanRegion, Recipe};

pub(super) const FIX: &str = "boot-s-d0-d5";
pub(super) const SPRITES: &str = "boot-c-a6";

#[derive(Default)]
pub(super) struct Wiring {
    swap_fix_bits: bool,
    swap_sprite_halves: bool,
}

impl Wiring {
    pub(super) fn from_recipe(
        recipe: &Recipe,
        has_cmc_s: bool,
        has_cmc_c: bool,
    ) -> Result<Self, &'static str> {
        let mut wiring = Self::default();
        for token in &recipe.transforms {
            let (enabled, region, conflict) = match token.as_str() {
                FIX => (&mut wiring.swap_fix_bits, Region::S, has_cmc_s),
                SPRITES => (&mut wiring.swap_sprite_halves, Region::C, has_cmc_c),
                _ => continue,
            };
            if *enabled || conflict {
                return Err("multiple graphics transforms for the same bootleg region");
            }
            let plan = recipe.region(PlanRegion::Cart(region));
            if !plan.is_some_and(|p| p.steps.iter().any(|step| step.sha1.is_some())) {
                return Err("bootleg graphics transform requires a ROM member in its region");
            }
            *enabled = true;
        }
        Ok(wiring)
    }

    pub(super) fn apply(&self, region: Region, bytes: &mut [u8]) -> Result<(), &'static str> {
        match region {
            Region::S if self.swap_fix_bits => {
                for byte in bytes {
                    let difference = (*byte ^ (*byte >> 5)) & 1;
                    *byte ^= difference * 0x21;
                }
            }
            Region::C if self.swap_sprite_halves => {
                let (tiles, tail) = bytes.as_chunks_mut::<128>();
                if !tail.is_empty() {
                    return Err("bootleg C region has an incomplete sprite tile");
                }
                for tile in tiles {
                    tile.rotate_left(64);
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_source_fix_exchanges_only_bits_zero_and_five() {
        let wiring = Wiring {
            swap_fix_bits: true,
            ..Wiring::default()
        };
        let mut bytes: Vec<_> = (0..=u8::MAX).collect();
        wiring.apply(Region::S, &mut bytes).unwrap();
        for (input, output) in (0..=u8::MAX).zip(bytes) {
            assert_eq!(output & 0xde, input & 0xde);
            assert_eq!(output & 1, (input >> 5) & 1);
            assert_eq!((output >> 5) & 1, input & 1);
        }
    }

    #[test]
    fn single_source_sprite_mapping_stays_inside_each_tile() {
        let wiring = Wiring {
            swap_sprite_halves: true,
            ..Wiring::default()
        };
        let mut bytes: Vec<_> = (0..=u8::MAX).collect();
        let original = bytes.clone();
        assert!(wiring.apply(Region::C, &mut bytes[..255]).is_err());
        assert_eq!(bytes, original);
        wiring.apply(Region::C, &mut bytes).unwrap();
        for (address, byte) in bytes.iter().enumerate() {
            assert_eq!(*byte, original[address ^ 64]);
        }
    }
}
