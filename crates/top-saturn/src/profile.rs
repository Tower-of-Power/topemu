// SPDX-License-Identifier: MPL-2.0
//! Console profiles: what distinguishes one Saturn from another.
//!
//! A model fixes both the area wiring and the boot ROM group. Once selected,
//! the area and the actual image are all the machine needs to keep. Board
//! revisions that merge chips share a profile (community, \[4] of the crate
//! header). Area codes are official \[3]. Firmware groups follow note 7.

use core::fmt;

use sha1::{Digest, Sha1};
use top_smpc::Area;

use crate::map::BOOT_ROM_BYTES;
use crate::timing::Standard;

/// What the version register of the SCU gives. Reading of reference 5 of the
/// crate header.
pub const SCU_VERSION: u8 = 4;
/// The same for the VDP2.
pub const VDP2_VERSION: u8 = 0;

/// Time of each SMPC command in periods of its 4 MHz clock, in the order of
/// `top_smpc::Command::ALL`. The two clock changes and SYSRES take the 100 ms
/// of the SMPC manual, table 2.1, without the addition that it leaves open.
/// The others are readings of reference 5: U-4850.
pub const COMMAND_PERIODS: [u32; 16] = [
    92, 92, 92, 92, 92, 92, 92, 400_000, 400_000, 400_000, 1_044, 472, 326, 92, 92, 92,
];

/// Console choices. The licensed models fix their own jumpers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Model {
    /// Sega HST-3200/3210/3220 and MK-80000/80200 series, by area.
    Sega(Area),
    /// Victor's Japanese V-Saturn.
    Victor,
    /// Hitachi's Japanese Hi-Saturn.
    Hitachi,
    /// Korean Samsung Saturn. Ymir lists 1.02a (\[9] of the crate header,
    /// single source). No owner-supplied image confirms it yet.
    Samsung,
}

impl Model {
    /// The wiring seen by the SMPC and the video circuit.
    #[must_use]
    pub const fn profile(self) -> Profile {
        let area = match self {
            Self::Sega(area) => area,
            Self::Victor | Self::Hitachi => Area::Japan,
            Self::Samsung => Area::Korea,
        };
        Profile { area }
    }

    /// The required group, even when no image of it is available. The area
    /// alone cannot select a ROM on a licensed board.
    #[must_use]
    pub const fn firmware(self) -> FirmwareGroup {
        match self {
            Self::Sega(Area::Japan | Area::AsiaNtsc) => FirmwareGroup::Japan,
            Self::Sega(
                Area::NorthAmerica
                | Area::CentralSouthAmericaNtsc
                | Area::Korea
                | Area::AsiaPal
                | Area::EuropePal
                | Area::CentralSouthAmericaPal,
            ) => FirmwareGroup::Overseas,
            Self::Victor => FirmwareGroup::VSaturn,
            Self::Hitachi => FirmwareGroup::HiSaturn,
            Self::Samsung => FirmwareGroup::Samsung,
        }
    }
}

/// Boot ROM families, by the consoles that carry them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirmwareGroup {
    Japan,
    Overseas,
    VSaturn,
    HiSaturn,
    Samsung,
}

impl fmt::Display for FirmwareGroup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Japan => "Japan",
            Self::Overseas => "Overseas",
            Self::VSaturn => "V-Saturn",
            Self::HiSaturn => "Hi-Saturn",
            Self::Samsung => "Samsung",
        })
    }
}

/// One distinct 512 KiB image in the owner's firmware pool.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BootRom {
    pub group: FirmwareGroup,
    pub version: &'static str,
    /// Lower-case hexadecimal SHA-1 over the complete file.
    pub sha1: &'static str,
}

/// Owner-supplied images measured for `docs/research/saturn/README.md` §11.
pub const BOOT_ROMS: [BootRom; 8] = [
    BootRom {
        group: FirmwareGroup::Japan,
        version: "1.00",
        sha1: "2b8cb4f87580683eb4d760e4ed210813d667f0a2",
    },
    BootRom {
        group: FirmwareGroup::Japan,
        version: "1.003",
        sha1: "7b23b53d62de0f29a23e423d0fe751dfb469c2fa",
    },
    BootRom {
        group: FirmwareGroup::Japan,
        version: "1.01",
        sha1: "df94c5b4d47eb3cc404d88b33a8fda237eaf4720",
    },
    BootRom {
        group: FirmwareGroup::Overseas,
        version: "1.00a",
        sha1: "3bb41feb82838ab9a35601ac666de5aacfd17a58",
    },
    BootRom {
        group: FirmwareGroup::Overseas,
        version: "1.01a",
        sha1: "faa8ea183a6d7bbe5d4e03bb1332519800d3fbc3",
    },
    BootRom {
        group: FirmwareGroup::VSaturn,
        version: "1.01",
        sha1: "4154e11959f3d5639b11d7902b3a393a99fb5776",
    },
    BootRom {
        group: FirmwareGroup::HiSaturn,
        version: "1.01",
        sha1: "49d8493008fa715ca0c94d99817a5439d6f2c796",
    },
    BootRom {
        group: FirmwareGroup::HiSaturn,
        version: "1.02",
        sha1: "8a22710e09ce75f39625894366cafe503ed1942d",
    },
];

/// Why an image cannot start the selected console.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirmwareError {
    Missing(FirmwareGroup),
    Size(usize),
    Unknown(FirmwareGroup),
    WrongGroup {
        expected: FirmwareGroup,
        found: FirmwareGroup,
    },
}

impl fmt::Display for FirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(group) => write!(f, "missing Saturn boot ROM for {group}"),
            Self::Size(len) => write!(
                f,
                "Saturn boot ROM has {len} bytes, expected {BOOT_ROM_BYTES}"
            ),
            Self::Unknown(group) if !BOOT_ROMS.iter().any(|rom| rom.group == *group) => {
                write!(f, "no verified Saturn boot ROM is catalogued for {group}")
            }
            Self::Unknown(group) => write!(f, "unknown Saturn boot ROM SHA-1, expected {group}"),
            Self::WrongGroup { expected, found } => {
                write!(f, "Saturn boot ROM is for {found}, expected {expected}")
            }
        }
    }
}

impl core::error::Error for FirmwareError {}

impl FirmwareGroup {
    /// Look up a hexadecimal digest, for hosts that index firmware by hash.
    ///
    /// # Errors
    /// Rejects an unknown digest or an image for a different console.
    pub fn select(self, sha1: &str) -> Result<&'static BootRom, FirmwareError> {
        let rom = BOOT_ROMS
            .iter()
            .find(|rom| rom.sha1.eq_ignore_ascii_case(sha1))
            .ok_or(FirmwareError::Unknown(self))?;
        if rom.group != self {
            return Err(FirmwareError::WrongGroup {
                expected: self,
                found: rom.group,
            });
        }
        Ok(rom)
    }

    /// Verify the actual file before handing its bytes to the board.
    ///
    /// # Errors
    /// Refuses missing, wrong-sized, unknown and mismatched images.
    pub fn verify(self, image: Option<&[u8]>) -> Result<&[u8], FirmwareError> {
        let bytes = image.ok_or(FirmwareError::Missing(self))?;
        self.identify(bytes)?;
        Ok(bytes)
    }

    /// Identify the precise revision when offsets depend on the boot ROM.
    ///
    /// # Errors
    /// Refuses wrong-sized, unknown and mismatched images.
    pub fn identify(self, bytes: &[u8]) -> Result<&'static BootRom, FirmwareError> {
        if bytes.len() != BOOT_ROM_BYTES as usize {
            return Err(FirmwareError::Size(bytes.len()));
        }
        self.select(&image_sha1(bytes))
    }
}

fn image_sha1(bytes: &[u8]) -> alloc::string::String {
    alloc::format!("{:x}", Sha1::digest(bytes))
}

/// Area wiring of a running console. Keep the [`Model`] to select firmware
/// with [`Model::firmware`]. Only a known Sega board can be reconstructed
/// from the area alone via [`Model::Sega`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Profile {
    pub area: Area,
}

impl Profile {
    #[must_use]
    pub const fn standard(self) -> Standard {
        if self.area.is_pal() {
            Standard::Pal
        } else {
            Standard::Ntsc
        }
    }

    /// The letter that a disc's system area must list for this console to
    /// accept it. Official: technical bulletin 11, area symbol list.
    #[must_use]
    pub const fn area_symbol(self) -> u8 {
        match self.area {
            Area::Japan => b'J',
            Area::AsiaNtsc => b'T',
            Area::NorthAmerica => b'U',
            Area::CentralSouthAmericaNtsc => b'B',
            Area::Korea => b'K',
            Area::AsiaPal => b'A',
            Area::EuropePal => b'E',
            Area::CentralSouthAmericaPal => b'L',
        }
    }
}

#[test]
fn boot_rom_digest_covers_the_entire_image_in_file_order() {
    let mut image = alloc::vec![0; BOOT_ROM_BYTES as usize];
    image[0] = 1;
    image[BOOT_ROM_BYTES as usize - 1] = 2;
    assert_eq!(
        image_sha1(&image),
        "f2ead7b68d8b97fb514a65ba00b66b02c0f8f9ef"
    );
}
