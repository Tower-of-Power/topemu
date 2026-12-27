// SPDX-License-Identifier: MPL-2.0
//! Firmware of the consoles \[1, section 11]: its parts, the two ways they are
//! packaged, and the digests that name them (quirk 89). The user supplies the
//! files; none is in the repository.
//!
//! [`Manifest::read`] takes files without names, in any order. A file or a part
//! of it counts when its digest is known.

use alloc::{boxed::Box, string::String, vec::Vec};

use sha1::{Digest, Sha1};

use crate::Model;
use crate::memory::Roms;
use crate::system::{SERIAL_ROM_SIZE, blank_serial_rom};

/// A part of the firmware.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Part {
    /// System ROM, with the reset vector.
    System = 0,
    /// Operating system ROM.
    Os = 1,
    /// 16-dot font.
    Font = 2,
    /// Dictionary.
    Dictionary = 3,
    /// First quarter of the extension ROM.
    Extension0 = 4,
    /// Second quarter.
    Extension1 = 5,
    /// Third quarter.
    Extension2 = 6,
    /// Last quarter.
    Extension3 = 7,
    /// 20-dot font. Its place in the console's map is not known (U-4722).
    Font20 = 8,
    /// Serial identification ROM.
    SerialId = 9,
}

/// Number of parts.
const PARTS: usize = Part::ALL.len();

impl Part {
    /// Every part, in the order of the discriminants.
    pub const ALL: [Self; 10] = [
        Self::System,
        Self::Os,
        Self::Font,
        Self::Dictionary,
        Self::Extension0,
        Self::Extension1,
        Self::Extension2,
        Self::Extension3,
        Self::Font20,
        Self::SerialId,
    ];

    /// Size in bytes.
    #[must_use]
    pub const fn size(self) -> usize {
        match self {
            Self::System | Self::Font => 0x4_0000,
            Self::SerialId => crate::system::SERIAL_ROM_SIZE,
            _ => 0x8_0000,
        }
    }

    /// Whether the console needs it to start.
    #[must_use]
    pub const fn required(self) -> bool {
        !matches!(self, Self::Font20 | Self::SerialId)
    }
}

/// Size of each mask ROM of the first console.
pub const MASK_ROM_SIZE: usize = 0x20_0000;

/// A 2 MiB mask ROM that holds several parts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaskRom {
    /// Position on the board, as the usual file names give it.
    pub name: &'static str,
    /// Parts in file order. They fill the file.
    pub parts: &'static [Part],
    /// SHA-1 digests of the whole file in circulation. Two pairs exist and none
    /// is confirmed as the better dump, so the parts with a digest of their
    /// own decide (U-4716).
    pub sha1: [&'static str; 2],
}

/// The two mask ROMs of the first console.
pub const MASK_ROMS: [MaskRom; 2] = [
    MaskRom {
        name: "m36",
        parts: &[
            Part::Os,
            Part::Extension0,
            Part::Extension1,
            Part::Extension2,
        ],
        sha1: [
            "5721c5f9657c570638352fa9acac57fa8d0b94bd",
            "ee44bb11ce65086e9a982a375d23b3a50e9c4517",
        ],
    },
    MaskRom {
        name: "m37",
        parts: &[
            Part::Extension3,
            Part::Font20,
            Part::Dictionary,
            Part::Font,
            Part::System,
        ],
        sha1: [
            "e273b5fa618373bdf7536495cd53c8aac1cce9a5",
            "0f2ccf38a5e1b8d96251d66b61a953a3617546b4",
        ],
    },
];

/// The firmware of one model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Manifest {
    /// Board for which these parts have been identified.
    pub model: Model,
    /// SHA-1 digest of each part, by its discriminant. None: no source
    /// gives one, so the part counts only in a mask ROM whose own digest is
    /// listed.
    pub sha1: [Option<&'static str>; PARTS],
    /// Mask ROMs that can bring the parts together.
    pub mask_roms: &'static [MaskRom],
}

/// The console and the Marty 2.
pub const CONSOLE: Manifest = Manifest {
    model: Model::Console,
    sha1: [
        Some("7b1c97fa778986134104a6964c8fe13e3654f52e"),
        Some("99cd51c5677288ad8ef711b4ac25d981fd586884"),
        Some("a216482ea3162f348fcf77fea78e0b2e4288091a"),
        Some("7564020dba71deee27184824b84dbbbb7c72aa4e"),
        Some("1611fc4683dab72e56a5d0ee0f757e5878900b31"),
        Some("167d8ae47312cdaa30b8597144f60f54ce9f74d3"),
        Some("b2ed2ba42b8132d139480484fe116ba7774e1604"),
        Some("19b669aa6488bdaf8569e89b1b1067e51246a768"),
        None,
        Some("e4d3be54e66931c947993ded9ddbae716ad51ca5"),
    ],
    mask_roms: &MASK_ROMS,
};

/// The Car Marty: its system, extension and serial ROMs are others. Only split
/// files are known.
pub const CAR: Manifest = Manifest {
    model: Model::Car,
    sha1: [
        Some("e6c359177e4e9fb5bbb7989c6bbf6e95c091fd88"),
        CONSOLE.sha1[Part::Os as usize],
        CONSOLE.sha1[Part::Font as usize],
        CONSOLE.sha1[Part::Dictionary as usize],
        Some("0ce89952a7901dd4d256939a6bc8597f87e51ae7"),
        Some("4b3378c772302622f8e1139ed0caa7da1ab3c780"),
        Some("1cd8c39f3b940e03f9fe999ebcf7fd693f843d04"),
        Some("a77d8014e41e9ff0f321e156c0fe1a45a0c5e58e"),
        None,
        Some("483087d823c3952cc29bd827e5ef36d12c57ad49"),
    ],
    mask_roms: &[],
};

/// Something in the files that the manifest does not know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unknown {
    /// The whole file with this number, counted from zero.
    File(usize),
    /// One part inside a mask ROM that is known otherwise.
    Part {
        /// Number of the file.
        file: usize,
        /// The part that should be there.
        part: Part,
    },
}

/// The parts that some files brought.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Firmware {
    model: Model,
    parts: [Option<Box<[u8]>>; PARTS],
    unknown: Vec<Unknown>,
}

impl Model {
    /// The parts and packagings admitted for this board alone.
    #[must_use]
    pub const fn manifest(self) -> &'static Manifest {
        match self {
            Self::Console => &CONSOLE,
            Self::Car => &CAR,
        }
    }
}

impl Manifest {
    /// Find the parts in these files. When a part comes twice, its first copy
    /// stays.
    #[must_use]
    pub fn read<'a>(&self, files: impl IntoIterator<Item = &'a [u8]>) -> Firmware {
        let mut firmware = Firmware {
            model: self.model,
            parts: [const { None }; PARTS],
            unknown: Vec::new(),
        };
        for (number, file) in files.into_iter().enumerate() {
            if let Some((part, bytes)) = self.split_file(file) {
                firmware.add(part, bytes);
            } else if !self.read_mask_rom(number, file, &mut firmware) {
                firmware.unknown.push(Unknown::File(number));
            }
        }
        firmware
    }

    /// The one part that the file holds, in the console's byte order.
    fn split_file(&self, file: &[u8]) -> Option<(Part, Box<[u8]>)> {
        // Few files have the size of a part: do not copy the others.
        if !Part::ALL.iter().any(|part| part.size() == file.len()) {
            return None;
        }
        [Box::from(file), swapped(file)]
            .into_iter()
            .find_map(|bytes| {
                let digest = sha1(&bytes);
                let part = Part::ALL.into_iter().find(|&part| {
                    part.size() == bytes.len() && self.sha1[part as usize] == Some(&*digest)
                })?;
                Some((part, bytes))
            })
    }

    /// Take the parts out of a mask ROM. False when it is none that is known.
    fn read_mask_rom(&self, number: usize, file: &[u8], firmware: &mut Firmware) -> bool {
        if self.mask_roms.is_empty() || file.len() != MASK_ROM_SIZE {
            return false;
        }
        let other = swapped(file);
        let whole = [sha1(file), sha1(&other)];
        let listed = |rom: &MaskRom| whole.iter().any(|digest| rom.sha1.contains(&&**digest));
        // One known part tells which ROM it is and its byte order.
        for bytes in [file, &other] {
            for rom in self.mask_roms {
                let checks: Vec<_> = rom
                    .pieces(bytes)
                    .map(|(part, piece)| {
                        let known = self.sha1[part as usize].map(|known| known == sha1(piece));
                        (part, piece, known)
                    })
                    .collect();
                if !checks.iter().any(|(.., known)| *known == Some(true)) {
                    continue;
                }
                for (part, piece, known) in checks {
                    if known.unwrap_or_else(|| listed(rom)) {
                        firmware.add(part, Box::from(piece));
                    } else {
                        firmware.unknown.push(Unknown::Part { file: number, part });
                    }
                }
                return true;
            }
        }
        // A digest of the whole file tells at least what should be there.
        let Some(rom) = self.mask_roms.iter().find(|rom| listed(rom)) else {
            return false;
        };
        let parts = rom.parts.iter();
        firmware
            .unknown
            .extend(parts.map(|&part| Unknown::Part { file: number, part }));
        true
    }
}

impl MaskRom {
    /// Its parts with their bytes.
    fn pieces<'a>(&self, file: &'a [u8]) -> impl Iterator<Item = (Part, &'a [u8])> {
        let mut rest = file;
        self.parts.iter().map_while(move |&part| {
            let (piece, after) = rest.split_at_checked(part.size())?;
            rest = after;
            Some((part, piece))
        })
    }
}

impl Firmware {
    fn add(&mut self, part: Part, bytes: Box<[u8]>) {
        self.parts[part as usize].get_or_insert(bytes);
    }

    /// Bytes of a part, if the files brought it.
    #[must_use]
    pub fn part(&self, part: Part) -> Option<&[u8]> {
        self.parts[part as usize].as_deref()
    }

    /// Required parts that no file brought.
    pub fn missing(&self) -> impl Iterator<Item = Part> {
        Part::ALL
            .into_iter()
            .filter(|&part| part.required() && self.part(part).is_none())
    }

    /// What the manifest does not know, in the order of the files.
    #[must_use]
    pub fn unknown(&self) -> &[Unknown] {
        &self.unknown
    }

    /// The serial chip of the same set, with the family fallback if absent.
    #[must_use]
    pub fn serial_rom(&self) -> [u8; SERIAL_ROM_SIZE] {
        self.part(Part::SerialId)
            .and_then(|bytes| bytes.try_into().ok())
            .unwrap_or_else(blank_serial_rom)
    }

    /// The images for the memory map, bound to the identifying manifest.
    ///
    /// # Errors
    /// The first required part that is missing. [`Self::missing`] has them all.
    pub fn roms(&self) -> Result<Roms, Part> {
        Roms::for_model(self.model, |part| self.part(part))
    }
}

/// The two bytes of each 16-bit word the other way round.
fn swapped(bytes: &[u8]) -> Box<[u8]> {
    let mut bytes: Box<[u8]> = Box::from(bytes);
    for word in bytes.chunks_exact_mut(2) {
        word.swap(0, 1);
    }
    bytes
}

/// SHA-1 digest as the manifests write it.
fn sha1(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(40);
    for byte in Sha1::digest(bytes) {
        for digit in [byte >> 4, byte & 0x0f] {
            text.extend(char::from_digit(u32::from(digit), 16));
        }
    }
    text
}

#[cfg(test)]
mod tests;
