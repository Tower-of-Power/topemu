// SPDX-License-Identifier: MPL-2.0
//! NAOMI cartridge recipes: the ROMs of each set, the sockets they sit in and
//! the key of the `315-5881` when the board has one.
//!
//! Everything here is a catalogue fact. File names, hashes, boards, sockets and
//! keys come from \[1]. Sizes and hashes were compared with the files themselves
//! (`observed`), and the rest is `single-source`. No ROM bytes are stored here.
//!
//! The key is a value of the chip, which its label names. It belongs to the
//! recipe because the recipe identifies the ROMs by hash (owner's decision,
//! 2027-01-01). Some of its bits give the digits of the label \[2], and a test
//! compares the two.
//!
//! The region of an M2 board follows its sockets and not the address map: the
//! program socket first, then the mask ROM sockets in order. The board model
//! decodes the addresses.
//!
//! # Known unknowns
//!
//! U-5847: the serial memory image is a generic one.
//!
//! # References
//!
//! - \[1] MAME `163c0f30944484b8689670514e2d4e06ffbf1f40`,
//!   `src/mame/sega/naomi.cpp:412` (board and parts), `:3788–3789` (serial
//!   memory image). The line of each ROM list and title is at its set.
//! - \[2] The same revision, `src/mame/sega/315-5881_crypt.cpp:274–288`.

use super::{CART_M2, CART_SERIAL, DRIVER, cart_m2_region, cart_serial_region};
use crate::{
    GameDef,
    romset::{LoadOp, RomEntry, RomFlags, RomSetDef, sha1},
};

pub mod mask;

const MIB: usize = 0x10_0000;
/// Capacity of the program socket `IC22`.
pub const M2_PROGRAM_BYTES: usize = 4 * MIB;
/// Capacity of each mask ROM socket.
pub const M2_DATA_BYTES: usize = 8 * MIB;
/// Mask ROM sockets `IC1` to `IC21S`.
pub const M2_DATA_SOCKETS: usize = 21;
/// The `171-7919A` board with every socket filled.
pub const M2_BYTES: usize = M2_PROGRAM_BYTES + M2_DATA_SOCKETS * M2_DATA_BYTES;
/// The `315-5881` of a cartridge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CipherChip {
    /// What is printed on the chip.
    pub label: &'static str,
    /// The game key in the chip, in the bit order of `top-sega-315-5881`.
    pub key: u32,
}

/// One commercial cartridge.
#[derive(Debug)]
pub struct CartridgeSet {
    /// The protection chip. None when its position on the board is empty.
    pub cipher: Option<CipherChip>,
    /// The set.
    pub game: GameDef,
}

/// Every cartridge of this catalogue.
pub const CARTRIDGES: &[&CartridgeSet] = &[
    &VIRNBA,
    &PSTONE,
    &mask::TOYFIGHT,
    &mask::VTENNIS,
    &mask::SGTETRIS,
    &mask::SAMBA,
    &mask::VONOT,
    &mask::SLASHO,
    &mask::CSMASH,
    &mask::SPAWN,
    &mask::PUYODA,
    &mask::PSTONE2,
    &mask::CSPIKE,
    &mask::GGX,
    &mask::HMGEO,
];

/// Image of the `X76F100` as read out by its owner.
pub const SERIAL_IMAGE_BYTES: usize = 132;

const fn part(
    name: &'static str,
    offset: usize,
    length: usize,
    crc32: u32,
    digest: &[u8; 40],
) -> RomEntry {
    RomEntry {
        name,
        region: CART_M2,
        offset,
        length,
        sha1: sha1(digest),
        crc32,
        op: LoadOp::Raw,
        flags: RomFlags::NONE,
    }
}

/// The ROM in the program socket.
const fn program(name: &'static str, crc32: u32, digest: &[u8; 40]) -> RomEntry {
    part(name, 0, M2_PROGRAM_BYTES, crc32, digest)
}

/// A 2 MiB ROM in the program socket. It leaves the top address line open, so
/// its contents repeat ([`repeated`]).
const fn program_2m(name: &'static str, crc32: u32, digest: &[u8; 40]) -> RomEntry {
    part(name, 0, M2_PROGRAM_BYTES / 2, crc32, digest)
}

/// The second copy of a ROM that fills half of its socket.
const fn repeated(rom: RomEntry) -> RomEntry {
    RomEntry {
        offset: rom.offset + rom.length,
        op: LoadOp::Reload,
        ..rom
    }
}

/// The mask ROM in socket `IC<socket>`.
const fn data(name: &'static str, socket: usize, crc32: u32, digest: &[u8; 40]) -> RomEntry {
    let offset = M2_PROGRAM_BYTES + (socket - 1) * M2_DATA_BYTES;
    part(name, offset, M2_DATA_BYTES, crc32, digest)
}

/// The `X76F100` of a mask ROM board or of a media board. The file ships with the motherboard
/// firmware and is not a dump of any one cartridge (U-5847).
pub(super) const SERIAL: RomEntry = RomEntry {
    name: "x76f100_eeprom.bin",
    region: CART_SERIAL,
    offset: 0,
    length: SERIAL_IMAGE_BYTES,
    sha1: sha1(b"3a730ebcf56e0060fef6b1b02eb2eb7cfb7e61dc"),
    crc32: 0x3ea2_4b6a,
    op: LoadOp::Raw,
    flags: RomFlags::NONE,
};

/// Virtua NBA (\[1] `:7032`, `:11707`). `840-0021C-01`: a `171-7919A` board
/// without a `315-5881`. The other revision of the game has that part and is not
/// listed.
#[rustfmt::skip]
pub const VIRNBA: CartridgeSet = CartridgeSet {
    cipher: None,
    game: GameDef {
        title: "Virtua NBA (USA)",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["naomi"],
            regions: &[cart_m2_region(M2_DATA_SOCKETS), cart_serial_region()],
            entries: &[
                program("epr-23073.ic22", 0xce5c_3d28, b"ca3eeae1cf78435787338bb7b3e71301c0f71dd9"),
                data("mpr-22928.ic1", 1, 0x6324_5c98, b"a5a542244f07c6c8b66961a231fb56c89d2cf20c"),
                data("mpr-22929.ic2", 2, 0xeea8_9d21, b"5fe184267e637f155d767f8d931462d9593eff5a"),
                data("mpr-22930.ic3", 3, 0x2fbe_fa9a, b"a6df46cb8742022e436cdc6a9a50490c7a551421"),
                data("mpr-22931.ic4", 4, 0x7332_e559, b"9147b69f84713f8e6c2c84b71ccd48bae879c655"),
                data("mpr-22932.ic5", 5, 0xef80_e18c, b"51406b82c66dc1822657948c62e1c4b8e628a739"),
                data("mpr-22933.ic6", 6, 0x6a37_4076, b"3b7c1ce5e3ae027e578c60a885724deeadc07448"),
                data("mpr-22934.ic7", 7, 0x72f3_ee15, b"cf81e47c311769c9dc38fdbbef1a5e3f6b8a0be1"),
                data("mpr-22935.ic8", 8, 0x35fd_a6e9, b"857b3c0f576d69d3637503fa53608bc6484eb331"),
                data("mpr-22936.ic9", 9, 0xb26d_f107, b"900f1d06fdc9b6951de1b7e61a27ac846b2061db"),
                data("mpr-22937.ic10", 10, 0x477a_374b, b"309b723f7d2840d6a2f24ad2f877928cc8138a12"),
                data("mpr-22938.ic11", 11, 0xd594_31a4, b"6e3cd8cbde18a6a8672aa302cb119e486c0417e0"),
                data("mpr-22939.ic12s", 12, 0xb31d_3e6d, b"d55e56a66dc678b973c3d60d3cffb59032bc3c46"),
                data("mpr-22940.ic13s", 13, 0x90a8_1fbf, b"5066b5eda80e881f6f399722f010161c0a452922"),
                data("mpr-22941.ic14s", 14, 0x8a72_a77d, b"5ce73a76c7915d5a19b05f57b1dfdcd1fe3c53a1"),
                data("mpr-22942.ic15s", 15, 0x710f_709f, b"2483f0b1106bc82710457a148772e50e83a439d8"),
                data("mpr-22943.ic16s", 16, 0xc544_f593, b"553af7b6c63d6d6221c4286b8a13840a86e55d5f"),
                data("mpr-22944.ic17s", 17, 0xcb09_6baa, b"cbc267953a749dd24a03d87b65bc19b19bebf205"),
                data("mpr-22945.ic18s", 18, 0xf2f9_14e8, b"ec600abde40bfb5004ec8200ee0eef9410ebca6a"),
                data("mpr-22946.ic19s", 19, 0xc796_96c5, b"4a9ac8b4ae1ce5d196e6c74fecc241b74aebc4ab"),
                data("mpr-22947.ic20s", 20, 0x5e5e_b595, b"401d4a11d436988d716bb014b36233f171dc576d"),
                data("mpr-22948.ic21s", 21, 0x1b0d_e917, b"fd1742ea9bb2f1ce871ee3266171f26634e1c8e7"),
                SERIAL,
            ],
            ..RomSetDef::empty("virnba")
        },
    },
};

const PSTONE_PROGRAM: RomEntry = program_2m(
    "epr-21597.ic22",
    0x62c7_acc0,
    b"bb61641a7f3650757132cde379447bdc9bd91c78",
);

/// Power Stone (\[1] `:6446`, `:11833`). `841-0001`.
#[rustfmt::skip]
pub const PSTONE: CartridgeSet = CartridgeSet {
    cipher: Some(CipherChip { label: "317-5046-COM", key: 0x000e_69c1 }),
    game: GameDef {
        title: "Power Stone",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["naomi"],
            regions: &[cart_m2_region(8), cart_serial_region()],
            entries: &[
                PSTONE_PROGRAM,
                repeated(PSTONE_PROGRAM),
                data("mpr-21589.ic1", 1, 0x2fa6_6608, b"144bda75f892a1e4dbd8332439e9e44fad1d0695"),
                data("mpr-21590.ic2", 2, 0x6341_b399, b"d123b6a3eb7c4800950cc5849d748b0edafabc7d"),
                data("mpr-21591.ic3", 3, 0x7f2d_99aa, b"00f9ae67be0d7229c37479b6dc0ed5816035fd98"),
                data("mpr-21592.ic4", 4, 0x6ebe_3b25, b"c7dec77d55b0fcf1d230311b24553581a90a7d22"),
                data("mpr-21593.ic5", 5, 0x8436_6f3e, b"c61985f627813db2e16182e437ab4a69d5253c9f"),
                data("mpr-21594.ic6", 6, 0xddfa_0467, b"e758eae50035d5f18d99dbed728513e306d9566f"),
                data("mpr-21595.ic7", 7, 0x7ab2_18f7, b"c5c022e63f926cce09d49331647cde20e8e42ab3"),
                data("mpr-21596.ic8", 8, 0xf27d_bdc5, b"d54717d62897546968de2f049239f68bee49bdd8"),
                SERIAL,
            ],
            ..RomSetDef::empty("pstone")
        },
    },
};

#[cfg(test)]
mod tests {
    use super::super::{MIE, NAOMI};
    use super::*;
    use crate::{DriverRegistry, RomError, assemble_regions};
    use alloc::{format, string::String, vec, vec::Vec};

    /// The label that the digits in a key make (\[2]).
    fn label(key: u32) -> String {
        let digit = |bits: [u32; 4], mask: u32| {
            bits.iter()
                .fold(0, |digit, bit| (digit << 1) | ((key >> bit) & 1))
                ^ mask
        };
        // The two high digits share bit 9. No part uses bit 31 here.
        let digits = [
            digit([31, 9, 31, 9], 5),
            digit([31, 31, 9, 22], 0),
            digit([20, 1, 4, 13], 5),
            digit([17, 7, 14, 19], 9),
        ];
        let region = if (key >> 5) & 1 == 0 { "COM" } else { "JPN" };
        let [d3, d2, d1, d0] = digits;
        format!("317-{d3}{d2}{d1}{d0}-{region}")
    }

    #[test]
    fn every_key_makes_the_label_of_its_chip() {
        for cartridge in CARTRIDGES {
            if let Some(chip) = cartridge.cipher {
                let name = cartridge.game.set.set_name;
                assert_eq!(chip.key >> 30, 0, "{name}");
                assert_eq!(label(chip.key), chip.label, "{name}");
            }
        }
    }

    #[test]
    fn every_cartridge_fills_its_sockets_in_order_on_the_motherboard_firmware() {
        let mut names = vec![];
        for cartridge in CARTRIDGES {
            let set = cartridge.game.set;
            let name = set.set_name;
            assert!(!names.contains(&name), "{name}");
            names.push(name);
            let mut end = 0;
            for rom in set.entries.iter().filter(|e| e.region == CART_M2) {
                assert_eq!(rom.offset, end, "{name} {}", rom.name);
                end += rom.length;
            }
            assert_eq!(
                set.regions[0],
                cart_m2_region((end - M2_PROGRAM_BYTES) / M2_DATA_BYTES)
            );
            assert_eq!(set.regions[0].length, end, "{name}");
            assert_eq!(set.regions[1], cart_serial_region(), "{name}");
            assert_eq!(set.regions.len(), 2, "{name}");
            assert_eq!(set.entries.last().map(|e| e.length), Some(132), "{name}");
            assert!(set.entries.iter().all(|e| e.flags == RomFlags::NONE));

            let registry = DriverRegistry {
                games: &[],
                auxiliary: &[NAOMI, MIE],
            };
            let layout = registry.resolve(set).unwrap();
            let sets: Vec<_> = layout.sets.iter().map(|s| s.set_name).collect();
            assert_eq!(sets, ["mie", "naomi", name]);
            assert_eq!(
                assemble_regions(&layout, &[][..]).unwrap_err(),
                RomError::Missing("315-6146.bin")
            );
        }
    }
}
