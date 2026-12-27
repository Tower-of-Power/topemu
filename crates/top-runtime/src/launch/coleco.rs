// SPDX-License-Identifier: MPL-2.0
//! `ColecoVision` host cartridge launch: board choice and firmware image.
//!
//! The console starts nothing without its 8 KiB ROM, so there is no
//! replacement to fall back to. Keep the chosen profile with its verified
//! image from staging through power-on.
//!
//! The controller bay, expansion and cartridge overrides apply at power-on.
//! The program header identifies a 64 KiB Activision board but does not
//! identify an EEPROM or require a Super Game Module (U-4006, plan D6).

use std::{
    fmt, io,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::Arc,
};

use sha2::{Digest, Sha256};
use top_content::firmware::{Folder, Slot};
use top_core::coleco::{BoardChoice, Config, ControllerBay, EepromPart, Expansion, Model, Roller};
pub use top_core::coleco::{BoardKind, BoardProfile, Cartridge, CartridgeError, VideoStandard};
use top_session::{
    ColecoSession,
    coleco::{COLECO_HAND, COLECO_ROLLER, ColecoBoot, EEPROM_SAVE},
};

use crate::{
    family::COLECO_SAVES,
    save_media::{Attached, FileSize, SaveFolder, SaveStore},
    save_names::{Holder, save_files},
};

pub const VIDEO_KEY: &str = "coleco.video";

pub const MODULE_KEY: &str = "coleco.sgm";
pub const CONTROLLERS_KEY: &str = "coleco.controllers";
pub const BOARD_KEY: &str = "coleco.board";

/// Optional hardware selected for this launch. The default is a stock console.
#[derive(Clone, Copy, Default)]
pub struct Hardware {
    expansion: Expansion,
    controllers: ControllerBay,
    board: Option<BoardChoice>,
}

impl Hardware {
    #[must_use]
    pub fn from_options<'a>(value: impl Fn(&str) -> Option<&'a str>) -> Self {
        let activision = |eeprom| {
            Some(BoardChoice {
                kind: BoardKind::Activision,
                eeprom,
            })
        };
        Self {
            expansion: match value(MODULE_KEY) {
                Some("on") => Expansion::SuperGameModule,
                _ => Expansion::None,
            },
            controllers: match value(CONTROLLERS_KEY) {
                Some("roller") => ControllerBay::Roller(Roller::RELEASED),
                _ => ControllerBay::default(),
            },
            board: match value(BOARD_KEY) {
                Some("activision") => activision(None),
                Some("24c02") => activision(Some(EepromPart::C24c02)),
                Some("24c08") => activision(Some(EepromPart::C24c08)),
                Some("24c16") => activision(Some(EepromPart::C24c16)),
                Some("24c256") => activision(Some(EepromPart::C24c256)),
                _ => None,
            },
        }
    }

    /// The two declared device IDs for a controls page before power-on.
    #[must_use]
    pub const fn ports(self) -> [u32; 2] {
        match self.controllers {
            ControllerBay::Roller(_) => [COLECO_ROLLER; 2],
            ControllerBay::Separate(_) => [COLECO_HAND; 2],
        }
    }

    /// # Errors
    /// A named board still has to fit the image.
    pub fn cartridge(self, image: &[u8]) -> Result<Cartridge, CartridgeError> {
        Cartridge::from_image(image.into(), self.board)
    }
}

/// Existing settings without a selection keep the original 60 Hz board.
#[must_use]
pub fn profile(value: Option<&str>) -> BoardProfile {
    let video = match value {
        Some("pal") => VideoStandard::Pal,
        _ => VideoStandard::Ntsc,
    };
    BoardProfile::new(Model::ColecoVision, video)
}

/// Why the console's ROM is not ready.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirmwareError {
    Missing(Slot),
    /// The file has the wrong size, is another image or cannot be read.
    Unusable(Slot, String),
}

impl FirmwareError {
    #[must_use]
    pub const fn slot(&self) -> Slot {
        match self {
            Self::Missing(slot) | Self::Unusable(slot, _) => *slot,
        }
    }
}

impl fmt::Display for FirmwareError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(slot) => write!(out, "ColecoVision BIOS missing ({})", slot.key()),
            Self::Unusable(slot, detail) => {
                write!(out, "ColecoVision BIOS ({}): {detail}", slot.key())
            }
        }
    }
}

impl std::error::Error for FirmwareError {}

/// A ROM verified for one console. Only the resolver can pair the two.
#[derive(Clone, Debug)]
pub struct SelectedFirmware {
    profile: BoardProfile,
    bytes: Arc<[u8]>,
    pub path: PathBuf,
}

/// Read the chosen image, or the one found in the BIOS folder.
///
/// # Errors
/// Reports a missing image and one that is not the console's ROM.
pub fn firmware(
    profile: BoardProfile,
    explicit: Option<&Path>,
    bios_dir: &Path,
) -> Result<SelectedFirmware, FirmwareError> {
    let slot = Slot::for_coleco(profile.video());
    let unusable = |error: io::Error| FirmwareError::Unusable(slot, error.to_string());
    let folder = if explicit.is_some() {
        Folder::default()
    } else {
        match Folder::scan(bios_dir) {
            Ok(folder) => folder,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Folder::default(),
            Err(error) => return Err(unusable(error)),
        }
    };
    let path = folder
        .resolve(slot, explicit, None)
        .ok_or(FirmwareError::Missing(slot))?;
    match slot.read(&path) {
        Ok(bytes) => Ok(SelectedFirmware {
            profile,
            bytes: bytes.into(),
            path,
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Err(FirmwareError::Missing(slot)),
        Err(error) => Err(unusable(error)),
    }
}

/// Mount an image on the board its size and header ask for.
///
/// # Errors
/// Refuses an image that fits no known board.
pub fn cartridge(image: &[u8]) -> Result<Cartridge, CartridgeError> {
    Hardware::default().cartridge(image)
}

/// Power the console on.
///
/// # Errors
/// Reports an image that fits no board, and a refused firmware image.
pub fn boot_session(
    image: &[u8],
    firmware: &SelectedFirmware,
    instance: NonZeroU64,
) -> io::Result<ColecoSession> {
    Ok(open(image, firmware, Hardware::default(), None, instance)?.session)
}

/// The running console and any locked save file, until the driver takes it.
pub struct Console {
    pub session: ColecoSession,
    pub(crate) files: Option<SaveStore>,
}

/// Start a selected board. Only a fitted EEPROM can acquire a save file.
///
/// # Errors
/// Refuses a bad board, unreadable or mismatched save, or unusable firmware.
pub fn open(
    image: &[u8],
    firmware: &SelectedFirmware,
    hardware: Hardware,
    saves: Option<SaveFolder>,
    instance: NonZeroU64,
) -> io::Result<Console> {
    let cartridge = hardware.cartridge(image).map_err(io::Error::other)?;
    let (files, found) = if let Some((folder, part)) = saves.zip(cartridge.eeprom()) {
        let mut store = SaveStore::open(folder)?;
        let holder = Holder::Content(Sha256::digest(image).into());
        let names = save_files("coleco", COLECO_SAVES, EEPROM_SAVE.decl.into(), holder)
            .map_err(|error| io::Error::other(format!("Save file name: {error:?}")))?;
        let found = store.attach(
            EEPROM_SAVE,
            &names,
            FileSize::Exactly(part.capacity() as u64),
        )?;
        (Some(store), found)
    } else {
        (None, Attached::default())
    };
    let mut session = ColecoSession::boot_with_save(
        ColecoBoot {
            config: Config {
                profile: firmware.profile,
                expansion: hardware.expansion,
                controllers: hardware.controllers,
                ..Config::default()
            },
            firmware: Some(Arc::clone(&firmware.bytes)),
            cartridge,
        },
        instance,
        found.memory.as_deref(),
    )
    .map_err(|error| io::Error::other(format!("ColecoVision launch: {error:?}")))?;
    if let Some(reason) = found.detached {
        session.saves().detach(EEPROM_SAVE, reason);
    }
    Ok(Console { session, files })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activision_header_selects_the_board_but_only_an_override_fits_memory() {
        let mut image = vec![0; 65536];
        assert!(cartridge(&image).is_err());
        for (setting, capacity) in [
            ("activision", None),
            ("24c02", Some(256)),
            ("24c08", Some(1024)),
            ("24c16", Some(2048)),
            ("24c256", Some(32768)),
        ] {
            let setup = Hardware::from_options(|key| (key == BOARD_KEY).then_some(setting));
            let board = setup.cartridge(&image).unwrap();
            assert_eq!(board.kind(), Some(BoardKind::Activision));
            assert_eq!(board.eeprom().map(EepromPart::capacity), capacity);
            assert!(setup.cartridge(&image[..32768]).is_err());
        }
        image[..2].copy_from_slice(&[0x55, 0xaa]);
        let board = cartridge(&image).unwrap();
        assert_eq!(board.kind(), Some(BoardKind::Activision));
        assert_eq!(board.eeprom(), None);
    }

    #[test]
    fn selected_profile_reaches_the_session_with_262_or_313_lines() {
        let mut image = vec![0; 0x2000];
        image[..2].copy_from_slice(&[0xaa, 0x55]);
        for (setting, video, lines) in [
            (None, VideoStandard::Ntsc, 262),
            (Some("ntsc"), VideoStandard::Ntsc, 262),
            (Some("pal"), VideoStandard::Pal, 313),
        ] {
            let selected = SelectedFirmware {
                profile: profile(setting),
                bytes: vec![0; 0x2000].into(),
                path: "synthetic".into(),
            };
            let session = boot_session(&image, &selected, NonZeroU64::MIN).unwrap();
            assert_eq!(session.profile().video(), video);
            assert_eq!(session.profile().video().lines_per_field(), lines);
        }
    }

    #[test]
    fn a_missing_and_a_wrong_image_are_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("monitor");
        std::fs::write(&path, vec![0; 0x2000]).unwrap();
        for (board, slot) in [
            (profile(None), Slot::ColecoBios),
            (profile(Some("pal")), Slot::ColecoPalBios),
        ] {
            for folder in [dir.path().to_owned(), dir.path().join("absent")] {
                assert_eq!(
                    firmware(board, None, &folder).unwrap_err(),
                    FirmwareError::Missing(slot)
                );
            }
            assert!(matches!(
                firmware(board, Some(&path), dir.path()),
                Err(FirmwareError::Unusable(expected, _)) if expected == slot
            ));
        }
    }
}

#[cfg(test)]
mod guest_tests;
