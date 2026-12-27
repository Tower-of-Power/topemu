// SPDX-License-Identifier: MPL-2.0
//! Resolve Atari XEGS firmware and cartridge identities before cold launch.

use std::{io, num::NonZeroU64};

use sha1::{Digest, Sha1};
use sha2::Sha256;
use top_content::{
    AtariChoice, AtariResolution, AtariResolveError, XegsCartFact,
    firmware::{Folder, Slot, a8 as firmware, images},
    resolve_atari_cartridge,
};
use top_core::a8::{Boot, PowerOnError, RomImages};
use top_session::a8::{A8Boot, A8FirmwareOrigin, A8Seed, A8Session};

mod desktop;
#[cfg(test)]
mod open_os_tests;
mod symbols;
mod tools;

pub use desktop::{BOOT_HOLD_FIELDS, Setup, Start, boot_desktop};
pub use symbols::Sidecars;

pub use firmware::{FirmwareError, Images, Role};
pub use tools::{FrameDigest, Options, ToolLaunchError, parse_cli, run_fields};

#[derive(Debug)]
pub enum LaunchError {
    Firmware(FirmwareError),
    FirmwareHashMissing {
        role: Role,
        expected: String,
    },
    FirmwareHashMismatch {
        role: Role,
        expected: String,
        actual: String,
    },
    FirmwareRead {
        role: Role,
        cause: io::Error,
    },
    Cartridge(AtariResolveError),
    WrongCartridgeFamily,
    Machine(PowerOnError),
    /// The console refused one of the desktop's power-on reports.
    PowerOnInput(top_host_api::EventError),
}

impl std::fmt::Display for LaunchError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Firmware(error) => std::fmt::Display::fmt(error, out),
            Self::FirmwareHashMissing { role, expected } => {
                write!(out, "missing {role:?} firmware with SHA-1 {expected}")
            }
            Self::FirmwareHashMismatch {
                role,
                expected,
                actual,
            } => {
                write!(
                    out,
                    "{role:?} firmware SHA-1 is {actual}, expected {expected}"
                )
            }
            Self::FirmwareRead { role, cause } => write!(out, "reading {role:?} firmware: {cause}"),
            Self::Cartridge(error) => std::fmt::Display::fmt(error, out),
            Self::WrongCartridgeFamily => out.write_str("cartridge does not belong to Atari XEGS"),
            Self::Machine(PowerOnError::Launch(error)) => std::fmt::Display::fmt(error, out),
            Self::Machine(error) => write!(out, "could not power on the Atari XEGS: {error:?}"),
            Self::PowerOnInput(error) => {
                write!(out, "could not power on the Atari XEGS: {error:?}")
            }
        }
    }
}

impl std::error::Error for LaunchError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Firmware(error) => Some(error),
            Self::FirmwareRead { cause, .. } => Some(cause),
            Self::Cartridge(error) => Some(error),
            Self::Machine(PowerOnError::Launch(error)) => Some(error),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FirmwareHashes<'a> {
    /// SHA-1 of the standalone OS or the combined game/BASIC/OS image.
    pub os: Option<&'a str>,
    pub basic: Option<&'a str>,
    pub game: Option<&'a str>,
}

#[derive(Clone, Copy, Debug)]
pub struct Cartridge<'a> {
    pub image: &'a [u8],
    pub type_id: Option<u32>,
    pub catalog: &'a [XegsCartFact],
}

fn read_firmware(
    folder: &Folder,
    role: Role,
    slots: &[Slot],
    hash: Option<&str>,
) -> Result<Option<Vec<u8>>, LaunchError> {
    let candidate = match hash {
        Some(hash) => {
            let dump = Slot::ALL
                .iter()
                .copied()
                .flat_map(|slot| folder.candidates(slot))
                .find(|dump| dump.sha1.eq_ignore_ascii_case(hash))
                .ok_or_else(|| LaunchError::FirmwareHashMissing {
                    role,
                    expected: hash.into(),
                })?;
            Some(dump)
        }
        None => slots.iter().find_map(|&slot| folder.detected(slot)),
    };
    let Some(dump) = candidate else {
        return Ok(None);
    };
    let (bytes, _) = images::read(&dump.path, dump.size + 1)
        .map_err(|cause| LaunchError::FirmwareRead { role, cause })?;
    let actual = format!("{:x}", Sha1::digest(&bytes));
    let expected = hash.unwrap_or(&dump.sha1);
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(LaunchError::FirmwareHashMismatch {
            role,
            expected: expected.into(),
            actual,
        });
    }
    Ok(Some(bytes))
}

/// Boot using inventory matches by content hash. Automatic OS selection
/// prefers the recognized combined image, which supplies the built-in game
/// and BASIC together with the OS. An unpinned cartridge start can use
/// the bundled OS when neither stock image was found.
///
/// # Errors
/// Returns the role and reason for missing, wrong or unreadable firmware.
pub fn boot_session(
    boot: A8Boot,
    folder: &Folder,
    hashes: FirmwareHashes<'_>,
    cartridge: Option<Cartridge<'_>>,
    instance: NonZeroU64,
) -> Result<A8Session, LaunchError> {
    let os = read_firmware(
        folder,
        Role::Os,
        &[Slot::A8XegsCombined, Slot::A8XegsOs],
        hashes.os,
    )?;
    let combined = os
        .as_ref()
        .is_some_and(|image| image.len() as u64 == Slot::A8XegsCombined.size());
    let basic = if combined && hashes.basic.is_none() {
        None
    } else {
        read_firmware(folder, Role::Basic, &[Slot::A8Basic], hashes.basic)?
    };
    let built_in_game = if combined && hashes.game.is_none() {
        None
    } else {
        read_firmware(folder, Role::BuiltInGame, &[Slot::A8XegsGame], hashes.game)?
    };
    boot_with_firmware(
        boot,
        Images {
            os: os.as_deref(),
            basic: basic.as_deref(),
            built_in_game: built_in_game.as_deref(),
        },
        cartridge,
        instance,
    )
}

/// Verify supplied stock bytes or use the bundled OS for a cartridge.
///
/// # Errors
/// Returns typed firmware, cartridge or machine errors.
pub fn boot_with_firmware(
    boot: A8Boot,
    images: Images<'_>,
    cartridge: Option<Cartridge<'_>>,
    instance: NonZeroU64,
) -> Result<A8Session, LaunchError> {
    let (mapped, origin) = resolve_firmware(boot, images, cartridge.is_some())?;
    boot_resolved(boot, mapped, origin, cartridge, instance)
}

/// Keep the bundled OS out of the verified stock provenance chain.
fn resolve_firmware(
    boot: A8Boot,
    images: Images<'_>,
    cartridge: bool,
) -> Result<(firmware::MappedFirmware<'_>, A8FirmwareOrigin), LaunchError> {
    let choice = match boot.config.boot {
        Boot::BasicOff if cartridge => firmware::Boot::Cartridge,
        Boot::BasicOff => firmware::Boot::Normal,
        Boot::Basic => firmware::Boot::Basic,
        Boot::Game => firmware::Boot::BuiltInGame,
    };
    let mapped = firmware::resolve(firmware::OsProfile::Xegs, choice, images)
        .map_err(LaunchError::Firmware)?;
    let Some(bytes) = images.os else {
        return Ok((mapped, A8FirmwareOrigin::Open));
    };
    let os = Some(Sha256::digest(bytes).into());
    let source = |explicit: Option<&[u8]>, mapped: Option<&[u8]>| {
        explicit
            .map(|bytes| Sha256::digest(bytes).into())
            .or_else(|| mapped.and(os))
    };
    let origin = A8FirmwareOrigin::Stock {
        sources: [
            os,
            source(images.basic, mapped.basic),
            source(images.built_in_game, mapped.built_in_game),
        ],
    };
    Ok((mapped, origin))
}

fn boot_resolved(
    boot: A8Boot,
    mapped: firmware::MappedFirmware<'_>,
    origin: A8FirmwareOrigin,
    cartridge: Option<Cartridge<'_>>,
    instance: NonZeroU64,
) -> Result<A8Session, LaunchError> {
    let cart = cartridge.map(resolve_cartridge).transpose()?;
    boot_identified(boot, mapped, origin, cart.as_ref(), instance)
}

fn boot_identified(
    boot: A8Boot,
    mapped: firmware::MappedFirmware<'_>,
    origin: A8FirmwareOrigin,
    cart: Option<&top_core::cartridge::a8::Resolution<'_>>,
    instance: NonZeroU64,
) -> Result<A8Session, LaunchError> {
    A8Session::boot(
        boot,
        RomImages {
            os: Some(mapped.os.into()),
            basic: mapped.basic.map(Into::into),
            game: mapped.built_in_game.map(Into::into),
        },
        origin,
        cart,
        instance,
    )
    .map_err(LaunchError::Machine)
}

fn resolve_cartridge(
    cart: Cartridge<'_>,
) -> Result<top_core::cartridge::a8::Resolution<'_>, LaunchError> {
    use top_core::cartridge::a5200::{Provenance, Scheme};

    if cart
        .type_id
        .is_some_and(|id| Scheme::from_cart_type(id).is_some())
    {
        return Err(LaunchError::WrongCartridgeFamily);
    }

    let detected = resolve_atari_cartridge(cart.image, AtariChoice::Auto, cart.catalog);
    if matches!(&detected, Ok(AtariResolution::Atari5200(result))
        if matches!(result.provenance, Provenance::Hash | Provenance::Header))
    {
        return Err(LaunchError::WrongCartridgeFamily);
    }
    let resolved = if cart.type_id.is_some() {
        resolve_atari_cartridge(cart.image, AtariChoice::Xegs(cart.type_id), cart.catalog)
    } else {
        detected
    };
    match resolved.map_err(LaunchError::Cartridge)? {
        AtariResolution::Xegs(result) => Ok(result),
        AtariResolution::Atari5200(_) => Err(LaunchError::WrongCartridgeFamily),
    }
}

/// Draw a seed once, before creating the session.
///
/// # Errors
/// Reports failure of the operating system's entropy source.
pub fn fresh_seed() -> io::Result<A8Seed> {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(A8Seed::Host(u64::from_le_bytes(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RuntimeSession;
    use top_core::{
        a8::{BoardProfile, ControllerKind, Model, VideoStandard},
        cartridge::a8::Scheme,
    };
    use top_host_api::{CoreSession, PortSet as _};

    #[test]
    fn firmware_refusals_name_the_missing_pin_role_or_invalid_os() {
        let folder = Folder::default();
        let boot = A8Boot::default();
        let instance = NonZeroU64::MIN;
        assert!(matches!(
            boot_session(boot, &folder, FirmwareHashes::default(), None, instance),
            Err(LaunchError::Firmware(FirmwareError::MissingFirmware {
                role: Role::Os
            }))
        ));
        let expected = "0123456789abcdef0123456789abcdef01234567";
        let hashes = FirmwareHashes {
            game: Some(expected),
            ..FirmwareHashes::default()
        };
        assert!(matches!(
            boot_session(boot, &folder, hashes, None, instance),
            Err(LaunchError::FirmwareHashMissing { role: Role::BuiltInGame, expected: hash })
                if hash == expected
        ));
        for os in [&[0; 7][..], &[0; 0x4000][..]] {
            let error = boot_with_firmware(
                boot,
                Images {
                    os: Some(os),
                    ..Images::default()
                },
                None,
                instance,
            )
            .err()
            .expect("synthetic OS is never stock");
            if os.len() == 7 {
                assert!(matches!(
                    error,
                    LaunchError::Firmware(FirmwareError::WrongFirmwareSize {
                        role: Role::Os,
                        bytes: 7,
                        ..
                    })
                ));
            } else {
                assert!(matches!(
                    error,
                    LaunchError::Firmware(FirmwareError::UnrecognizedFirmware {
                        role: Role::Os,
                        bytes: 0x4000,
                        ..
                    })
                ));
            }
        }
    }

    #[test]
    fn normalized_launch_selects_profile_seed_ports_and_optional_cartridge() {
        let os = [0; 0x4000];
        let game = [0; 0x2000];
        let mapped = firmware::MappedFirmware {
            os: &os,
            basic: None,
            built_in_game: Some(&game),
        };
        let mut boot = A8Boot {
            seed: A8Seed::Host(29),
            ports: [ControllerKind::Joystick, ControllerKind::Paddles],
            ..A8Boot::default()
        };
        boot.config.profile = BoardProfile::new(Model::Xegs, VideoStandard::Pal, None).unwrap();
        boot.config.boot = Boot::Game;
        let payload = vec![0x37; Scheme::Standard8.geometry().bytes];
        for cartridge in [
            None,
            Some(Cartridge {
                image: &payload,
                type_id: Some(Scheme::Standard8.cart_type()),
                catalog: &[],
            }),
        ] {
            let session = boot_resolved(
                boot,
                mapped,
                A8FirmwareOrigin::Test,
                cartridge,
                NonZeroU64::MIN,
            )
            .unwrap();
            let identity = session.boot_identity();
            assert_eq!(identity.seed, A8Seed::Host(29));
            assert_eq!(identity.boot, Boot::Game);
            assert_eq!(identity.video, VideoStandard::Pal);
            assert_eq!(identity.cartridge.is_some(), cartridge.is_some());
            assert_eq!(session.device(0), Some(1));
            assert_eq!(session.device(1), Some(2));
            assert_eq!(
                RuntimeSession::ticks_per_second(&session).get(),
                VideoStandard::Pal.ticks_per_second()
            );
            assert_eq!(session.av_info().max_height, 312);
        }
    }
}
