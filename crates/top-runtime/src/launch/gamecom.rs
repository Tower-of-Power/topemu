// SPDX-License-Identifier: MPL-2.0
//! Game.com firmware selection and start for a desktop or headless launch
//! (ADR-0052). The console runs with its two own ROM images only, and keeps its
//! memory in a file for each model (ADR-0070).

use std::{
    fmt, io,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use top_content::firmware::{Folder, Slot, gamecom::IMAGES};
use top_core::gamecom::{EXTENDED_RAM_LEN, Firmware, Media, Model};
use top_session::{
    GAMECOM_MODEL_KEY, GamecomFirmware, GamecomPalette, GamecomSession, gamecom::EXTENDED_RAM,
};

use crate::{
    config::Config,
    family::GAMECOM_SAVES,
    save_media::{Attached, FileSize, SaveStore},
    save_names::{Holder, save_files},
};

/// Why the firmware could not be read. The text names an image by its length
/// and digest and never by a file path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirmwareError {
    /// These images were not found.
    Missing(Vec<(Slot, Firmware)>),
    /// The file chosen for a slot is not its image, or cannot be read.
    Unusable {
        slot: Slot,
        image: Firmware,
        detail: String,
    },
}

impl fmt::Display for FirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = |f: &mut fmt::Formatter<'_>, slot: Slot, image: &Firmware| {
            write!(
                f,
                " {} ({} bytes, SHA-1 {})",
                slot.key(),
                image.len,
                image.sha1
            )
        };
        match self {
            Self::Missing(images) => {
                f.write_str("Missing Game.com firmware:")?;
                images
                    .iter()
                    .try_for_each(|(slot, image)| name(f, *slot, image))
            }
            Self::Unusable {
                slot,
                image,
                detail,
            } => {
                f.write_str("Unusable Game.com firmware:")?;
                name(f, *slot, image)?;
                write!(f, ": {detail}")
            }
        }
    }
}

impl std::error::Error for FirmwareError {}

/// Read both images: a file chosen for a slot, or else the BIOS folder's.
///
/// # Errors
/// Lists every image that is missing, or says why a chosen file is refused.
pub fn resolve_firmware<'a>(
    explicit: impl Fn(Slot) -> Option<&'a Path>,
    bios_dir: &Path,
) -> Result<(GamecomFirmware, [PathBuf; 2]), FirmwareError> {
    let folder = Folder::scan(bios_dir).unwrap_or_default();
    let mut missing = Vec::new();
    let mut found = Vec::new();
    for (slot, image) in IMAGES {
        let Some(path) = explicit(slot)
            .map(Path::to_owned)
            .or_else(|| folder.detected(slot).map(|dump| dump.path.clone()))
        else {
            missing.push((slot, image));
            continue;
        };
        let bytes = slot.read(&path).map_err(|error| FirmwareError::Unusable {
            slot,
            image,
            detail: error.to_string(),
        })?;
        found.push((bytes, path));
    }
    if !missing.is_empty() {
        return Err(FirmwareError::Missing(missing));
    }
    let paths = std::array::from_fn(|index| found[index].1.clone());
    let images = found.into_iter().map(|(bytes, _)| bytes.into_boxed_slice());
    // Each slot has verified its image, so both are there.
    GamecomFirmware::find(images)
        .map(|firmware| (firmware, paths))
        .map_err(|_| FirmwareError::Missing(IMAGES.to_vec()))
}

/// The console that these settings choose, the game's own before those for all
/// games.
#[must_use]
pub fn model(config: &Config, key: &str) -> Model {
    let game = config.game_options.get(key);
    let chosen = game
        .and_then(|game| game.get(GAMECOM_MODEL_KEY))
        .or_else(|| config.options.get(GAMECOM_MODEL_KEY));
    match chosen.map(String::as_str) {
        Some("pocket_pro") => Model::PocketPro,
        _ => Model::Original,
    }
}

/// The name of a model in the names of its files. Permanent.
#[must_use]
pub const fn console(model: Model) -> &'static str {
    match model {
        Model::Original => "original",
        Model::PocketPro => "pocket-pro",
    }
}

/// A console and the file of its memory, until the driver takes it.
pub struct Console {
    pub session: GamecomSession,
    pub(crate) files: Option<SaveStore>,
}

/// Switches a console on with its memory in the folder `saves`. Every game on
/// the same model has the same one. Without a folder the memory is new and goes
/// to no file.
///
/// # Errors
/// Media the console cannot take, and a memory file that cannot be read or has
/// another size.
pub fn open(
    model: Model,
    media: Media,
    palette: GamecomPalette,
    saves: Option<PathBuf>,
) -> io::Result<Console> {
    let mut files = saves.map(SaveStore::open).transpose()?;
    let found = match &mut files {
        Some(store) => {
            let holder = Holder::Console(console(model));
            let row = usize::from(EXTENDED_RAM.decl);
            let names = save_files("gamecom", GAMECOM_SAVES, row, holder)
                .map_err(|error| io::Error::other(format!("Save file name: {error:?}")))?;
            store.attach(
                EXTENDED_RAM,
                &names,
                FileSize::Exactly(EXTENDED_RAM_LEN as u64),
            )?
        }
        None => Attached::default(),
    };
    let memory = found.memory.as_deref();
    let mut session = GamecomSession::boot_kept(model, media, memory, palette, NonZeroU64::MIN)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if let Some(why) = found.detached {
        session.saves().detach(EXTENDED_RAM, why);
    }
    Ok(Console { session, files })
}

#[cfg(test)]
pub(crate) mod tests {
    use top_content::firmware::gamecom::SYSTEM_LEN;
    use top_host_api::{CoreSession as _, StateContext, StateSource};

    use super::*;
    use crate::{RuntimeSession as _, save_media, tests::Scratch};

    /// Firmware with this program at the reset address, and then HALT.
    fn media(program: &[u8]) -> Media {
        let mut internal = vec![0xff; 0x1000];
        internal[0x20..][..program.len()].copy_from_slice(program);
        // HALT, then BR T back to it.
        internal[0x20 + program.len()..][..3].copy_from_slice(&[0xf1, 0xd8, 0xfd]);
        Media {
            internal_rom: internal.into(),
            system_rom: vec![0; 0x4_0000].into(),
            cartridges: [None, None],
        }
    }

    pub(crate) fn console(program: &[u8]) -> GamecomSession {
        start(Model::Original, None, program).session
    }

    fn start(model: Model, dir: Option<&Path>, program: &[u8]) -> Console {
        let dir = dir.map(Path::to_owned);
        open(model, media(program), GamecomPalette::Grey, dir).unwrap()
    }

    /// Writes what waits and switches the console off.
    fn off(mut console: Console) {
        let mut media = save_media::SaveMedia::take(&mut console).unwrap().unwrap();
        media
            .commit(std::time::Duration::ZERO, &mut console)
            .unwrap();
        media.close(&mut console).unwrap();
    }

    fn save(console: &mut Console, fill: u8) {
        console
            .session
            .saves()
            .confirm(EXTENDED_RAM, &[fill; 0x2000]);
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.ends_with(".sav"))
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_console_keeps_its_memory_and_another_model_has_its_own() {
        let dir = Scratch::new();
        off(start(Model::Original, Some(&dir.0), &[]));
        assert_eq!(names(&dir.0), [""; 0], "a first image makes no file");

        for (model, fill) in [(Model::Original, 1), (Model::PocketPro, 2)] {
            let mut console = start(model, Some(&dir.0), &[]);
            save(&mut console, fill);
            off(console);
        }
        assert_eq!(
            names(&dir.0),
            [
                "gamecom-extended-ram-original.sav",
                "gamecom-extended-ram-pocket-pro.sav"
            ]
        );
        let console = start(Model::Original, Some(&dir.0), &[]);
        assert_eq!(console.session.extended_ram(), [1; 0x2000]);
        off(console);

        let holder = Holder::Console(super::console(Model::Original));
        let files = save_files("gamecom", GAMECOM_SAVES, 0, holder).unwrap();
        assert!(save_media::reset(&dir.0, &files).unwrap());
        let console = start(Model::Original, Some(&dir.0), &[]);
        assert_eq!(console.session.extended_ram(), [0; 0x2000], "as new");
        off(console);
        let console = start(Model::PocketPro, Some(&dir.0), &[]);
        assert_eq!(console.session.extended_ram(), [2; 0x2000]);
        off(console);

        let path = dir.0.join("gamecom-extended-ram-pocket-pro.sav");
        std::fs::write(&path, [0; 12]).unwrap();
        let refused = open(
            Model::PocketPro,
            media(&[]),
            GamecomPalette::Grey,
            Some(dir.0.clone()),
        );
        let refused = refused.err().unwrap().to_string();
        assert!(refused.contains("12 bytes"), "{refused}");
    }

    /// A state of a console with other contents, as every state from before the
    /// memory had a file.
    #[test]
    fn a_state_loads_whatever_the_console_keeps_and_leaves_the_file() {
        let dir = Scratch::new();
        let mut old = console(&[]);
        let state = crate::session::save_file(&mut old).unwrap();
        let mut console = start(Model::Original, Some(&dir.0), &[]);
        save(&mut console, 5);
        off(console);
        let mut console = start(Model::Original, Some(&dir.0), &[]);
        let source = StateSource::Bytes(&state);
        console
            .core()
            .load_state(StateContext::File, source)
            .unwrap();
        assert_eq!(console.session.extended_ram(), [0; 0x2000]);
        assert!(console.session.saves().detached(EXTENDED_RAM).is_some());
        off(console);
        let console = start(Model::Original, Some(&dir.0), &[]);
        assert_eq!(console.session.extended_ram(), [5; 0x2000]);
        off(console);
    }

    #[test]
    fn a_refusal_names_images_by_length_and_digest() {
        let dir = tempfile::tempdir().unwrap();
        let error = resolve_firmware(|_| None, dir.path()).unwrap_err();
        assert_eq!(error, FirmwareError::Missing(IMAGES.to_vec()));
        for (_, image) in IMAGES {
            assert!(error.to_string().contains(image.sha1));
            assert!(error.to_string().contains(&image.len.to_string()));
        }

        // The right size with the wrong contents is no image of the console,
        // whether it was found or chosen.
        let path = dir.path().join("private-name.bin");
        std::fs::write(&path, vec![0; usize::try_from(SYSTEM_LEN).unwrap()]).unwrap();
        assert_eq!(
            resolve_firmware(|_| None, dir.path()).unwrap_err(),
            FirmwareError::Missing(IMAGES.to_vec())
        );
        let error = resolve_firmware(
            |slot| (slot == Slot::GamecomSystem).then_some(path.as_path()),
            dir.path(),
        )
        .unwrap_err();
        assert!(matches!(
            error,
            FirmwareError::Unusable {
                slot: Slot::GamecomSystem,
                ..
            }
        ));
        assert!(!error.to_string().contains("private-name"), "{error}");
    }
}
