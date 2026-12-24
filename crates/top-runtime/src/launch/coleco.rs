// SPDX-License-Identifier: MPL-2.0
//! `ColecoVision` host cartridge launch: board choice, firmware image and the
//! controllers in the two connectors.
//!
//! The console starts nothing without its 8 KiB ROM, so there is no
//! replacement to fall back to. The 60 Hz console is the only one offered:
//! the European one waits for its firmware row (#3530).

use std::{
    fmt, io,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::Arc,
};

use top_content::firmware::{Folder, Slot};
pub use top_core::coleco::{BoardKind, Cartridge, CartridgeError};
use top_core::coleco::{
    Config, ControllerBay, DrivingModule, HandController, PortDevice, Roller, SuperAction,
};
use top_host_api::{EnhancementClass, OptionCategory, OptionDef, OptionValue};
use top_session::{
    ColecoSession,
    coleco::{
        COLECO_DRIVING, COLECO_HAND, COLECO_NONE, COLECO_ROLLER, COLECO_SUPER_ACTION, ColecoBoot,
    },
};

/// What is plugged into each controller connector.
pub const PORT_KEYS: [&str; 2] = ["coleco.port1", "coleco.port2"];

/// Setting value, English label and device id. The Roller Controller fills
/// both connectors, so only the first row offers it.
const DEVICES: [(&str, &str, u32); 5] = [
    ("hand", "Hand Controller", COLECO_HAND),
    (
        "super-action",
        "Super Action Controller",
        COLECO_SUPER_ACTION,
    ),
    ("driving", "Expansion Module #2", COLECO_DRIVING),
    ("roller", "Roller Controller", COLECO_ROLLER),
    ("none", "Nothing connected", COLECO_NONE),
];

/// The device ids two setting values ask for.
#[must_use]
pub fn devices(values: [Option<&str>; 2]) -> [u32; 2] {
    let device = |value: Option<&str>| {
        DEVICES
            .iter()
            .find(|&&(key, ..)| Some(key) == value)
            .map_or(COLECO_HAND, |&(_, _, id)| id)
    };
    match values.map(device) {
        [COLECO_ROLLER, _] => [COLECO_ROLLER; 2],
        [one, COLECO_ROLLER] => [one, COLECO_HAND],
        separate => separate,
    }
}

fn bay(devices: [u32; 2]) -> ControllerBay {
    if devices[0] == COLECO_ROLLER {
        return ControllerBay::Roller(Roller::RELEASED);
    }
    ControllerBay::Separate(devices.map(|device| match device {
        COLECO_HAND => PortDevice::Hand(HandController::RELEASED),
        COLECO_SUPER_ACTION => PortDevice::SuperAction(SuperAction::RELEASED),
        COLECO_DRIVING => PortDevice::Driving(DrivingModule::RELEASED),
        _ => PortDevice::Empty,
    }))
}

/// Why the console's ROM is not ready.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirmwareError {
    Missing,
    /// The file has the wrong size, is another image or cannot be read.
    Unusable(String),
}

impl fmt::Display for FirmwareError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => out.write_str("ColecoVision BIOS missing"),
            Self::Unusable(detail) => write!(out, "ColecoVision BIOS: {detail}"),
        }
    }
}

impl std::error::Error for FirmwareError {}

/// The console's ROM and the file it came from.
#[derive(Clone, Debug)]
pub struct SelectedFirmware {
    pub bytes: Arc<[u8]>,
    pub path: PathBuf,
}

/// Read the chosen image, or the one found in the BIOS folder.
///
/// # Errors
/// Reports a missing image and one that is not the console's ROM.
pub fn firmware(
    explicit: Option<&Path>,
    bios_dir: &Path,
) -> Result<SelectedFirmware, FirmwareError> {
    let unusable = |error: io::Error| FirmwareError::Unusable(error.to_string());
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
        .resolve(Slot::ColecoBios, explicit, None)
        .ok_or(FirmwareError::Missing)?;
    match Slot::ColecoBios.read(&path) {
        Ok(bytes) => Ok(SelectedFirmware {
            bytes: bytes.into(),
            path,
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Err(FirmwareError::Missing),
        Err(error) => Err(unusable(error)),
    }
}

/// Mount an image on the board its size and header ask for.
///
/// # Errors
/// Refuses an image that fits no known board.
pub fn cartridge(image: &[u8]) -> Result<Cartridge, CartridgeError> {
    Cartridge::from_image(image.into(), None)
}

/// Power the console on.
///
/// # Errors
/// Reports an image that fits no board, and a refused firmware image.
pub fn boot_session(
    image: &[u8],
    firmware: Arc<[u8]>,
    devices: [u32; 2],
    instance: NonZeroU64,
) -> io::Result<ColecoSession> {
    let cartridge = cartridge(image).map_err(io::Error::other)?;
    ColecoSession::boot(
        ColecoBoot {
            config: Config {
                controllers: bay(devices),
                ..Config::default()
            },
            firmware: Some(firmware),
            cartridge,
        },
        instance,
    )
    .map_err(|error| io::Error::other(format!("ColecoVision launch: {error:?}")))
}

/// The rows of the settings page: what is in the two connectors. They apply
/// while the game runs.
#[must_use]
pub fn option_schema() -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let categories = [("controls", "Controls"), ("video", "Video")]
        .map(|(key, label)| OptionCategory {
            key: key.into(),
            label: label.into(),
            description: String::new(),
        })
        .into();
    let rows = PORT_KEYS
        .into_iter()
        .zip(["Port 1 controller", "Port 2 controller"])
        .enumerate()
        .map(|(port, (key, label))| OptionDef {
            key: key.into(),
            label: label.into(),
            description: "What is plugged into this port of the console.".into(),
            category: Some("controls".into()),
            values: DEVICES
                .iter()
                .filter(|&&(_, _, id)| port == 0 || id != COLECO_ROLLER)
                .map(|&(key, label, _)| OptionValue {
                    key: key.into(),
                    label: label.into(),
                })
                .collect(),
            default: "hand".into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::Configuration),
        })
        .collect();
    (categories, rows)
}

/// The second row is hidden while the Roller Controller fills both ports.
#[must_use]
pub fn visible_when(key: &str) -> Option<(&'static str, &'static str)> {
    (key == PORT_KEYS[1]).then_some((PORT_KEYS[0], "hand|super-action|driving|none"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_roller_controller_fills_both_ports() {
        assert_eq!(devices([None, None]), [COLECO_HAND; 2]);
        assert_eq!(devices([Some("roller"), Some("none")]), [COLECO_ROLLER; 2]);
        // A value the second row does not offer.
        assert_eq!(
            devices([Some("driving"), Some("roller")]),
            [COLECO_DRIVING, COLECO_HAND]
        );
        assert!(matches!(bay([COLECO_ROLLER; 2]), ControllerBay::Roller(_)));
    }

    #[test]
    fn every_offered_choice_shows_or_hides_the_second_port() {
        let (_, rows) = option_schema();
        let (parent, values) = visible_when(PORT_KEYS[1]).unwrap();
        let parent = rows.iter().find(|row| row.key == parent).unwrap();
        for value in &parent.values {
            assert_eq!(
                values.split('|').any(|shown| shown == value.key),
                value.key != "roller"
            );
        }
        assert!(rows[1].values.iter().all(|value| value.key != "roller"));
    }

    #[test]
    fn a_missing_and_a_wrong_image_are_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            firmware(None, dir.path()).unwrap_err(),
            FirmwareError::Missing
        );
        assert_eq!(
            firmware(None, &dir.path().join("absent")).unwrap_err(),
            FirmwareError::Missing
        );
        let path = dir.path().join("monitor");
        std::fs::write(&path, vec![0; 0x2000]).unwrap();
        assert!(matches!(
            firmware(Some(&path), dir.path()),
            Err(FirmwareError::Unusable(_))
        ));
    }

    #[test]
    fn the_chosen_controllers_are_in_the_ports_at_power_on() {
        use top_host_api::PortSet;
        for want in [
            [COLECO_SUPER_ACTION, COLECO_NONE],
            [COLECO_DRIVING, COLECO_HAND],
            [COLECO_ROLLER; 2],
        ] {
            let session = boot_session(
                &[0xaa, 0x55, 0, 0],
                vec![0; 0x2000].into(),
                want,
                NonZeroU64::MIN,
            )
            .unwrap();
            assert_eq!([0, 1].map(|port| session.device(port)), want.map(Some));
        }
    }
}
