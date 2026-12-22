// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 content, firmware and per-title battery preflight for headless hosts.

use std::{
    io,
    path::{Path, PathBuf},
};
use top_content::firmware::{Folder, Slot};
use top_core::{
    a7800::{BiosRole, PowerOnError, cartridge_battery_key},
    cartridge::a7800::{Region, resolve},
};
use top_session::{
    A7800Session,
    a7800::{LaunchError, PowerOn, battery_filename},
};

pub use top_core::cartridge::a7800::BoardChoice;

use crate::{Clock, FrameReceiver, Runtime, RuntimeOptions, driver::SavePath};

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
    if let Some(path) = explicit {
        return slot.read(path).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => {
                io::Error::new(error.kind(), PowerOnError::BiosMissing(role))
            }
            io::ErrorKind::InvalidData => {
                io::Error::new(error.kind(), PowerOnError::BiosWrong(role))
            }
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
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, PowerOnError::BiosMissing(role)))?;
    if candidates.next().is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            PowerOnError::BiosAmbiguous(role),
        ));
    }
    slot.read(&image.path)
}

/// Prepared, fully resolved media for the runtime's confirmed-frame writer.
pub struct Prepared {
    image: Vec<u8>,
    board: BoardChoice,
    bios: Vec<u8>,
    save_path: Option<PathBuf>,
}

impl Prepared {
    /// # Errors
    /// Refuses incompatible content and missing, ambiguous or invalid firmware.
    pub fn new(
        image: Vec<u8>,
        board: BoardChoice,
        explicit_bios: impl FnOnce(Slot) -> Option<PathBuf>,
        firmware: Option<&Path>,
        saves: Option<&Path>,
    ) -> io::Result<Self> {
        let resolved = resolve(&image, board).map_err(|error| {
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
        Ok(Self {
            image,
            board,
            bios,
            save_path,
        })
    }

    /// # Errors
    /// Reports save I/O, core startup and session launch errors.
    pub fn spawn(
        self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        Runtime::spawn_with_auxiliary(
            clock,
            self.save_path.map(SavePath::A7800Battery),
            None,
            options,
            move |initial, _| {
                let resolved = resolve(&self.image, self.board).map_err(|error| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("Atari 7800 content: {error:?}"),
                    )
                })?;
                A7800Session::boot(
                    &resolved,
                    PowerOn::default(),
                    Some(&self.bios),
                    initial,
                    top_cheats::Patches::new(),
                    std::num::NonZeroU64::MIN,
                )
                .map_err(launch_error)
            },
        )
    }
}

fn launch_error(error: LaunchError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}
