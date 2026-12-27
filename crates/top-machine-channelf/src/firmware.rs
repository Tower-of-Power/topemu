// SPDX-License-Identifier: MPL-2.0
//! The two firmware chips, recognised by SHA-1 (lib.rs note 4).

use alloc::{boxed::Box, format};

use sha1::{Digest, Sha1};
use top_f8::ROM_LEN;

/// A known content of one firmware chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KnownImage {
    pub chip: Chip,
    /// The maker's name of the chip.
    pub name: &'static str,
    /// SHA-1 of its 1,024 bytes, in lower case hexadecimal digits.
    pub sha1: &'static str,
}

/// Every content a chip is known to have. The first chip has two versions.
pub const KNOWN: [KnownImage; 3] = [
    KnownImage {
        chip: Chip::First,
        name: "SL31253",
        sha1: "81193965a374d77b99b4743d317824b53c3e3c78",
    },
    KnownImage {
        chip: Chip::First,
        name: "SL90025",
        sha1: "759e2ed31fbde4a2d8daf8b9f3e0dffebc90dae2",
    },
    KnownImage {
        chip: Chip::Second,
        name: "SL31254",
        sha1: "8f70d1b74483ba3a37e86cf16c849d601a8c3d2c",
    },
];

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
    first: Option<KnownImage>,
    pub(crate) chips: [Box<[u8; ROM_LEN]>; 2],
}

fn check(
    chip: Chip,
    image: Option<&[u8]>,
) -> Result<(Box<[u8; ROM_LEN]>, KnownImage), FirmwareError> {
    let image = image.ok_or(FirmwareError::Missing(chip))?;
    let rom: &[u8; ROM_LEN] = image.try_into().map_err(|_| FirmwareError::Unknown(chip))?;
    let sha1 = format!("{:x}", Sha1::digest(rom));
    if let Some(&known) = KNOWN
        .iter()
        .find(|known| known.chip == chip && known.sha1 == sha1)
    {
        Ok((Box::new(*rom), known))
    } else {
        Err(FirmwareError::Unknown(chip))
    }
}

impl Firmware {
    /// Revision in the first socket. An authored test program has no part number.
    #[must_use]
    pub const fn first(&self) -> Option<KnownImage> {
        self.first
    }

    /// The original and later firmware sets (plan D10). PAL board assignments
    /// are preferences only, since no model-specific dumps are known (Q8).
    #[must_use]
    pub const fn preferred(model: crate::Model) -> KnownImage {
        match model {
            crate::Model::FirstNtsc | crate::Model::FirstPal => KNOWN[0],
            crate::Model::SecondNtsc | crate::Model::SecondPal => KNOWN[1],
        }
    }

    /// Takes the images of the two chips.
    ///
    /// # Errors
    /// Names the chip whose image is missing or not a known one.
    pub fn new(first: Option<&[u8]>, second: Option<&[u8]>) -> Result<Self, FirmwareError> {
        let (first, revision) = check(Chip::First, first)?;
        Ok(Self {
            first: Some(revision),
            chips: [first, check(Chip::Second, second)?.0],
        })
    }

    /// Keep the common second chip while selecting a different revision.
    ///
    /// # Errors
    /// Refuses unrecognised contents in either socket.
    pub fn with_first(&self, image: &[u8]) -> Result<Self, FirmwareError> {
        Self::new(Some(image), Some(self.chips[1].as_slice()))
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
            first: None,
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
            check(Chip::Second, Some(&blank)),
            Err(FirmwareError::Unknown(Chip::Second))
        );
        assert_eq!(
            check(Chip::Second, None),
            Err(FirmwareError::Missing(Chip::Second))
        );
        assert_eq!(
            FirmwareError::Missing(Chip::Second).to_string(),
            "the second firmware chip (SL31254) is missing"
        );
    }

    #[test]
    fn system_ii_checks_the_first_chip_even_without_a_host_resolver() {
        use crate::{LaunchError, Machine, Model};

        // Substitute only the revision metadata on an authored program.
        let mut firmware = Firmware::authored(&[]);
        firmware.first = Some(KNOWN[0]);
        assert!(matches!(
            Machine::power_on(Model::SecondNtsc, firmware.clone(), None),
            Err(LaunchError::SystemIiRequiresSl90025)
        ));
        assert!(Machine::power_on(Model::SecondPal, firmware.clone(), None).is_ok());
        firmware.first = Some(KNOWN[1]);
        assert!(Machine::power_on(Model::SecondNtsc, firmware, None).is_ok());
    }

    #[test]
    fn the_known_hashes_are_the_documented_ones() {
        let document = include_str!("../../../docs/research/channelf/hardware.md");
        for known in KNOWN {
            let line = document.lines().find(|line| line.contains(known.sha1));
            assert!(
                line.is_some_and(|line| line.contains(known.name)),
                "{}",
                known.name
            );
        }
    }
}
