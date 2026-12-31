// SPDX-License-Identifier: MPL-2.0
//! Starting a Virtual Boy cartridge (ADR-0046). The console has no firmware.
//! Its options say how the two pictures are shown, and apply at once. The
//! player's colour pack is looked for at the start.

use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use top_content::{
    Family, FamilyResolution, Source,
    vb::{DEFAULT_RAM_BYTES, LaunchError, PakError},
};
use top_host_api::{
    EnhancementClass, OptionDef,
    wire::{Entry, EntryKind},
};
use top_i18n::t;
use top_runtime::{
    Clock, Runtime, RuntimeOptions,
    config::Config,
    launch::{
        vb as rt,
        vb_pack::{self, Fault, Search},
    },
};
use top_session::vb::{OPTION_KEYS, PackFault, VB_PACKS_KEY, vb_option_schema};
use top_ui::settings::DataFolder;

use super::{
    Launch, Refusal, Staged,
    unfit_save::{self, UnfitSave},
};
use crate::{
    folders::Folders,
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

/// The player's options, the game's own value before the value for all games,
/// and the player's colour pack.
#[derive(Clone)]
pub(crate) struct VbStart {
    options: Vec<(String, String)>,
    colours: Arc<Search>,
    pub(super) unfit: Option<UnfitSave>,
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
            colours: Arc::default(),
            unfit: None,
        }
    }

    /// Whether the player has packs on, as they are by default.
    fn uses_packs(&self) -> bool {
        let off = |(key, value): &(String, String)| key == VB_PACKS_KEY && value == "off";
        !self.options.iter().any(off)
    }

    /// The row of the active-entry list for the pack, if it starts in use.
    fn content(&self) -> Vec<Entry> {
        let pack = self.colours.pack.as_ref();
        pack.filter(|_| self.uses_packs())
            .map(|pack| Entry {
                id: "pack:0".into(),
                kind: EntryKind::Pack,
                class: EnhancementClass::InformedPresentation,
                value: file_name(&pack.path),
                default: false,
                digests: vec![pack.digest()],
            })
            .into_iter()
            .collect()
    }

    /// Why a colour pack was left out, for a player who has packs on.
    pub(crate) fn pack_notice(&self) -> Option<String> {
        let refused = self.colours.refused.as_ref();
        let (path, fault) = refused.filter(|_| self.uses_packs())?;
        let file = file_name(path);
        Some(match fault {
            Fault::Pack(PackFault::Unknown) => t!("notice-vb-pack-unknown", file = file),
            Fault::Pack(PackFault::TooLarge) => t!("notice-vb-pack-too-large", file = file),
            Fault::Pack(PackFault::Damaged) => t!("notice-vb-pack-damaged", file = file),
            Fault::Pack(PackFault::OtherGame) => t!("notice-vb-pack-other-game", file = file),
            Fault::Unreadable(error) => {
                t!(
                    "notice-vb-pack-unreadable",
                    file = file,
                    reason = error.to_string()
                )
            }
        })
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
        let colours = self.colours.clone();
        let saves = saves.map(|path| unfit_save::folder(path, self.unfit.as_ref()));
        Runtime::spawn_with(clock, None, options, move |_| {
            let mut console = rt::open(rom.into(), saves, chosen)?;
            if let Some(pack) = &colours.pack {
                // The search has read it for this game. If it were refused all
                // the same, the game would run without it.
                let _ = console.session.use_colour_pack(Some(&pack.bytes));
            }
            Ok(console)
        })
    }
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// Why a cartridge did not start.
pub(super) fn refused(error: &io::Error, source: &Path) -> Problem {
    match error.get_ref().and_then(|inner| inner.downcast_ref()) {
        Some(LaunchError::Pak(PakError::RomSize(size))) => Problem::vb_cartridge(*size),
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
    let files = super::own_save_files(folders, config, Family::VirtualBoy, &key);
    let mut start = VbStart::new(config, &key);
    start.unfit = UnfitSave::find(&files.save, DEFAULT_RAM_BYTES)
        .map_err(|error| refuse(load_error::from_start(&error, &files.save)))?;
    // A trial boot, so that a refusal leaves the running game alone.
    rt::boot(bytes.as_slice().into(), None, start.options.clone())
        .map_err(|error| refuse(refused(&error, &source.path)))?;
    let packs = folders.path(DataFolder::Packs, config);
    start.colours = Arc::new(vb_pack::find(&bytes, Some(&source.path), &packs));

    Ok(Staged {
        trace: crate::load_trace::Trace::default(),
        discovery: None,
        mdplus: None,
        mdplus_off: None,
        patch_title: None,
        content: start.content(),
        locator: source.into(),
        key,
        files,
        board: super::system_status(resolution),
        svp_cartridge_boot: false,
        movie: None,
        family: resolution.family,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Vb(start),
        save_enabled: true,
        bytes,
    })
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

        // A save of another size is refused and named, until the player
        // leaves it out.
        fs::create_dir_all(save.parent().unwrap()).unwrap();
        fs::write(save, [1; 12]).unwrap();
        let mut staged = stage_file(&Config::default(), dir.path(), rom)
            .unwrap_or_else(|refusal| panic!("{}", refusal.problem.summary));
        let problem = staged.unfit_save().expect("12 bytes are no save");
        assert!(problem.summary.contains(save.to_str().unwrap()));
        assert!(problem.detail.contains("found 12"));
        assert!(problem.detail.contains("8192"));
        staged.leave_unfit_save();
        assert!(staged.unfit_save().is_none());
    }

    #[test]
    fn a_colour_pack_beside_the_game_is_used_and_a_wrong_one_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        let stage = |config: &Config| {
            stage_file(config, dir.path(), vec![0; 0x400])
                .unwrap_or_else(|refusal| panic!("{}", refusal.problem.summary))
        };
        let notice = |staged: &Staged| match &staged.launch {
            Launch::Vb(start) => start.pack_notice(),
            _ => None,
        };
        let staged = stage(&config);
        assert!(staged.content.is_empty() && notice(&staged).is_none());

        // Version 1 without characters, which names no game.
        let pack = dir.path().join("cart.vbcp");
        fs::write(&pack, b"VBGOCP01\0\0\0\0").unwrap();
        let staged = stage(&config);
        assert!(notice(&staged).is_none());
        let [entry] = &staged.content[..] else {
            panic!("one pack");
        };
        assert_eq!((entry.kind, &*entry.value), (EntryKind::Pack, "cart.vbcp"));
        assert_eq!(entry.class, EnhancementClass::InformedPresentation);
        assert_eq!(entry.digests.len(), 1);
        config.options.insert(VB_PACKS_KEY.into(), "off".into());
        assert!(stage(&config).content.is_empty());

        fs::write(&pack, b"VBGOCP01").unwrap();
        assert!(notice(&stage(&config)).is_none(), "packs are off");
        config.options.insert(VB_PACKS_KEY.into(), "on".into());
        let staged = stage(&config);
        assert!(staged.content.is_empty());
        assert!(notice(&staged).unwrap().contains("cart.vbcp"));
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
