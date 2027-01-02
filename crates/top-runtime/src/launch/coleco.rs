// SPDX-License-Identifier: MPL-2.0
//! `ColecoVision` host cartridge launch: board choice and firmware image.
//!
//! The console starts nothing without its 8 KiB ROM, so there is no
//! replacement to fall back to. Keep the chosen profile with its verified
//! image from staging through power-on.
//!
//! Resolve the cartridge and required equipment before opening saves.
//! Explicit launch settings win, including "off" and "hands". Without
//! evidence the console has two hands, no module and no EEPROM (U-4006).

use std::{
    fmt, io,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
};

use sha2::{Digest, Sha256};
use top_content::{
    facts::{COLECO_REVIEWED, Catalogue, ColecoController, Table},
    firmware::{Folder, Slot},
};
use top_core::coleco::{
    BoardChoice, Config, ControllerBay, DrivingModule, EepromPart, Expansion, HandController,
    Model, PortDevice, Roller, SuperAction,
};
pub use top_core::coleco::{BoardKind, BoardProfile, Cartridge, CartridgeError, VideoStandard};
use top_session::{
    ColecoSession,
    coleco::{
        COLECO_DRIVING, COLECO_HAND, COLECO_ROLLER, COLECO_SUPER_ACTION, ColecoBoot, EEPROM_SAVE,
    },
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

static CATALOGUE: LazyLock<Catalogue> = LazyLock::new(|| Catalogue {
    reviewed: Table::load(COLECO_REVIEWED.as_bytes()).expect("reviewed ColecoVision catalogue"),
    ..Catalogue::default()
});

/// Explicit choices only. Missing settings allow automatic selection.
#[derive(Clone, Copy, Default)]
pub struct Hardware {
    sgm: Option<bool>,
    controller: Option<ColecoController>,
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
            sgm: match value(MODULE_KEY) {
                Some("on") => Some(true),
                Some("off") => Some(false),
                _ => None,
            },
            controller: match value(CONTROLLERS_KEY) {
                Some("hands") => Some(ColecoController::Hands),
                Some("roller") => Some(ColecoController::Roller),
                Some("super-action") => Some(ColecoController::SuperAction),
                Some("steering") => Some(ColecoController::Steering),
                _ => None,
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

    /// Controls page before an image is available.
    #[must_use]
    pub const fn ports(self) -> [u32; 2] {
        match self.controller {
            Some(controller) => ports(controller),
            None => [COLECO_HAND; 2],
        }
    }

    /// # Errors
    /// A named board still has to fit the image.
    pub fn cartridge(self, image: &[u8]) -> Result<Cartridge, CartridgeError> {
        Ok(self.resolve(image, &CATALOGUE)?.cartridge)
    }

    /// Stage a launch with the host's reviewed and user tables.
    ///
    /// # Errors
    /// Refuses an image that does not fit the selected board.
    pub fn resolve(self, image: &[u8], catalogue: &Catalogue) -> Result<Resolved, CartridgeError> {
        let facts = catalogue.coleco(image);
        let board = self.board.or_else(|| facts.board_choice());
        Ok(Resolved {
            cartridge: Cartridge::from_image(image.into(), board)?,
            sgm: self
                .sgm
                .unwrap_or_else(|| facts.sgm.is_some_and(|f| f.value)),
            controller: self
                .controller
                .or(facts.controller.map(|f| f.value))
                .unwrap_or_default(),
        })
    }
}

/// A validated cartridge and the equipment to use with it. No table or
/// evidence is carried into the session.
pub struct Resolved {
    cartridge: Cartridge,
    sgm: bool,
    controller: ColecoController,
}

const fn ports(controller: ColecoController) -> [u32; 2] {
    match controller {
        ColecoController::Hands => [COLECO_HAND; 2],
        ColecoController::Roller => [COLECO_ROLLER; 2],
        ColecoController::SuperAction => [COLECO_SUPER_ACTION; 2],
        ColecoController::Steering => [COLECO_DRIVING, COLECO_HAND],
    }
}

fn controllers(controller: ColecoController) -> ControllerBay {
    match controller {
        ColecoController::Hands => ControllerBay::default(),
        ColecoController::Roller => ControllerBay::Roller(Roller::RELEASED),
        ColecoController::SuperAction => {
            ControllerBay::Separate([PortDevice::SuperAction(SuperAction::RELEASED); 2])
        }
        ColecoController::Steering => ControllerBay::Separate([
            PortDevice::Driving(DrivingModule::RELEASED),
            PortDevice::Hand(HandController::RELEASED),
        ]),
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
        match Folder::scan_for(bios_dir, &[slot]) {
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

/// Mount an image using the reviewed catalogue and board fallback.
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

/// Explicitly select Expansion Module #1 for this power cycle. Resolve
/// the image in the adapter's socket, without applying Coleco cartridge
/// heuristics, SGM settings or EEPROM saves. Use the Atari 2600 mixed
/// input layout for the module's panel and two jacks.
///
/// # Errors
/// Refuses non-cartridge media, an invalid mapper or an unsupported unit.
pub fn open_em1(
    image: &[u8],
    firmware: &SelectedFirmware,
    extension: Option<&str>,
    scheme: Option<top_content::a2600::Scheme>,
    instance: NonZeroU64,
) -> io::Result<top_session::coleco::Em1Session> {
    let resolved =
        top_content::a2600::classify(image, extension, scheme).map_err(io::Error::other)?;
    resolved.scheme.validate(image).map_err(io::Error::other)?;
    let facts = resolved.catalogue.map(|row| top_session::A2600Facts {
        console: row.console,
        display: row.display,
        window: row.visible_window,
        ports: row.ports,
        player_one_second: row.player_one_second,
    });
    let mut settings = top_session::a2600_settings(resolved.scheme, facts, &|key| {
        (key == top_session::A2600_STANDARD_KEY).then_some(match firmware.profile.video() {
            VideoStandard::Ntsc => "ntsc",
            VideoStandard::Pal => "pal",
        })
    });
    settings.config.eeprom_slot = false;
    top_session::coleco::Em1Session::boot(
        Config {
            profile: firmware.profile,
            expansion: Expansion::Module1,
            controllers: ControllerBay::Separate([PortDevice::Empty; 2]),
            ..Config::default()
        },
        Some(Arc::clone(&firmware.bytes)),
        settings,
        image.into(),
        instance,
    )
    .map_err(io::Error::other)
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
    hardware
        .resolve(image, &CATALOGUE)
        .map_err(io::Error::other)?
        .open(firmware, saves, instance)
}

impl Resolved {
    /// Controller IDs for this image, before power-on.
    #[must_use]
    pub const fn ports(&self) -> [u32; 2] {
        ports(self.controller)
    }

    /// The mounted board, including its save geometry.
    #[must_use]
    pub const fn cartridge(&self) -> &Cartridge {
        &self.cartridge
    }

    /// Start with the same equipment used for staging.
    ///
    /// # Errors
    /// Refuses a mismatched save, unreadable file or unusable firmware.
    pub fn open(
        self,
        firmware: &SelectedFirmware,
        saves: Option<SaveFolder>,
        instance: NonZeroU64,
    ) -> io::Result<Console> {
        let cartridge = self.cartridge;
        let (files, found) = if let Some((folder, part)) = saves.zip(cartridge.eeprom()) {
            let mut store = SaveStore::open(folder)?;
            let image = cartridge
                .rom()
                .ok_or_else(|| io::Error::other(CartridgeError::Empty))?;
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
                    expansion: if self.sgm {
                        Expansion::SuperGameModule
                    } else {
                        Expansion::None
                    },
                    controllers: controllers(self.controller),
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
mod em1_tests;
#[cfg(test)]
mod guest_tests;
