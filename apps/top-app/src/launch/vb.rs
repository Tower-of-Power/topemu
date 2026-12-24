// SPDX-License-Identifier: MPL-2.0
//! Starting a Virtual Boy cartridge (ADR-0046). The console has no firmware.
//! Its options say how the two pictures are shown, and apply at once.

use std::{
    io,
    path::{Path, PathBuf},
};

use top_content::{
    FamilyResolution, Source,
    vb::{DEFAULT_RAM_BYTES, LaunchError, PakError},
};
use top_host_api::OptionDef;
use top_runtime::{Clock, Runtime, RuntimeOptions, config::Config, launch::vb as rt};
use top_session::vb::{OPTION_KEYS, vb_option_schema};
use top_ui::settings::DataFolder;

use super::{Launch, Refusal, Staged};
use crate::{
    folders::{Folders, GameFiles},
    load_error::{self, Problem},
};

/// The rows of the Virtual Boy settings page.
pub(crate) fn options() -> Vec<OptionDef> {
    let mut rows = vb_option_schema();
    for row in &mut rows {
        row.category = Some("video".into());
    }
    rows
}

/// The player's options, the game's own value before the value for all games.
#[derive(Clone)]
pub(crate) struct VbStart {
    options: Vec<(String, String)>,
}

impl VbStart {
    pub(crate) fn new(config: &Config, key: &str) -> Self {
        let game = config.game_options.get(key);
        let options = OPTION_KEYS.into_iter().filter_map(|name| {
            let value = game
                .and_then(|game| game.get(name))
                .or_else(|| config.options.get(name))?;
            Some((name.to_owned(), value.clone()))
        });
        Self {
            options: options.collect(),
        }
    }

    /// `saves` is the folder of save files. Without one nothing is saved.
    pub(crate) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        saves: Option<PathBuf>,
        options: RuntimeOptions,
        rom: Vec<u8>,
    ) -> io::Result<(Runtime, top_runtime::FrameReceiver)> {
        let chosen = self.options.clone();
        Runtime::spawn_with(clock, None, options, move |_| {
            rt::open(rom.into(), saves, chosen)
        })
    }
}

/// Why a cartridge did not start. `save` is its save file.
pub(super) fn refused(error: &io::Error, save: &Path, source: &Path) -> Problem {
    match error.get_ref().and_then(|inner| inner.downcast_ref()) {
        Some(LaunchError::Pak(PakError::RomSize(size))) => Problem::vb_cartridge(*size),
        Some(LaunchError::Pak(PakError::SaveSize(size))) => {
            load_error::battery_size(save, *size, DEFAULT_RAM_BYTES)
        }
        _ => load_error::from_start(error, source),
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
    folders
        .game(config, &key, Some(&source.title()))
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;
    let files = save_files(folders, config, &key);
    let start = VbStart::new(config, &key);
    // A trial boot, so that a refusal leaves the running game alone.
    let saved = super::read_save(&files.save)
        .map_err(|error| refuse(load_error::from_start(&error, &files.save)))?;
    rt::boot(
        bytes.as_slice().into(),
        saved.as_deref(),
        start.options.clone(),
    )
    .map_err(|error| refuse(refused(&error, &files.save, &source.path)))?;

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
        launch: Launch::Vb(start),
        save_enabled: true,
        bytes,
    })
}

/// The battery RAM and the savestates of one game.
pub(crate) fn save_files(folders: &Folders, config: &Config, key: &str) -> GameFiles {
    let saves = folders.path(DataFolder::Saves, config);
    let states = folders.path(DataFolder::States, config);
    GameFiles {
        save: saves.join(format!("vb-{key}.sav")),
        slots: std::array::from_fn(|i| states.join(format!("vb-{key}.slot{}.state", i + 1))),
        notice: None,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use top_content::{Family, FamilyProvenance};
    use top_session::vb::{VB_3D_KEY, VB_TINT_KEY};

    use super::*;

    fn stage_file(config: &Config, dir: &Path, bytes: Vec<u8>) -> Result<Staged, Refusal> {
        let path = dir.join("cart.vb");
        fs::write(&path, &bytes).unwrap();
        let key = crate::game_key(&bytes);
        let resolution = FamilyResolution {
            family: Family::VirtualBoy,
            provenance: FamilyProvenance::Extension,
            conflicting_hints: false,
        };
        let folders = Folders::legacy(dir.to_path_buf());
        stage(
            config,
            &folders,
            Source::file(&path),
            key,
            bytes,
            resolution,
        )
    }

    #[test]
    fn a_cartridge_starts_without_firmware_and_keeps_its_save() {
        let dir = tempfile::tempdir().unwrap();
        let rom = vec![0; 0x400];
        let staged = stage_file(&Config::default(), dir.path(), rom.clone())
            .unwrap_or_else(|refusal| panic!("{}", refusal.problem.summary));
        assert!(staged.save_enabled);
        let save = &staged.files.save;
        // The runtime names the file the same way for a headless run.
        assert_eq!(save.file_name().unwrap(), &*rt::save_filename(&rom));

        // A save of another size is refused, named and left as it is.
        fs::create_dir_all(save.parent().unwrap()).unwrap();
        fs::write(save, [1; 12]).unwrap();
        let refusal = stage_file(&Config::default(), dir.path(), rom)
            .err()
            .expect("12 bytes are no save");
        assert!(refusal.problem.detail.contains("found 12"));
        assert!(refusal.problem.detail.contains("8192"));
        assert_eq!(fs::read(save).unwrap(), [1; 12]);
    }

    #[test]
    fn a_file_no_cartridge_can_have_is_refused_by_its_size() {
        let dir = tempfile::tempdir().unwrap();
        let refusal = stage_file(&Config::default(), dir.path(), vec![0; 0x401])
            .err()
            .expect("not a cartridge size");
        assert!(refusal.problem.summary.contains("1025"));
        assert!(!refusal.problem.firmware);
    }

    #[test]
    fn a_games_own_option_wins_over_the_general_one() {
        let mut config = Config::default();
        assert!(VbStart::new(&config, "game").options.is_empty());
        config
            .options
            .insert(VB_3D_KEY.into(), "side-by-side".into());
        config.options.insert(VB_TINT_KEY.into(), "white".into());
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(VB_3D_KEY.into(), "right".into());
        let options = |key: &str| {
            let chosen = VbStart::new(&config, key).options;
            chosen
                .into_iter()
                .map(|(_, value)| value)
                .collect::<Vec<_>>()
        };
        assert_eq!(options("game"), ["right", "white"]);
        assert_eq!(options("other"), ["side-by-side", "white"]);
    }

    #[test]
    fn every_option_applies_without_a_restart() {
        let rows = options();
        assert_eq!(rows.len(), OPTION_KEYS.len());
        assert!(rows.iter().all(|row| !row.takes_effect_on_load));
    }
}
