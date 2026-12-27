// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS firmware, identified by size and SHA-1.
//!
//! The board spec's firmware and boot section supplies the identities,
//! and XEGS combined-image layout.

use std::{error::Error, fmt};

use sha1::{Digest, Sha1};
pub use top_core::a8::OPEN_OS;

use super::{Known, Slot};

pub(super) const XL_OS_LEN: usize = 0x4000;
pub(super) const BASIC_LEN: usize = 0x2000;
pub(super) const GAME_LEN: usize = 0x2000;
pub(super) const COMBINED_LEN: usize = GAME_LEN + BASIC_LEN + XL_OS_LEN;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OsProfile {
    Xegs,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Boot {
    Normal,
    /// External cartridge with BASIC off. Only this start has an OS fallback.
    Cartridge,
    Basic,
    BuiltInGame,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    Os,
    Basic,
    BuiltInGame,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ImageKind {
    Xegs4,
    Combined,
    Basic,
    Game,
}

impl ImageKind {
    const fn slot(self) -> Slot {
        match self {
            Self::Xegs4 => Slot::A8XegsOs,
            Self::Combined => Slot::A8XegsCombined,
            Self::Basic => Slot::A8Basic,
            Self::Game => Slot::A8XegsGame,
        }
    }

    const fn fits(self, role: Role) -> bool {
        matches!(
            (self, role),
            (Self::Xegs4 | Self::Combined, Role::Os)
                | (Self::Basic, Role::Basic)
                | (Self::Game, Role::BuiltInGame)
        )
    }
}

const fn stock(kind: ImageKind, sha1: &'static str, revision: &'static str) -> (ImageKind, Known) {
    (
        kind,
        Known {
            slot: kind.slot(),
            sha1,
            revision,
            cd: None,
        },
    )
}

const STOCK: [(ImageKind, Known); 6] = [
    stock(
        ImageKind::Xegs4,
        "decde89fbae90adb591ad2fc553d35f49030c129",
        "XEGS OS rev. 4",
    ),
    stock(
        ImageKind::Combined,
        "0e0625ab2473f8431640df3ac8af61925760b9b9",
        "XEGS combined",
    ),
    stock(
        ImageKind::Game,
        "a107db7f16a1129cf9d933c9cf4f013b068c9e82",
        "XEGS built-in game",
    ),
    stock(
        ImageKind::Basic,
        "70cdf57469a208528f78a14275837352e90e20f1",
        "BASIC A",
    ),
    stock(
        ImageKind::Basic,
        "7ad88dd99ff4a6ee66f6d162074db6f8bef7a9b6",
        "BASIC B",
    ),
    stock(
        ImageKind::Basic,
        "3693c9cb9bf3b41bae1150f7a8264992468fc8c0",
        "BASIC C",
    ),
];

fn stock_image(size: u64, sha1: &str) -> Option<(ImageKind, Known)> {
    STOCK
        .into_iter()
        .find(|(_, image)| image.slot.size() == size && image.sha1 == sha1)
}

pub(super) fn identify(size: u64, sha1: &str) -> Option<Known> {
    stock_image(size, sha1).map(|(_, image)| image)
}

/// Supplied firmware. An XEGS combined image can be supplied in the OS slot.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Images<'a> {
    pub os: Option<&'a [u8]>,
    pub basic: Option<&'a [u8]>,
    pub built_in_game: Option<&'a [u8]>,
}

/// Resolved ROM slices in their mapped form, independent of the source envelope.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MappedFirmware<'a> {
    pub os: &'a [u8],
    pub basic: Option<&'a [u8]>,
    pub built_in_game: Option<&'a [u8]>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirmwareError {
    MissingFirmware {
        role: Role,
    },
    WrongFirmwareSize {
        role: Role,
        profile: OsProfile,
        bytes: usize,
    },
    UnrecognizedFirmware {
        role: Role,
        profile: OsProfile,
        sha1: String,
        bytes: usize,
    },
    IncompatibleFirmware {
        role: Role,
        profile: OsProfile,
        sha1: String,
        bytes: usize,
    },
}

impl fmt::Display for FirmwareError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingFirmware { role } => write!(out, "Missing Atari XEGS {role:?} firmware."),
            Self::WrongFirmwareSize { role, bytes, .. } => {
                write!(
                    out,
                    "Wrong size for Atari XEGS {role:?} firmware: {bytes} bytes."
                )
            }
            Self::UnrecognizedFirmware {
                role, sha1, bytes, ..
            } => {
                write!(
                    out,
                    "Unrecognized Atari XEGS {role:?} firmware ({bytes} bytes, SHA-1 {sha1})."
                )
            }
            Self::IncompatibleFirmware {
                role, sha1, bytes, ..
            } => {
                write!(
                    out,
                    "Firmware is incompatible with Atari XEGS {role:?} ({bytes} bytes, SHA-1 {sha1})."
                )
            }
        }
    }
}

impl Error for FirmwareError {}

fn verify(profile: OsProfile, role: Role, bytes: &[u8]) -> Result<ImageKind, FirmwareError> {
    let len = bytes.len();
    let size_ok = match (role, profile) {
        (Role::Os, OsProfile::Xegs) => matches!(len, XL_OS_LEN | COMBINED_LEN),
        (Role::Basic, _) => len == BASIC_LEN,
        (Role::BuiltInGame, _) => len == GAME_LEN,
    };
    if !size_ok {
        return Err(FirmwareError::WrongFirmwareSize {
            role,
            profile,
            bytes: len,
        });
    }
    let sha1 = format!("{:x}", Sha1::digest(bytes));
    let Some((kind, _)) = stock_image(len as u64, &sha1) else {
        return Err(FirmwareError::UnrecognizedFirmware {
            role,
            profile,
            sha1,
            bytes: len,
        });
    };
    if !kind.fits(role) {
        return Err(FirmwareError::IncompatibleFirmware {
            role,
            profile,
            sha1,
            bytes: len,
        });
    }
    Ok(kind)
}

fn mapped(kind: ImageKind, os: &[u8]) -> MappedFirmware<'_> {
    if kind == ImageKind::Combined {
        // verify() has already matched the combined image's length and hash.
        let (game, rest) = os.split_at(GAME_LEN);
        let (basic, os) = rest.split_at(BASIC_LEN);
        MappedFirmware {
            os,
            basic: Some(basic),
            built_in_game: Some(game),
        }
    } else {
        MappedFirmware {
            os,
            basic: None,
            built_in_game: None,
        }
    }
}

/// Verify and resolve the images needed for the selected boot path.
/// Explicitly supplied BASIC or game slices take precedence over combined slices.
/// An empty OS slot can use the bundled cartridge OS. Any supplied OS must
/// pass stock verification, even when booting a cartridge.
///
/// # Errors
/// Returns a typed firmware refusal for an absent required role, wrong size,
/// unknown SHA-1 or stock image incompatible with the selected role and profile.
pub fn resolve(
    profile: OsProfile,
    boot: Boot,
    images: Images<'_>,
) -> Result<MappedFirmware<'_>, FirmwareError> {
    let mut result = match images.os {
        Some(os) => mapped(verify(profile, Role::Os, os)?, os),
        None if boot == Boot::Cartridge => MappedFirmware {
            os: &OPEN_OS,
            basic: None,
            built_in_game: None,
        },
        None => return Err(FirmwareError::MissingFirmware { role: Role::Os }),
    };
    if let Some(basic) = images.basic {
        verify(profile, Role::Basic, basic)?;
        result.basic = Some(basic);
    }
    if let Some(game) = images.built_in_game {
        verify(profile, Role::BuiltInGame, game)?;
        result.built_in_game = Some(game);
    }
    match boot {
        Boot::Basic if result.basic.is_none() => {
            Err(FirmwareError::MissingFirmware { role: Role::Basic })
        }
        Boot::BuiltInGame if result.built_in_game.is_none() => {
            Err(FirmwareError::MissingFirmware {
                role: Role::BuiltInGame,
            })
        }
        _ => Ok(result),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_identities_require_the_exact_size_and_role() {
        for (kind, image) in STOCK {
            let size = image.slot.size();
            assert_eq!(identify(size, image.sha1).unwrap().slot, image.slot);
            assert!(identify(size - 1, image.sha1).is_none());
            assert!(identify(size + 1, image.sha1).is_none());
            assert_eq!(
                kind.fits(Role::Os),
                matches!(kind, ImageKind::Xegs4 | ImageKind::Combined)
            );
        }
    }

    #[test]
    fn combined_image_maps_game_basic_then_os() {
        let mut bytes = vec![0; COMBINED_LEN];
        bytes[..GAME_LEN].fill(1);
        bytes[GAME_LEN..GAME_LEN + BASIC_LEN].fill(2);
        bytes[GAME_LEN + BASIC_LEN..].fill(3);
        let firmware = mapped(ImageKind::Combined, &bytes);
        assert_eq!(firmware.built_in_game, Some(&bytes[..GAME_LEN]));
        assert_eq!(firmware.basic, Some(&bytes[GAME_LEN..GAME_LEN + BASIC_LEN]));
        assert_eq!(firmware.os, &bytes[GAME_LEN + BASIC_LEN..]);
    }

    #[test]
    fn missing_wrong_size_and_unrecognized_os_are_distinct() {
        let resolve_os = |os| {
            resolve(
                OsProfile::Xegs,
                Boot::Normal,
                Images {
                    os,
                    ..Images::default()
                },
            )
        };
        let unknown = [0; XL_OS_LEN];
        assert_eq!(
            resolve_os(None),
            Err(FirmwareError::MissingFirmware { role: Role::Os })
        );
        assert!(matches!(
            resolve_os(Some(&unknown[..1])),
            Err(FirmwareError::WrongFirmwareSize {
                role: Role::Os,
                bytes: 1,
                ..
            })
        ));
        assert!(matches!(
            resolve_os(Some(&unknown)),
            Err(FirmwareError::UnrecognizedFirmware {
                role: Role::Os,
                bytes: XL_OS_LEN,
                ..
            })
        ));
    }
}
