// SPDX-License-Identifier: MPL-2.0
//! The Nintendo 64 cartridge image: byte order and header.
//!
//! # Used in
//!
//! Nintendo 64 (`top-machine-n64`).
//!
//! # Overview
//!
//! A cartridge is a plain ROM on a 16-bit bus. Dumps come in three byte
//! orders, because some copiers wrote the two bytes of each bus word, or the
//! four of a processor word, the other way round. The header has the same
//! first four bytes in every known commercial cartridge, which shows the
//! order (`doc-verified` \[1], "Standard header").
//!
//! # Register / port map
//!
//! | Offset | Bytes | Content |
//! |---|---:|---|
//! | `0x00` | 4 | `80 37 12 40`: a fixed byte and the bus timing |
//! | `0x20` | 20 | title |
//! | `0x3B` | 4 | game code: category, two characters, destination |
//! | `0x3F` | 1 | version |
//!
//! # Behaviour and quirks
//!
//! 1. The first byte is `0x80` in every known commercial cartridge, and the
//!    other three may differ in homebrew. So the place of `0x80` decides the
//!    order, and an image without it is taken as it is (`doc-verified` \[1]).
//!    Only all four known bytes identify a file of an unknown name.
//! 2. The console never reads the destination. It decides which television
//!    standard a launch chooses.
//! 3. Homebrew with the characters `ED` in the middle of its game code says
//!    in the version byte which save memory it needs (`doc-verified` \[1],
//!    "Advanced Homebrew ROM Header"). Bits 4 to 7 are the save memory. The
//!    contiguous SRAM of 1 Mbit (value 6) has no board here.
//! 4. No other cartridge says what save memory it has.
//!
//! # References
//!
//! 1. N64brew wiki, *ROM Header*, <https://n64brew.dev/wiki/ROM_Header>. Read
//!    2026-12-24.

use alloc::boxed::Box;

/// The first bytes of a cartridge in the byte order of the console.
pub const MAGIC: [u8; 4] = [0x80, 0x37, 0x12, 0x40];

/// The order of the bytes in a file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ByteOrder {
    /// That of the console, usually `.z64`.
    Console,
    /// Each pair exchanged, usually `.v64`.
    Pairs,
    /// Each group of four reversed, usually `.n64`.
    Words,
}

impl ByteOrder {
    const ALL: [Self; 3] = [Self::Console, Self::Pairs, Self::Words];

    fn put(self, word: &mut [u8; 4]) {
        match self {
            Self::Console => {}
            Self::Pairs => {
                word.swap(0, 1);
                word.swap(2, 3);
            }
            Self::Words => word.reverse(),
        }
    }

    /// The order of an image, by the place of its first byte (quirk 1).
    #[must_use]
    pub fn of(image: &[u8]) -> Self {
        match image.first_chunk() {
            Some([first, second, _, _]) if *first != MAGIC[0] && *second == MAGIC[0] => Self::Pairs,
            Some([first, _, _, last]) if *first != MAGIC[0] && *last == MAGIC[0] => Self::Words,
            _ => Self::Console,
        }
    }
}

/// Whether a file starts with the four known bytes, in any order.
#[must_use]
pub fn has_magic(head: &[u8]) -> bool {
    head.first_chunk().is_some_and(|start| {
        ByteOrder::ALL.into_iter().any(|order| {
            let mut word = *start;
            order.put(&mut word);
            word == MAGIC
        })
    })
}

/// The image in the byte order of the console. A rest of less than four bytes
/// stays as it is.
#[must_use]
pub fn in_console_order(file: &[u8]) -> Box<[u8]> {
    let mut image: Box<[u8]> = file.into();
    let order = ByteOrder::of(file);
    if order != ByteOrder::Console {
        for word in image.chunks_exact_mut(4) {
            if let Some(word) = word.first_chunk_mut() {
                order.put(word);
            }
        }
    }
    image
}

/// A television standard.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Television {
    Ntsc,
    Pal,
    /// Brazil.
    Mpal,
}

/// The standard of the country that a cartridge was made for. A destination
/// that says none gives NTSC. `image` is in the byte order of the console.
#[must_use]
pub fn television(image: &[u8]) -> Television {
    match image.get(0x3e) {
        Some(b'D' | b'F' | b'H' | b'I' | b'L' | b'P' | b'S' | b'U' | b'W'..=b'Z') => {
            Television::Pal
        }
        Some(b'B') => Television::Mpal,
        _ => Television::Ntsc,
    }
}

/// A save memory that a homebrew header asks for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeclaredSave {
    None,
    Eeprom4k,
    Eeprom16k,
    Sram,
    SramBanked,
    Flash,
}

/// The save memory that the header names (quirk 3). `None` for a header that
/// says nothing or something unknown.
#[must_use]
pub fn declared_save(image: &[u8]) -> Option<DeclaredSave> {
    let [b'E', b'D', _, flags] = image.get(0x3c..0x40)? else {
        return None;
    };
    Some(match flags >> 4 {
        0 => DeclaredSave::None,
        1 => DeclaredSave::Eeprom4k,
        2 => DeclaredSave::Eeprom16k,
        3 => DeclaredSave::Sram,
        4 => DeclaredSave::SramBanked,
        5 => DeclaredSave::Flash,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image() -> [u8; 0x40] {
        let mut image = core::array::from_fn(|at| u8::try_from(at).unwrap());
        image[..4].copy_from_slice(&MAGIC);
        image
    }

    #[test]
    fn the_three_orders_give_one_image() {
        let image = image();
        for (order, start) in [
            (ByteOrder::Console, [0x80, 0x37, 0x12, 0x40]),
            (ByteOrder::Pairs, [0x37, 0x80, 0x40, 0x12]),
            (ByteOrder::Words, [0x40, 0x12, 0x37, 0x80]),
        ] {
            let mut file = image;
            for word in file.chunks_exact_mut(4) {
                order.put(word.first_chunk_mut().unwrap());
            }
            assert_eq!(file[..4], start);
            assert_eq!(ByteOrder::of(&file), order);
            assert!(has_magic(&file));
            assert_eq!(*in_console_order(&file), image);
        }
    }

    #[test]
    fn other_timing_bytes_keep_their_order_and_identify_nothing() {
        let mut file = image();
        file[..4].copy_from_slice(&[0x80, 0x37, 0x07, 0x40]);
        assert!(!has_magic(&file));
        assert_eq!(*in_console_order(&file), file);
        file[..4].copy_from_slice(&[0x37, 0x80, 0x40, 0x07]);
        assert_eq!(in_console_order(&file)[..4], [0x80, 0x37, 0x07, 0x40]);
        // The bytes at the end of a file that is cut stay.
        assert_eq!(*in_console_order(&[0x37, 0x80, 0x40]), [0x37, 0x80, 0x40]);
        assert!(!has_magic(&[]));
    }

    #[test]
    fn the_destination_chooses_the_television() {
        for (codes, television_of) in [
            ("AEJCGKN\0", Television::Ntsc),
            ("DFHILPSUWXYZ", Television::Pal),
            ("B", Television::Mpal),
        ] {
            for code in codes.bytes() {
                let mut image = image();
                image[0x3e] = code;
                assert_eq!(television(&image), television_of, "{code}");
            }
        }
        assert_eq!(television(&[]), Television::Ntsc);
    }

    #[test]
    fn only_a_homebrew_header_names_its_save_memory() {
        let mut image = image();
        assert_eq!(declared_save(&image), None);
        image[0x3c..0x3e].copy_from_slice(b"ED");
        for (flags, save) in [
            (0x03, Some(DeclaredSave::None)),
            (0x10, Some(DeclaredSave::Eeprom4k)),
            (0x2c, Some(DeclaredSave::Eeprom16k)),
            (0x30, Some(DeclaredSave::Sram)),
            (0x40, Some(DeclaredSave::SramBanked)),
            (0x50, Some(DeclaredSave::Flash)),
            (0x60, None),
        ] {
            image[0x3f] = flags;
            assert_eq!(declared_save(&image), save);
        }
        assert_eq!(declared_save(&image[..0x3f]), None);
    }
}
