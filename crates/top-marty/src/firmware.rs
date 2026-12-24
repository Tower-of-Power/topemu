// SPDX-License-Identifier: MPL-2.0
//! Firmware parts, the two ways they are packaged, and their digests
//! \[1, section 11]. The user supplies the files; none is in the repository.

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
}

impl Part {
    /// Every part, in the order of the discriminants.
    pub const ALL: [Self; 9] = [
        Self::System,
        Self::Os,
        Self::Font,
        Self::Dictionary,
        Self::Extension0,
        Self::Extension1,
        Self::Extension2,
        Self::Extension3,
        Self::Font20,
    ];

    /// Size in bytes.
    #[must_use]
    pub const fn size(self) -> usize {
        match self {
            Self::System | Self::Font => 0x4_0000,
            _ => 0x8_0000,
        }
    }

    /// Whether the console needs it to start.
    #[must_use]
    pub const fn required(self) -> bool {
        !matches!(self, Self::Font20)
    }

    /// SHA-1 digests of the known split files: first the console and Marty 2,
    /// then the Car Marty where it differs.
    #[must_use]
    pub const fn sha1(self) -> &'static [&'static str] {
        match self {
            Self::System => &[
                "7b1c97fa778986134104a6964c8fe13e3654f52e",
                "e6c359177e4e9fb5bbb7989c6bbf6e95c091fd88",
            ],
            Self::Os => &["99cd51c5677288ad8ef711b4ac25d981fd586884"],
            Self::Font => &["a216482ea3162f348fcf77fea78e0b2e4288091a"],
            Self::Dictionary => &["7564020dba71deee27184824b84dbbbb7c72aa4e"],
            Self::Extension0 => &[
                "1611fc4683dab72e56a5d0ee0f757e5878900b31",
                "0ce89952a7901dd4d256939a6bc8597f87e51ae7",
            ],
            Self::Extension1 => &[
                "167d8ae47312cdaa30b8597144f60f54ce9f74d3",
                "4b3378c772302622f8e1139ed0caa7da1ab3c780",
            ],
            Self::Extension2 => &[
                "b2ed2ba42b8132d139480484fe116ba7774e1604",
                "1cd8c39f3b940e03f9fe999ebcf7fd693f843d04",
            ],
            Self::Extension3 => &[
                "19b669aa6488bdaf8569e89b1b1067e51246a768",
                "a77d8014e41e9ff0f321e156c0fe1a45a0c5e58e",
            ],
            Self::Font20 => &[],
        }
    }
}

/// Size of each mask ROM of the first console.
pub const MASK_ROM_SIZE: usize = 0x20_0000;

/// One of the two mask ROMs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaskRom {
    /// Position on the board, as the usual file names give it.
    pub name: &'static str,
    /// Parts in file order. They fill the file.
    pub parts: &'static [Part],
    /// SHA-1 digests in circulation. Two pairs exist and none is confirmed as
    /// the better dump, so the parts are checked too (U-4716).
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

impl MaskRom {
    /// Bytes of a part inside the file, if this ROM holds it.
    #[must_use]
    pub fn part<'a>(&self, image: &'a [u8], part: Part) -> Option<&'a [u8]> {
        let position = self.parts.iter().position(|p| *p == part)?;
        let start: usize = self.parts[..position].iter().map(|p| p.size()).sum();
        image.get(start..start + part.size())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_fill_the_mask_roms_once() {
        let mut seen = [0; 9];
        for rom in MASK_ROMS {
            let size: usize = rom.parts.iter().map(|p| p.size()).sum();
            assert_eq!(size, MASK_ROM_SIZE);
            for part in rom.parts {
                seen[*part as usize] += 1;
            }
        }
        assert_eq!(seen, [1; 9]);
    }

    #[test]
    fn a_short_image_has_no_last_part() {
        let image = [0u8; 16];
        assert_eq!(MASK_ROMS[1].part(&image, Part::System), None);
        assert_eq!(MASK_ROMS[1].part(&image, Part::Os), None);
    }

    #[test]
    fn digests_have_forty_digits() {
        let parts = Part::ALL.iter().flat_map(|p| p.sha1().iter().copied());
        let roms = MASK_ROMS.iter().flat_map(|r| r.sha1);
        for digest in parts.chain(roms) {
            assert_eq!(digest.len(), 40);
            assert!(digest.bytes().all(|b| b.is_ascii_hexdigit()));
        }
        assert!(
            Part::ALL
                .iter()
                .all(|p| p.required() != p.sha1().is_empty())
        );
    }
}
