// SPDX-License-Identifier: MPL-2.0
//! Starting a Channel F cartridge (ADR-0049 §8). The console needs its two
//! firmware chips; a launch without them is refused and names what is missing.

use std::{
    io,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use top_content::{
    FamilyResolution, Source,
    channelf::{Firmware as Chips, ImageError, Model, load_cartridge},
};
use top_i18n::t;
use top_runtime::{Clock, Runtime, RuntimeOptions, config::Config, launch::channelf as rt};
use top_session::channelf::{ChannelFBoot, ChannelFSession};
use top_ui::settings::DataFolder;

use super::{Launch, Refusal, Staged};
use crate::{
    diagnostic_log::Firmware,
    folders::{Folders, GameFiles},
    load_error::{self, Problem},
};

/// Everything a start needs beyond the file.
#[derive(Clone)]
pub(crate) struct ChannelfStart {
    firmware: Chips,
    /// The files of the first and the second chip.
    paths: [PathBuf; 2],
}

impl ChannelfStart {
    #[allow(clippy::result_large_err)] // Cold launch-error path.
    fn new(config: &Config, bios_dir: &Path) -> Result<Self, Problem> {
        let explicit = |slot: top_content::firmware::Slot| crate::bios::path(config, slot.key());
        let (firmware, paths) =
            rt::resolve_firmware(explicit, bios_dir).map_err(Problem::channelf_firmware)?;
        Ok(Self { firmware, paths })
    }

    pub(super) fn diagnostic_firmware(&self) -> impl Iterator<Item = Firmware> {
        [
            "Channel F first firmware ROM",
            "Channel F second firmware ROM",
        ]
        .into_iter()
        .zip(self.paths.clone())
        .map(|(name, path)| Firmware::File(name, path))
    }

    fn boot(&self, bytes: &[u8]) -> io::Result<ChannelFSession> {
        let cartridge = load_cartridge(bytes).map_err(io::Error::other)?;
        ChannelFSession::boot(
            ChannelFBoot {
                // The timing of the other boards is not known (U-4080).
                model: Model::FirstNtsc,
                firmware: self.firmware.clone(),
                cartridge: Some(cartridge),
            },
            NonZeroU64::MIN,
        )
        .map_err(|error| io::Error::other(format!("Channel F: {error:?}")))
    }

    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        bytes: Vec<u8>,
    ) -> io::Result<(Runtime, top_runtime::FrameReceiver)> {
        let start = self.clone();
        Runtime::spawn_with(clock, None, options, move |_| start.boot(&bytes))
    }
}

/// Stage a cartridge before touching any running game.
pub(super) fn stage(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    resolution: FamilyResolution,
) -> Result<Staged, Refusal> {
    let refuse = |problem| Refusal::new(&source, Some(key.clone()), problem);
    load_cartridge(&bytes).map_err(|error| refuse(Problem::channelf_cartridge(error)))?;
    let bios_dir = folders.path(DataFolder::Bios, config);
    let start = ChannelfStart::new(config, &bios_dir).map_err(refuse)?;
    stage_start(config, folders, source, key, bytes, resolution, start)
}

/// Stage a cartridge with the firmware already chosen.
fn stage_start(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    resolution: FamilyResolution,
    start: ChannelfStart,
) -> Result<Staged, Refusal> {
    let refuse = |problem| Refusal::new(&source, Some(key.clone()), problem);
    let from_start = |error: io::Error| refuse(load_error::from_start(&error, &source.path));
    // A trial boot, so that a refusal leaves the running game alone.
    start.boot(&bytes).map_err(from_start)?;
    folders
        .game(config, &key, Some(&source.title()))
        .map_err(from_start)?;

    let files = save_files(folders, config, &key);
    Ok(Staged {
        trace: crate::load_trace::Trace::default(),
        discovery: None,
        mdplus: None,
        mdplus_off: None,
        patch_title: None,
        content: Vec::new(),
        locator: source.into(),
        key,
        files,
        board: super::system_status(resolution),
        svp_cartridge_boot: false,
        family: resolution.family,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Channelf(Box::new(start)),
        // Neither the console nor its cartridges keep anything without power.
        save_enabled: false,
        bytes,
    })
}

/// Savestate paths of one game. The save path is never written.
pub(crate) fn save_files(folders: &Folders, config: &Config, key: &str) -> GameFiles {
    let saves = folders.path(DataFolder::Saves, config);
    let states = folders.path(DataFolder::States, config);
    GameFiles {
        save: saves.join(format!("channelf-{key}.sav")),
        slots: std::array::from_fn(|i| states.join(format!("channelf-{key}.slot{}.state", i + 1))),
        notice: None,
    }
}

/// A headless session with the same firmware choice.
///
/// # Errors
/// Returns cartridge, firmware or boot errors.
pub(crate) fn headless(config: &Config, rom: &[u8]) -> io::Result<ChannelFSession> {
    let bios_dir = crate::bios::path(config, crate::bios::FOLDER).unwrap_or(Path::new(""));
    ChannelfStart::new(config, bios_dir)
        .map_err(|problem| io::Error::other(problem.summary))?
        .boot(rom)
}

/// The words for a cartridge that cannot be plugged in.
pub(crate) fn cartridge_text(locale: &top_i18n::LocaleSnapshot, error: ImageError) -> String {
    match error {
        ImageError::Empty => t!(locale => "error-channelf-cart-empty"),
        ImageError::TooLong => t!(locale => "error-channelf-cart-size"),
        ImageError::Version(_)
        | ImageError::HardwareType(_)
        | ImageError::ChipType(_)
        | ImageError::Unsupported => t!(locale => "error-channelf-cart-board"),
        ImageError::Truncated
        | ImageError::HeaderLength
        | ImageError::PacketSignature
        | ImageError::PacketLength
        | ImageError::Address
        | ImageError::Overlap
        | ImageError::MissingRam => t!(locale => "error-channelf-cart-damaged"),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use top_content::{
        Family, FamilyProvenance,
        firmware::channelf::{SLOTS, images},
    };
    use top_ui::game_list::System;

    use super::*;

    const RESOLUTION: FamilyResolution = FamilyResolution {
        family: Family::Channelf,
        provenance: FamilyProvenance::Extension,
        conflicting_hints: false,
    };

    /// Stage a cartridge file with a program of this project, a branch to
    /// itself, in place of the firmware.
    pub(crate) fn stage_authored(
        config: &Config,
        folders: &Folders,
        path: &Path,
    ) -> Result<Staged, Refusal> {
        let bytes = std::fs::read(path).unwrap();
        let start = ChannelfStart {
            firmware: Chips::authored(&[0x90, 0xff]),
            paths: Default::default(),
        };
        let key = crate::game_key(&bytes);
        let source = Source::file(path);
        stage_start(config, folders, source, key, bytes, RESOLUTION, start)
    }

    fn stage_file(dir: &Path, bytes: Vec<u8>) -> Problem {
        let path = dir.join("cart.chf");
        std::fs::write(&path, &bytes).unwrap();
        let key = crate::game_key(&bytes);
        let folders = Folders::legacy(dir.to_path_buf());
        let source = Source::file(&path);
        let config = Config::default();
        let refusal = stage(&config, &folders, source, key, bytes, RESOLUTION);
        *refusal.err().expect("refused without firmware").problem
    }

    #[test]
    fn a_launch_without_firmware_names_every_image_of_both_chips() {
        let dir = tempfile::tempdir().unwrap();
        let problem = stage_file(dir.path(), vec![0; 0x800]);
        assert!(problem.firmware);
        assert_eq!(problem.firmware_system, Some(System::Channelf));
        for image in SLOTS.into_iter().flat_map(images) {
            assert!(problem.summary.contains(image.sha1), "{}", problem.summary);
        }
        let folder = dir.path().to_string_lossy();
        assert!(!problem.summary.contains(&*folder));
    }

    #[test]
    fn an_unusable_cartridge_is_refused_before_the_firmware() {
        let dir = tempfile::tempdir().unwrap();
        let mut newer = vec![0; 0x40];
        newer[..16].copy_from_slice(b"CHANNEL F       ");
        let files = [Vec::new(), vec![0; 0xf801], newer];
        let texts = files.map(|bytes| {
            let problem = stage_file(dir.path(), bytes);
            assert!(!problem.firmware);
            problem.summary
        });
        assert!(texts[0] != texts[1] && texts[1] != texts[2] && texts[0] != texts[2]);
    }
}
