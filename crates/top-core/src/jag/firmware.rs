// SPDX-License-Identifier: MPL-2.0
//! Immutable firmware resolution before board construction (ADR-0035).
//!
//! The boot ROM that TopEmu carries (`firmware/jag-open`) has its own class.
//! One image has one class, so it is never accepted as a user's open image:
//!
//! | Class | Console bytes given | Result |
//! |---|---|---|
//! | `TopEmu` | none, or equal to the carried image | the carried image |
//! | `TopEmu` | anything else | [`BootError::Image`] with the expected hash |
//! | `TopEmu` on `cd` | any | [`BootError::Pairing`] |
//! | `Open` | the carried image or a stock one | [`BootError::Pairing`] |
//!
//! The class number and the image hash are part of the machine identity. The
//! class takes no development upload, because the ROM has no ready point for
//! one. The wave ROM is required with every class.

use alloc::{boxed::Box, string::String};
use sha1::{Digest, Sha1};
use sha2::Sha256;
use top_state::file::Medium;
use top_time::JagStandard;

use super::{MemoryTrack, OPEN_BOOT_SHA1, open_boot};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Board {
    #[default]
    Cart,
    Cd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Profile {
    pub board: Board,
    pub region: JagStandard,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            board: Board::Cart,
            region: JagStandard::Ntsc,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Console {
    #[default]
    SeriesK,
    ModelM,
    Stubulator93,
    Stubulator94,
    /// A user's own replacement image, or a project fixture.
    Open,
    /// The boot ROM that TopEmu carries. The discriminant is part of the
    /// machine identity, so new classes go at the end.
    TopEmu,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Expansion {
    #[default]
    Retail,
    Developer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Console,
    Wave,
    Expansion,
}

impl Role {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Console => "jag-console-boot",
            Self::Wave => "jag-jerry-wave",
            Self::Expansion => "jag-cd-expansion",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum BootError {
    Pairing {
        profile: Profile,
        console: Console,
        expansion: Expansion,
    },
    Image {
        profile: Profile,
        role: Role,
        requested: &'static str,
        expected_len: usize,
        expected_sha1: Option<&'static str>,
        found: Option<(usize, String)>,
    },
}

impl core::fmt::Display for BootError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Pairing {
                profile,
                console,
                expansion,
            } => {
                write!(
                    f,
                    "Jaguar {profile:?} cannot use {console:?} / {expansion:?} firmware"
                )
            }
            Self::Image {
                profile,
                role,
                requested,
                expected_len,
                expected_sha1,
                found,
            } => {
                write!(
                    f,
                    "Jaguar {profile:?} needs {} ({requested}, {expected_len} bytes",
                    role.name()
                )?;
                if let Some(hash) = expected_sha1 {
                    write!(f, ", SHA-1 {hash}")?;
                }
                if let Some((len, hash)) = found {
                    write!(f, "); found {len} bytes, SHA-1 {hash}")
                } else {
                    write!(f, "); image missing")
                }
            }
        }
    }
}

impl core::error::Error for BootError {}

pub(super) struct Image {
    pub bytes: Box<[u8]>,
    pub medium: Medium,
}

impl Clone for Image {
    fn clone(&self) -> Self {
        Self {
            bytes: self.bytes.clone(),
            medium: Medium {
                hash: self.medium.hash,
                len: self.medium.len,
            },
        }
    }
}

impl Image {
    pub(super) fn new(bytes: &[u8]) -> Self {
        Self {
            medium: Medium {
                hash: Sha256::digest(bytes).into(),
                len: bytes.len() as u64,
            },
            bytes: bytes.into(),
        }
    }

    fn resolve(
        profile: Profile,
        role: Role,
        requested: &'static str,
        expected_len: usize,
        expected_sha1: Option<&'static str>,
        bytes: Option<&[u8]>,
    ) -> Result<Self, BootError> {
        let found = bytes.map(|b| (b.len(), alloc::format!("{:x}", Sha1::digest(b))));
        if let (Some(bytes), Some((len, hash))) = (bytes, &found) {
            if *len == expected_len && expected_sha1.is_none_or(|expected| expected == hash) {
                return Ok(Self::new(bytes));
            }
        }
        Err(BootError::Image {
            profile,
            role,
            requested,
            expected_len,
            expected_sha1,
            found,
        })
    }
}

/// Resolved input. The board sees immutable bytes and their role identities.
#[derive(Clone)]
pub struct Firmware {
    pub(super) profile: Profile,
    pub(super) console: Image,
    pub(super) wave: Image,
    pub(super) expansion: Option<Image>,
    pub(super) console_class: Console,
    pub(super) expansion_class: Expansion,
    pub(super) memory_track: Option<MemoryTrack>,
    pub(super) cd_eeprom_seed: Option<[u8; 128]>,
}

impl Firmware {
    /// Select the chip fitted to the pass-through cartridge. Supply its
    /// program ROM through the normal cartridge argument at power-on.
    /// Power-on rejects this configuration without a CD board and a cartridge.
    #[must_use]
    pub const fn with_memory_track(mut self, part: MemoryTrack) -> Self {
        self.memory_track = Some(part);
        self
    }

    /// Supply the optional factory image used before loading a durable
    /// CD-unit save. Bytes are 64 big-endian words in address order.
    #[must_use]
    pub const fn with_cd_eeprom_seed(mut self, bytes: [u8; 128]) -> Self {
        self.cd_eeprom_seed = Some(bytes);
        self
    }

    /// The board and the television standard.
    #[must_use]
    pub const fn profile(&self) -> Profile {
        self.profile
    }

    /// Whose boot ROM the console has.
    #[must_use]
    pub const fn console(&self) -> Console {
        self.console_class
    }

    /// The SHA-256 of the boot ROM and of the wave ROM.
    #[must_use]
    pub const fn digests(&self) -> [[u8; 32]; 2] {
        [self.console.medium.hash, self.wave.medium.hash]
    }

    /// An NTSC cartridge board with project-authored console bytes and a
    /// blank wave ROM, for benchmarks and fixtures. `console` is loaded at
    /// the start of the 128 KiB socket and the rest reads all ones. No
    /// catalogue identity is checked, and user content never takes this path.
    #[must_use]
    pub fn synthetic(console: &[u8]) -> Self {
        let mut rom = alloc::vec![0xff; 0x2_0000];
        let len = console.len().min(rom.len());
        rom[..len].copy_from_slice(&console[..len]);
        Self {
            profile: Profile::default(),
            console: Image::new(&rom),
            wave: Image::new(&[0; 0x1000]),
            expansion: None,
            console_class: Console::Open,
            expansion_class: Expansion::Retail,
            memory_track: None,
            cd_eeprom_seed: None,
        }
    }

    /// A synthetic CD board for project-authored fixtures. The expansion
    /// image starts at ROM1 offset zero and is padded to the socket size.
    #[must_use]
    pub fn synthetic_cd(console: &[u8], expansion: &[u8]) -> Self {
        let mut firmware = Self::synthetic(console);
        let mut rom = alloc::vec![0xff; 0x4_0000];
        let len = expansion.len().min(rom.len());
        rom[..len].copy_from_slice(&expansion[..len]);
        firmware.profile.board = Board::Cd;
        firmware.expansion = Some(Image::new(&rom));
        firmware
    }

    /// A cartridge board fitted with the bundled TopEmu open boot ROM and a
    /// blank wave ROM, for project-authored fixtures. User content never takes
    /// this path.
    #[must_use]
    pub fn synthetic_topemu(standard: JagStandard) -> Self {
        Self {
            profile: Profile {
                board: Board::Cart,
                region: standard,
            },
            console: Image::new(&open_boot::image()),
            wave: Image::new(&[0; 0x1000]),
            expansion: None,
            console_class: Console::TopEmu,
            expansion_class: Expansion::Retail,
            memory_track: None,
            cd_eeprom_seed: None,
        }
    }

    /// Resolve the explicitly selected image per socket. [`Console::TopEmu`]
    /// needs no console bytes. Callers with a
    /// directory of candidates must identify a unique file for each role first.
    ///
    /// # Errors
    /// A socket is missing, does not match the selected catalogue row, or
    /// the specified combination is unsupported.
    pub fn resolve(
        profile: Profile,
        console: Console,
        expansion: Expansion,
        console_bytes: Option<&[u8]>,
        wave_bytes: Option<&[u8]>,
        expansion_bytes: Option<&[u8]>,
    ) -> Result<Self, BootError> {
        let cd = profile.board == Board::Cd;
        let stubulator = matches!(console, Console::Stubulator93 | Console::Stubulator94);
        if (cd && matches!(console, Console::Open | Console::TopEmu))
            || (cd && stubulator && expansion == Expansion::Retail)
            || (!cd && (expansion_bytes.is_some() || expansion != Expansion::Retail))
        {
            return Err(BootError::Pairing {
                profile,
                console,
                expansion,
            });
        }
        let (name, hash) = match console {
            Console::SeriesK => ("Series K", Some("f8991b0c385f4e5002fa2a7e2f5e61e8c5213356")),
            Console::ModelM => ("Model M", Some("af643900fea84234e08b616a6d27f03f0a61db96")),
            Console::Stubulator93 => (
                "Stubulator '93",
                Some("8377ff6c6527721e2e7f8458314d782925ce4590"),
            ),
            Console::Stubulator94 => (
                "Stubulator '94",
                Some("4f87982b6e16072e58a5653a3f763c8b4b3bffcc"),
            ),
            Console::Open => ("explicit open replacement", None),
            Console::TopEmu => ("TopEmu open boot ROM, version 3", Some(OPEN_BOOT_SHA1)),
        };
        let bundled =
            (console == Console::TopEmu && console_bytes.is_none()).then(open_boot::image);
        let console_bytes = console_bytes.or(bundled.as_deref());
        let console_rom =
            Image::resolve(profile, Role::Console, name, 0x2_0000, hash, console_bytes)?;
        if console == Console::Open {
            // An explicit replacement must never misclassify a catalogued image.
            let hash = alloc::format!("{:x}", Sha1::digest(&console_rom.bytes));
            if [
                "f8991b0c385f4e5002fa2a7e2f5e61e8c5213356",
                "af643900fea84234e08b616a6d27f03f0a61db96",
                "8377ff6c6527721e2e7f8458314d782925ce4590",
                "4f87982b6e16072e58a5653a3f763c8b4b3bffcc",
                OPEN_BOOT_SHA1,
            ]
            .contains(&hash.as_str())
            {
                return Err(BootError::Pairing {
                    profile,
                    console,
                    expansion,
                });
            }
        }
        let wave = Image::resolve(
            profile,
            Role::Wave,
            "Jerry wave",
            0x1000,
            Some("58117e11fd6478c521fbd3fdbe157f39567552f0"),
            wave_bytes,
        )?;
        let cd_rom = if cd {
            let (name, hash) = match expansion {
                Expansion::Retail => ("retail CD BIOS", "73883e7a6e9b132452436f7ab1aeaeb0776428e5"),
                Expansion::Developer => (
                    "developer CD BIOS",
                    "d61b7b5912118f114ef00cf44966a5ef62e455a5",
                ),
            };
            Some(Image::resolve(
                profile,
                Role::Expansion,
                name,
                0x4_0000,
                Some(hash),
                expansion_bytes,
            )?)
        } else {
            None
        };
        Ok(Self {
            profile,
            console: console_rom,
            wave,
            expansion: cd_rom,
            console_class: console,
            expansion_class: expansion,
            memory_track: None,
            cd_eeprom_seed: None,
        })
    }
}
