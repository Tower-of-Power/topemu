// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 content, firmware and confirmed saves preflight for headless hosts.

use std::{
    io,
    path::{Path, PathBuf},
};
use top_content::firmware::{Folder, Slot};
use top_core::{
    a7800::{
        A7800TimingProfile, BiosRole, HscMedia, PowerOnError, SaveMedia, cartridge_battery_key,
    },
    cartridge::a7800::{Controller, Expansion, Region, resolve_with_expansion},
};
use top_session::{
    A7800Session,
    a7800::{
        LaunchError, PowerOn, battery_filename, debug::symbols::A7800Symbols, eeprom_filename,
        hsc_filename,
    },
};

pub use top_core::cartridge::a7800::BoardChoice;

use crate::{
    Clock, FrameReceiver, Runtime, RuntimeOptions,
    driver::{AuxiliarySave, SavePath},
};

#[must_use]
pub const fn firmware_slot(region: Region) -> Slot {
    match region {
        Region::Ntsc => Slot::A7800NtscBios,
        Region::Pal => Slot::A7800PalBios,
    }
}

/// # Errors
/// Returns typed missing or ambiguous BIOS errors, or a firmware I/O error.
pub fn resolve_bios(
    region: Region,
    explicit: Option<&Path>,
    folder: Option<&Path>,
) -> io::Result<Vec<u8>> {
    let slot = firmware_slot(region);
    let role = match region {
        Region::Ntsc => BiosRole::Ntsc,
        Region::Pal => BiosRole::Pal,
    };
    resolve_firmware(
        slot,
        explicit,
        folder,
        PowerOnError::BiosMissing(role),
        PowerOnError::BiosWrong(role),
        PowerOnError::BiosAmbiguous(role),
    )
}

/// Resolve the stand-alone High Score Cartridge firmware by role and hash.
///
/// # Errors
/// Returns a typed missing, wrong or ambiguous firmware error, or a read error.
pub fn resolve_hsc_rom(explicit: Option<&Path>, folder: Option<&Path>) -> io::Result<Vec<u8>> {
    resolve_firmware(
        Slot::A7800HscRom,
        explicit,
        folder,
        PowerOnError::HscRomMissing,
        PowerOnError::HscRomWrong,
        PowerOnError::HscRomAmbiguous,
    )
}

fn resolve_firmware(
    slot: Slot,
    explicit: Option<&Path>,
    folder: Option<&Path>,
    missing: PowerOnError,
    wrong: PowerOnError,
    ambiguous: PowerOnError,
) -> io::Result<Vec<u8>> {
    if let Some(path) = explicit {
        return slot.read(path).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => io::Error::new(error.kind(), missing),
            io::ErrorKind::InvalidData => io::Error::new(error.kind(), wrong),
            _ => error,
        });
    }
    let folder = match folder.map(Folder::scan).transpose() {
        Ok(folder) => folder,
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let mut candidates = folder.iter().flat_map(|folder| folder.candidates(slot));
    let image = candidates
        .next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, missing))?;
    if candidates.next().is_some() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, ambiguous));
    }
    slot.read(&image.path)
}

/// Resolve HSC firmware for the selected expansion. XM can boot without it.
///
/// # Errors
/// Returns firmware validation or I/O errors, including a missing explicit file.
pub fn resolve_expansion_hsc_rom(
    expansion: Expansion,
    explicit: Option<&Path>,
    folder: Option<&Path>,
) -> io::Result<Option<Vec<u8>>> {
    if expansion == Expansion::None {
        return Ok(None);
    }
    match resolve_hsc_rom(explicit, folder) {
        Ok(rom) => Ok(Some(rom)),
        Err(error)
            if expansion == Expansion::Xm
                && explicit.is_none()
                && error.kind() == io::ErrorKind::NotFound
                && error
                    .get_ref()
                    .and_then(|cause| cause.downcast_ref::<PowerOnError>())
                    .is_some_and(|cause| matches!(cause, PowerOnError::HscRomMissing)) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// Cold launch selection for the cartridge-slot expansion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HscChoice {
    #[default]
    Auto,
    On,
    Off,
    Xm,
}

impl HscChoice {
    #[must_use]
    pub const fn is_default(&self) -> bool {
        matches!(self, Self::Auto)
    }

    #[must_use]
    pub const fn expansion(self) -> Option<Expansion> {
        match self {
            Self::Auto => None,
            Self::On => Some(Expansion::HighScore),
            Self::Off => Some(Expansion::None),
            Self::Xm => Some(Expansion::Xm),
        }
    }
}

/// Prepared, fully resolved media for the runtime's confirmed-frame writer.
pub struct Prepared {
    image: Vec<u8>,
    board: BoardChoice,
    bios: Vec<u8>,
    save_path: Option<PathBuf>,
    eeprom_path: Option<PathBuf>,
    hsc: HscChoice,
    hsc_rom: Option<Vec<u8>>,
    hsc_path: Option<PathBuf>,
}

impl Prepared {
    /// # Errors
    /// Refuses incompatible content and missing, ambiguous or invalid firmware.
    pub fn new(
        image: Vec<u8>,
        board: BoardChoice,
        explicit_bios: impl FnMut(Slot) -> Option<PathBuf>,
        firmware: Option<&Path>,
        saves: Option<&Path>,
    ) -> io::Result<Self> {
        Self::new_with_hsc(
            image,
            board,
            HscChoice::Auto,
            explicit_bios,
            firmware,
            saves,
        )
    }

    /// # Errors
    /// Refuses incompatible content and missing, ambiguous or invalid firmware.
    pub fn new_with_hsc(
        image: Vec<u8>,
        board: BoardChoice,
        hsc: HscChoice,
        mut explicit_bios: impl FnMut(Slot) -> Option<PathBuf>,
        firmware: Option<&Path>,
        saves: Option<&Path>,
    ) -> io::Result<Self> {
        let resolved = resolve_with_expansion(&image, board, hsc.expansion()).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Atari 7800 content: {error:?}"),
            )
        })?;
        let region = resolved.board().region;
        let bios = resolve_bios(
            region,
            explicit_bios(firmware_slot(region)).as_deref(),
            firmware,
        )?;
        let save_path = saves.and_then(|folder| {
            cartridge_battery_key(*resolved.board(), resolved.image.payload)
                .map(|key| folder.join(battery_filename(key)))
        });
        let eeprom_path = saves
            .filter(|_| resolved.board().controllers[1] == Controller::AtariVox)
            .map(|folder| {
                let profile = match region {
                    Region::Ntsc => A7800TimingProfile::Ntsc,
                    Region::Pal => A7800TimingProfile::Pal,
                };
                folder.join(eeprom_filename(profile))
            });
        let expansion = resolved.board().expansion;
        let (hsc_rom, hsc_path) = if expansion == Expansion::None {
            (None, None)
        } else {
            (
                resolve_expansion_hsc_rom(
                    expansion,
                    explicit_bios(Slot::A7800HscRom).as_deref(),
                    firmware,
                )?,
                saves.map(|folder| folder.join(hsc_filename(region))),
            )
        };
        Ok(Self {
            image,
            board,
            bios,
            save_path,
            eeprom_path,
            hsc,
            hsc_rom,
            hsc_path,
        })
    }

    /// # Errors
    /// Reports save I/O, core startup and session launch errors.
    pub fn spawn(
        self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        self.spawn_with_symbols(clock, options, A7800Symbols::default())
    }

    /// Spawn with symbol and source sidecars supplied by the host.
    ///
    /// # Errors
    /// Reports save I/O, core startup and session launch errors.
    pub fn spawn_with_symbols(
        self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        symbols: A7800Symbols,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        Runtime::spawn_with_auxiliaries(
            clock,
            self.save_path.map(SavePath::A7800Battery),
            [
                self.hsc_path.map(|path| (path, AuxiliarySave::A7800Hsc)),
                self.eeprom_path
                    .map(|path| (path, AuxiliarySave::A7800Eeprom)),
            ],
            options,
            move |initial, [hsc_sram, eeprom]| {
                let resolved =
                    resolve_with_expansion(&self.image, self.board, self.hsc.expansion()).map_err(
                        |error| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                format!("Atari 7800 content: {error:?}"),
                            )
                        },
                    )?;
                let mut session = A7800Session::boot_with_saves(
                    &resolved,
                    PowerOn::default(),
                    Some(&self.bios),
                    initial,
                    SaveMedia {
                        hsc: HscMedia {
                            rom: self.hsc_rom.as_deref(),
                            sram: hsc_sram,
                        },
                        eeprom,
                    },
                    top_cheats::Patches::new(),
                    std::num::NonZeroU64::MIN,
                )
                .map_err(launch_error)?;
                if !symbols.is_empty() {
                    session.set_symbols(symbols);
                }
                Ok(session)
            },
        )
    }
}

fn launch_error(error: LaunchError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}
