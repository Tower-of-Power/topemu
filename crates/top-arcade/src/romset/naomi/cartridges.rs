// SPDX-License-Identifier: MPL-2.0
//! NAOMI cartridge recipes: the ROMs of each set and the sockets they sit in.
//!
//! Everything here is a catalogue fact. File names, hashes, boards and sockets
//! come from \[1] and were compared with the files themselves (`observed` for
//! sizes and hashes, `single-source` for the rest). No ROM bytes are stored here.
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
//!   memory image), `:7032–7061` (ROM list), `:11707` (title).

use super::{CART_M2, CART_SERIAL, DRIVER, cart_m2_region, cart_serial_region};
use crate::{
    GameDef,
    romset::{LoadOp, RomEntry, RomFlags, RomSetDef, sha1},
};

const MIB: usize = 0x10_0000;
/// Capacity of the program socket `IC22`.
pub const M2_PROGRAM_BYTES: usize = 4 * MIB;
/// Capacity of each mask ROM socket.
pub const M2_DATA_BYTES: usize = 8 * MIB;
/// Mask ROM sockets `IC1` to `IC21S`.
pub const M2_DATA_SOCKETS: usize = 21;
/// The `171-7919A` board with every socket filled.
pub const M2_BYTES: usize = M2_PROGRAM_BYTES + M2_DATA_SOCKETS * M2_DATA_BYTES;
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

/// `840-0021C-01`: a `171-7919A` board without a `315-5881`. The other
/// revision of the game has that part and is not listed.
pub const VIRNBA: RomSetDef = RomSetDef {
    bios_sets: &["naomi"],
    regions: &[cart_m2_region(M2_DATA_SOCKETS), cart_serial_region()],
    entries: &[
        program(
            "epr-23073.ic22",
            0xce5c_3d28,
            b"ca3eeae1cf78435787338bb7b3e71301c0f71dd9",
        ),
        data(
            "mpr-22928.ic1",
            1,
            0x6324_5c98,
            b"a5a542244f07c6c8b66961a231fb56c89d2cf20c",
        ),
        data(
            "mpr-22929.ic2",
            2,
            0xeea8_9d21,
            b"5fe184267e637f155d767f8d931462d9593eff5a",
        ),
        data(
            "mpr-22930.ic3",
            3,
            0x2fbe_fa9a,
            b"a6df46cb8742022e436cdc6a9a50490c7a551421",
        ),
        data(
            "mpr-22931.ic4",
            4,
            0x7332_e559,
            b"9147b69f84713f8e6c2c84b71ccd48bae879c655",
        ),
        data(
            "mpr-22932.ic5",
            5,
            0xef80_e18c,
            b"51406b82c66dc1822657948c62e1c4b8e628a739",
        ),
        data(
            "mpr-22933.ic6",
            6,
            0x6a37_4076,
            b"3b7c1ce5e3ae027e578c60a885724deeadc07448",
        ),
        data(
            "mpr-22934.ic7",
            7,
            0x72f3_ee15,
            b"cf81e47c311769c9dc38fdbbef1a5e3f6b8a0be1",
        ),
        data(
            "mpr-22935.ic8",
            8,
            0x35fd_a6e9,
            b"857b3c0f576d69d3637503fa53608bc6484eb331",
        ),
        data(
            "mpr-22936.ic9",
            9,
            0xb26d_f107,
            b"900f1d06fdc9b6951de1b7e61a27ac846b2061db",
        ),
        data(
            "mpr-22937.ic10",
            10,
            0x477a_374b,
            b"309b723f7d2840d6a2f24ad2f877928cc8138a12",
        ),
        data(
            "mpr-22938.ic11",
            11,
            0xd594_31a4,
            b"6e3cd8cbde18a6a8672aa302cb119e486c0417e0",
        ),
        data(
            "mpr-22939.ic12s",
            12,
            0xb31d_3e6d,
            b"d55e56a66dc678b973c3d60d3cffb59032bc3c46",
        ),
        data(
            "mpr-22940.ic13s",
            13,
            0x90a8_1fbf,
            b"5066b5eda80e881f6f399722f010161c0a452922",
        ),
        data(
            "mpr-22941.ic14s",
            14,
            0x8a72_a77d,
            b"5ce73a76c7915d5a19b05f57b1dfdcd1fe3c53a1",
        ),
        data(
            "mpr-22942.ic15s",
            15,
            0x710f_709f,
            b"2483f0b1106bc82710457a148772e50e83a439d8",
        ),
        data(
            "mpr-22943.ic16s",
            16,
            0xc544_f593,
            b"553af7b6c63d6d6221c4286b8a13840a86e55d5f",
        ),
        data(
            "mpr-22944.ic17s",
            17,
            0xcb09_6baa,
            b"cbc267953a749dd24a03d87b65bc19b19bebf205",
        ),
        data(
            "mpr-22945.ic18s",
            18,
            0xf2f9_14e8,
            b"ec600abde40bfb5004ec8200ee0eef9410ebca6a",
        ),
        data(
            "mpr-22946.ic19s",
            19,
            0xc796_96c5,
            b"4a9ac8b4ae1ce5d196e6c74fecc241b74aebc4ab",
        ),
        data(
            "mpr-22947.ic20s",
            20,
            0x5e5e_b595,
            b"401d4a11d436988d716bb014b36233f171dc576d",
        ),
        data(
            "mpr-22948.ic21s",
            21,
            0x1b0d_e917,
            b"fd1742ea9bb2f1ce871ee3266171f26634e1c8e7",
        ),
        SERIAL,
    ],
    ..RomSetDef::empty("virnba")
};

/// Virtua NBA.
pub const VIRNBA_GAME: GameDef = GameDef {
    title: "Virtua NBA (USA)",
    driver: &DRIVER,
    set: &VIRNBA,
};

#[cfg(test)]
mod tests {
    use super::super::{MIE, NAOMI};
    use super::*;
    use crate::{DriverRegistry, RomError, assemble_regions};
    use alloc::vec::Vec;

    #[test]
    fn virnba_fills_every_socket_once_and_needs_the_serial_image() {
        let set = &VIRNBA;
        let mut end = 0;
        let roms = set.entries.iter().filter(|e| e.region == CART_M2);
        for rom in roms.clone() {
            assert_eq!(rom.offset, end, "{}", rom.name);
            end += rom.length;
        }
        assert_eq!(roms.count(), M2_DATA_SOCKETS + 1);
        assert_eq!(end, M2_BYTES);
        for region in set.regions {
            assert!(set.entries.iter().any(|e| e.region == region.id));
        }
        assert!(set.entries.iter().all(|e| e.flags == RomFlags::NONE));
        assert_eq!(set.entries.last().map(|e| e.length), Some(132));
    }

    #[test]
    fn virnba_sits_on_the_motherboard_firmware() {
        const REGISTRY: DriverRegistry = DriverRegistry {
            games: &[VIRNBA_GAME],
            auxiliary: &[NAOMI, MIE],
        };
        let layout = REGISTRY.resolve(VIRNBA_GAME.set).unwrap();
        let names: Vec<_> = layout.sets.iter().map(|s| s.set_name).collect();
        assert_eq!(names, ["mie", "naomi", "virnba"]);
        assert_eq!(
            assemble_regions(&layout, &[][..]).unwrap_err(),
            RomError::Missing("315-6146.bin")
        );
    }
}
