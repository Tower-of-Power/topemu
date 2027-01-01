// SPDX-License-Identifier: MPL-2.0
//! NAOMI GD-ROM recipes: the disc of each set and the PIC that unlocks it.
//!
//! Everything here is a catalogue fact. Names and hashes come from \[1] and
//! were compared with the files themselves (`observed` for sizes and hashes,
//! `single-source` for the rest). The PIC image is a file of the set, as a ROM
//! is. No key and no byte of it is stored here.
//!
//! The firmware for a GD-ROM media board is revision E or later \[1]. The
//! motherboard set has revision H, so these sets use it.
//!
//! # References
//!
//! - \[1] MAME `163c0f30944484b8689670514e2d4e06ffbf1f40`,
//!   `src/mame/sega/naomi.cpp:3683–3702` (firmware of the media board),
//!   `:3052,3077,3788–3789` (the serial memory and its image),
//!   `:9207–9218` (files), `:11989` (title and orientation).

use super::{DRIVER, GD_DISK, SECURITY_PIC, cart_serial_region, cartridges::SERIAL};
use crate::{
    DriverInfo, GameDef, ScreenOrientation, ScreenSpec,
    romset::{ChdEntry, ChdKind, LoadOp, RomEntry, RomFlags, RomRegion, RomSetDef, sha1},
};

/// Image of the `PIC16C622A`: 4,096 program words and the fuses, in two bytes
/// each, padded.
pub const PIC_IMAGE_BYTES: usize = 0x4000;

const PIC_REGION: RomRegion = super::security_pic_region(PIC_IMAGE_BYTES);

/// A cabinet with its monitor on the side, which the reference writes as
/// `ROT270`.
const VERTICAL: DriverInfo = DriverInfo {
    screen: ScreenSpec {
        orientation: ScreenOrientation::Rot90,
        ..DRIVER.screen
    },
    ..DRIVER
};

const fn pic(name: &'static str, crc32: u32, digest: &[u8; 40]) -> RomEntry {
    RomEntry {
        name,
        region: SECURITY_PIC,
        offset: 0,
        length: PIC_IMAGE_BYTES,
        sha1: sha1(digest),
        crc32,
        op: LoadOp::Raw,
        flags: RomFlags::NONE,
    }
}

const fn disc(name: &'static str, digest: &[u8; 40]) -> ChdEntry {
    ChdEntry {
        region: GD_DISK,
        name,
        sha1: sha1(digest),
        kind: ChdKind::GdRom,
        flags: RomFlags::NONE,
        writable: false,
    }
}

/// `GDL-0010` with the PIC `317-5081-JPN`.
pub const IKARUGA: RomSetDef = RomSetDef {
    bios_sets: &["naomi"],
    regions: &[PIC_REGION, cart_serial_region()],
    entries: &[
        pic(
            "317-5081-jpn.pic",
            0x72ca_4579,
            b"8a46e92fc4a32016438ea877807928b51b3f3861",
        ),
        SERIAL,
    ],
    disks: &[disc(
        "gdl-0010",
        b"58a592ba217847808940608548a1bfdf0ae9e713",
    )],
    ..RomSetDef::empty("ikaruga")
};

/// Ikaruga.
pub const IKARUGA_GAME: GameDef = GameDef {
    title: "Ikaruga (GDL-0010)",
    driver: &VERTICAL,
    set: &IKARUGA,
};

#[cfg(test)]
mod tests {
    use super::super::{FACTORY_EEPROM, MIE, NAOMI};
    use super::*;
    use crate::DriverRegistry;
    use alloc::vec::Vec;

    #[test]
    fn ikaruga_has_one_disc_and_one_pic_on_the_motherboard_firmware() {
        const REGISTRY: DriverRegistry = DriverRegistry {
            games: &[IKARUGA_GAME],
            auxiliary: &[NAOMI, MIE],
        };
        let layout = REGISTRY.resolve(IKARUGA_GAME.set).unwrap();
        let names: Vec<_> = layout.sets.iter().map(|s| s.set_name).collect();
        assert_eq!(names, ["mie", "naomi", "ikaruga"]);
        let discs: Vec<_> = layout.disks.iter().map(|d| (d.region, d.name)).collect();
        assert_eq!(discs, [(GD_DISK, "gdl-0010")]);
        for region in [SECURITY_PIC, FACTORY_EEPROM] {
            let files = layout.loads().iter().filter(|l| l.entry.region == region);
            assert_eq!(files.count(), 1);
        }
    }

    #[test]
    fn a_vertical_cabinet_differs_only_in_its_monitor() {
        assert_eq!(VERTICAL.board_id, DRIVER.board_id);
        assert_eq!(VERTICAL.epoch, DRIVER.epoch);
        assert_eq!(VERTICAL.screen.visible, DRIVER.screen.visible);
        assert_eq!(VERTICAL.screen.orientation, ScreenOrientation::Rot90);
    }
}
