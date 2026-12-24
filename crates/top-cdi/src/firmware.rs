// SPDX-License-Identifier: MPL-2.0
//! Firmware images and their digests.
//!
//! The user supplies the files; none is in the repository. Every row comes
//! from the ROM tables of the reference emulator, `src/mame/philips/cdi.cpp`
//! (system ROMs and microcontrollers, lines 645–716) and
//! `src/devices/bus/cdi/cdidvc.cpp` (cartridge, lines 52–53) at commit
//! `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a`: single source, facts only.
//! The digests are of the files as they circulate, so a file with the other
//! byte order has another digest.
//!
//! The byte order is inferred from how that emulator loads each file: it
//! swaps the bytes of some files and not of others.

/// Size of every known system ROM.
pub const SYSTEM_ROM_BYTES: usize = 0x8_0000;
/// Size of the ROM image of one 68HC05 microcontroller.
pub const MICROCONTROLLER_BYTES: usize = 0x2000;
/// Size of one of the two cartridge ROMs.
pub const CARTRIDGE_ROM_BYTES: usize = 0x1_0000;

/// Order of the two bytes of a word in a file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ByteOrder {
    /// As the processor reads them.
    HighFirst,
    LowFirst,
}

/// Board generation, by the chips around the processor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Board {
    MonoI,
    MonoII,
    /// Not established.
    Unknown,
}

/// What an image is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Image {
    System {
        board: Board,
        order: ByteOrder,
    },
    /// The SLAVE microcontroller. Optional: the messages are modelled.
    Slave,
    /// The drive microcontroller. Not used by this crate.
    Servo,
    /// Even addresses of the Digital Video Cartridge ROM (high bytes).
    CartridgeHigh,
    /// Odd addresses of the Digital Video Cartridge ROM (low bytes).
    CartridgeLow,
}

/// One known file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Firmware {
    /// Lower-case hexadecimal.
    pub sha1: &'static str,
    pub image: Image,
    /// Player model or version, as the source names it.
    pub model: &'static str,
    /// The reference says that this image does not start.
    pub suspect: bool,
}

impl Firmware {
    #[must_use]
    pub const fn bytes(&self) -> usize {
        match self.image {
            Image::System { .. } => SYSTEM_ROM_BYTES,
            Image::Slave | Image::Servo => MICROCONTROLLER_BYTES,
            Image::CartridgeHigh | Image::CartridgeLow => CARTRIDGE_ROM_BYTES,
        }
    }
}

const fn system(
    sha1: &'static str,
    model: &'static str,
    board: Board,
    order: ByteOrder,
) -> Firmware {
    Firmware {
        sha1,
        image: Image::System { board, order },
        model,
        suspect: false,
    }
}

const fn part(sha1: &'static str, model: &'static str, image: Image) -> Firmware {
    Firmware {
        sha1,
        image,
        model,
        suspect: false,
    }
}

/// Every known file.
pub const KNOWN: [Firmware; 15] = [
    system(
        "d961de803c89b3d1902d656ceb9ce7c02dccb40a",
        "CD-i 200",
        Board::MonoI,
        ByteOrder::LowFirst,
    ),
    system(
        "53360a1f21ddac952e95306ced64186a3fc0b93e",
        "CD-i 220 F2",
        Board::MonoI,
        ByteOrder::LowFirst,
    ),
    Firmware {
        suspect: true,
        ..system(
            "5d757ab46b8c8fc36361555d978d7af768342d47",
            "CD-i 220",
            Board::MonoI,
            ByteOrder::LowFirst,
        )
    },
    system(
        "9729b4ee3ce0c17172d062339c47b1ab822b222b",
        "CD-i 910",
        Board::Unknown,
        ByteOrder::HighFirst,
    ),
    system(
        "11c4c3e602060518b52e77156345fa01f619e793",
        "CD-i 910, other version",
        Board::Unknown,
        ByteOrder::HighFirst,
    ),
    system(
        "6c317a82e35d60ca5e7a74fc99f665055693169d",
        "CD-i 220 F3",
        Board::MonoII,
        ByteOrder::HighFirst,
    ),
    system(
        "5ee4dc3e7eb4c3867ac9d04f1614908906af19fb",
        "CD-i 210 F2",
        Board::MonoII,
        ByteOrder::HighFirst,
    ),
    system(
        "c9bf3c4c7e4fe5cbec3fe3fc993c77a4522ca547",
        "CD-i 490",
        Board::Unknown,
        ByteOrder::HighFirst,
    ),
    system(
        "83929617a5c01551ee961aeb685295fcc0810f54",
        "GPI 1200",
        Board::Unknown,
        ByteOrder::HighFirst,
    ),
    part(
        "56d0acd7caad51c7de703247cd6d842b36173079",
        "SLAVE 2.0",
        Image::Slave,
    ),
    part(
        "cf02d84977050c71e87a38f1249e83c43a93949b",
        "SLAVE 4.1",
        Image::Slave,
    ),
    part(
        "fdf8d78d6a0df4a56b5b963d72eabd39fcec163f",
        "SERVO 2.1",
        Image::Servo,
    ),
    part(
        "8cd052b532fc052d6b0077261c12f800e8655bb1",
        "SERVO 4.1",
        Image::Servo,
    ),
    part(
        "d8adca0627b356ced6131b9458ac1175e43e6548",
        "cartridge 4.1",
        Image::CartridgeHigh,
    ),
    part(
        "4c6b11e28ad4c2f5c2e439f7910a783e0a79d1a9",
        "cartridge 4.1",
        Image::CartridgeLow,
    ),
];

/// Finds a file by the SHA-1 of its contents, in either letter case.
#[must_use]
pub fn identify(sha1: &str) -> Option<&'static Firmware> {
    KNOWN.iter().find(|f| f.sha1.eq_ignore_ascii_case(sha1))
}

/// Swaps the bytes of every word in place, for a [`ByteOrder::LowFirst`]
/// file. An odd last byte stays.
pub fn swap_words(image: &mut [u8]) {
    for word in image.chunks_exact_mut(2) {
        word.swap(0, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digests_are_well_formed_and_distinct() {
        for (i, f) in KNOWN.iter().enumerate() {
            assert_eq!(f.sha1.len(), 40, "{}", f.model);
            let lower_hex = |b: u8| b.is_ascii_hexdigit() && !b.is_ascii_uppercase();
            assert!(f.sha1.bytes().all(lower_hex), "{}", f.model);
            assert!(KNOWN[..i].iter().all(|other| other.sha1 != f.sha1));
        }
    }

    #[test]
    fn a_digest_finds_its_image() {
        let found = identify("53360A1F21DDAC952E95306CED64186A3FC0B93E").expect("known");
        assert_eq!(found.model, "CD-i 220 F2");
        assert_eq!(found.bytes(), 512 * 1024);
        assert!(!found.suspect);
        assert_eq!(
            found.image,
            Image::System {
                board: Board::MonoI,
                order: ByteOrder::LowFirst
            }
        );
        assert_eq!(identify(""), None);
        assert_eq!(identify("0000000000000000000000000000000000000000"), None);
    }

    /// Every system ROM fits the select range of the board.
    #[test]
    fn system_roms_fit_the_select_range() {
        let range = (crate::board::ROM_LAST - crate::board::ROM_BASE + 1) as usize;
        assert!(SYSTEM_ROM_BYTES <= range);
    }

    #[test]
    fn swapping_words() {
        let mut image = [1, 2, 3, 4, 5];
        swap_words(&mut image);
        assert_eq!(image, [2, 1, 4, 3, 5]);
    }
}
