// SPDX-License-Identifier: MPL-2.0
//! The two firmware chips, recognised by SHA-1 (lib.rs note 4).

use alloc::boxed::Box;

use sha1::{Digest, Sha1};
use top_f8::ROM_LEN;

/// SL31253 and SL90025, the two known contents of the first chip.
const FIRST: [[u8; 20]; 2] = [
    [
        0x81, 0x19, 0x39, 0x65, 0xa3, 0x74, 0xd7, 0x7b, 0x99, 0xb4, 0x74, 0x3d, 0x31, 0x78, 0x24,
        0xb5, 0x3c, 0x3e, 0x3c, 0x78,
    ],
    [
        0x75, 0x9e, 0x2e, 0xd3, 0x1f, 0xbd, 0xe4, 0xa2, 0xd8, 0xda, 0xf8, 0xb9, 0xf3, 0xe0, 0xdf,
        0xfe, 0xbc, 0x90, 0xda, 0xe2,
    ],
];
/// SL31254, the second chip of both.
const SECOND: [[u8; 20]; 1] = [[
    0x8f, 0x70, 0xd1, 0xb7, 0x44, 0x83, 0xba, 0x3a, 0x37, 0xe8, 0x6c, 0xf1, 0x6c, 0x84, 0x9d, 0x60,
    0x1a, 0x8c, 0x3d, 0x2c,
]];

/// A place on the board for a firmware chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Chip {
    /// Address `0000`: SL31253 or SL90025.
    First,
    /// Address `0400`: SL31254.
    Second,
}

impl core::fmt::Display for Chip {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::First => "the first firmware chip (SL31253 or SL90025)",
            Self::Second => "the second firmware chip (SL31254)",
        })
    }
}

/// Why the firmware was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirmwareError {
    /// There is no image for the chip.
    Missing(Chip),
    /// The image is not a known one for the chip.
    Unknown(Chip),
}

impl core::fmt::Display for FirmwareError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Missing(chip) => write!(f, "{chip} is missing"),
            Self::Unknown(chip) => write!(f, "the image for {chip} is not a known one"),
        }
    }
}

impl core::error::Error for FirmwareError {}

/// The contents of the two firmware chips.
#[derive(Clone)]
pub struct Firmware {
    pub(crate) chips: [Box<[u8; ROM_LEN]>; 2],
}

fn check(
    chip: Chip,
    image: Option<&[u8]>,
    known: &[[u8; 20]],
) -> Result<Box<[u8; ROM_LEN]>, FirmwareError> {
    let image = image.ok_or(FirmwareError::Missing(chip))?;
    let rom: &[u8; ROM_LEN] = image.try_into().map_err(|_| FirmwareError::Unknown(chip))?;
    if known.contains(&Sha1::digest(rom).into()) {
        Ok(Box::new(*rom))
    } else {
        Err(FirmwareError::Unknown(chip))
    }
}

impl Firmware {
    /// Takes the images of the two chips.
    ///
    /// # Errors
    /// Names the chip whose image is missing or not a known one.
    pub fn new(first: Option<&[u8]>, second: Option<&[u8]>) -> Result<Self, FirmwareError> {
        Ok(Self {
            chips: [
                check(Chip::First, first, &FIRST)?,
                check(Chip::Second, second, &SECOND)?,
            ],
        })
    }

    /// A program of this project in place of the firmware, padded with
    /// no-operations. For tests: a launch from files goes through
    /// [`Firmware::new`]. A state names the contents, so it fits no launch
    /// with the real chips.
    ///
    /// # Panics
    /// If the program is longer than the two chips.
    #[must_use]
    pub fn authored(program: &[u8]) -> Self {
        let mut image = [0x2b; 2 * ROM_LEN];
        image[..program.len()].copy_from_slice(program);
        let (first, second) = image.split_at(ROM_LEN);
        Self {
            chips: [first, second].map(|half| Box::new(half.try_into().unwrap())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_unknown_images_are_refused_by_name() {
        use alloc::string::ToString;

        let blank = [0; ROM_LEN];
        let error = |first, second| Firmware::new(first, second).err().unwrap();
        assert_eq!(error(None, None), FirmwareError::Missing(Chip::First));
        assert_eq!(
            error(Some(&blank), Some(&blank)),
            FirmwareError::Unknown(Chip::First)
        );
        assert_eq!(
            error(Some(&blank[1..]), None),
            FirmwareError::Unknown(Chip::First)
        );
        assert_eq!(
            check(Chip::Second, Some(&blank), &SECOND),
            Err(FirmwareError::Unknown(Chip::Second))
        );
        assert_eq!(
            check(Chip::Second, None, &SECOND),
            Err(FirmwareError::Missing(Chip::Second))
        );
        assert_eq!(
            FirmwareError::Missing(Chip::Second).to_string(),
            "the second firmware chip (SL31254) is missing"
        );
        // SHA-1 of 1 KiB of zeros, so the check accepts what it is told to.
        let digest = Sha1::digest(blank).into();
        assert!(check(Chip::First, Some(&blank), &[digest]).is_ok());
    }

    #[test]
    fn the_known_hashes_are_the_documented_ones() {
        use alloc::string::String;
        use core::fmt::Write as _;

        let hex = |hash: &[u8; 20]| {
            let mut text = String::new();
            for byte in hash {
                write!(text, "{byte:02x}").unwrap();
            }
            text
        };
        let document = include_str!("../../../docs/research/channelf/hardware.md");
        for (hash, part) in [
            (&FIRST[0], "SL31253"),
            (&FIRST[1], "SL90025"),
            (&SECOND[0], "SL31254"),
        ] {
            let hash = hex(hash);
            let line = document.lines().find(|line| line.contains(&hash));
            assert!(line.is_some_and(|line| line.contains(part)), "{part}");
        }
    }
}
