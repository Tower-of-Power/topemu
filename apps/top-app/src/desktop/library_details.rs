// SPDX-License-Identifier: MPL-2.0
use std::{
    collections::VecDeque,
    fs,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
    thread,
};

use top_content::{Family, Source};
use top_runtime::{config::Config, input::InputProvider};
use top_ui::{
    game_list::{GameId, SidebarData, SidebarFacts},
    settings::DataFolder,
};

use super::{
    Desktop,
    console_memory::Memories,
    memory_cards::Place,
    slots::{Slot, timestamp},
};
use crate::folders::{Folders, GameFiles};

type Request = (GameId, SidebarData);

#[derive(Default)]
pub(super) struct Details {
    shown: Option<Request>,
    pending: Option<(Request, Receiver<SidebarFacts>)>,
    cache: VecDeque<(Request, Arc<SidebarFacts>)>,
}

impl Details {
    /// Board descriptions include translated names and the modules selected
    /// for the next start. Discard outstanding reads with the old settings.
    /// Returns whether the visible description also needs clearing.
    fn invalidate_boards(&mut self) -> bool {
        self.cache
            .retain(|((_, tab), _)| *tab != SidebarData::Board);
        if matches!(self.pending, Some(((_, SidebarData::Board), _))) {
            self.pending = None;
        }
        self.shown
            .take_if(|(_, tab)| *tab == SidebarData::Board)
            .is_some()
    }

    /// The packs of a listed variant, in the order they apply.
    pub fn variant(&self, id: GameId, index: usize) -> Option<Vec<PathBuf>> {
        let key = (id, SidebarData::Variants);
        let (_, facts) = self.cache.iter().find(|(cached, _)| *cached == key)?;
        let links = &facts.variants.get(index)?.links;
        Some(links.iter().map(|link| link.path.clone()).collect())
    }

    /// Where a listed pack from outside the Packs folder lies.
    pub fn added_pack(&self, id: GameId, index: usize) -> Option<PathBuf> {
        let key = (id, SidebarData::Variants);
        let (_, facts) = self.cache.iter().find(|(cached, _)| *cached == key)?;
        Some(facts.added_packs.get(index)?.path.clone())
    }
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn invalidate_library_boards(&mut self) {
        if self.library_data.details.invalidate_boards() {
            self.shell.library.clear_sidebar_facts();
        }
    }

    pub(super) fn invalidate_library_details(&mut self) {
        self.library_data.details = Details::default();
        self.shell.library.clear_sidebar_facts();
        // The selected game's track list is read again; the active album
        // keeps playing (UX-C4).
        self.soundtrack.forget_browse();
        self.shell.library.set_soundtrack(None);
    }

    pub(super) fn poll_library_details(&mut self) -> bool {
        let target = self.shell.library.details_request();
        let state = &mut self.library_data.details;
        if target.is_some() && target != state.shown {
            // The Packs folder may have changed since it was last listed.
            state
                .cache
                .retain(|((_, data), _)| *data != SidebarData::Variants);
        }
        if let Some((key, results)) = &state.pending {
            match results.try_recv() {
                Ok(facts) => {
                    // Keep the result even if the player has moved on. Bound
                    // decoded thumbnails retained in memory across selections.
                    if state.cache.len() == 32 {
                        state.cache.pop_front();
                    }
                    state.cache.push_back((*key, Arc::new(facts)));
                    state.pending = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => state.pending = None,
                Err(mpsc::TryRecvError::Empty) => (),
            }
        }
        let Some(key) = target.filter(|key| Some(*key) != state.shown) else {
            return false;
        };
        if let Some((_, facts)) = state.cache.iter().find(|(cached, _)| *cached == key) {
            self.shell.library.set_sidebar_facts(key, Arc::clone(facts));
            state.shown = Some(key);
            return true;
        }
        if state.pending.is_none() {
            self.read_library_details(key);
        }
        false
    }

    // Library row IDs and launch IDs are independent counters. Only the
    // save key associates a row with an already running game.
    pub(super) fn running_save_files(&self, tab: SidebarData, key: &str) -> Option<GameFiles> {
        let running = self.game.as_ref()?;
        if tab != SidebarData::Saves
            || running.key != key
            || !(running.family == Family::Jaguar || running.is_tdo() || running.has_mars_video())
        {
            return None;
        }
        let mut files = running.files.clone();
        for number in 1..=10 {
            let slot = top_ui::shell::SlotNumber::new(number).expect("ten slots");
            files.slots[slot.index()] = running.slot_path(slot);
        }
        Some(files)
    }

    fn read_library_details(&mut self, request: Request) {
        let (id, tab) = request;
        let Some(local) = self.library_data.local(id) else {
            return;
        };
        let Some(game) = self.library.game_of(id) else {
            return;
        };
        // Board detection reads the payload. Wait until this row has been scanned.
        if tab == SidebarData::Board && self.library.uses_saved_row(&game.source.path) {
            return;
        }
        // Disc rows have a disc classification and no cartridge family.
        let family = if tab == SidebarData::Saves
            && top_runtime::content_key::is_saturn_disc(&local.save_key)
        {
            Some(Family::Saturn)
        } else {
            game.family
        };
        let pbc = game.pbc;
        let source = game.source.clone();
        let title = source.title();
        // A deferred preference must not redirect the running game's slots.
        let running_files = self.running_save_files(tab, &local.save_key);
        let folders = self.folders.clone();
        let config = self.config.settings.clone();
        let locale = self.bridge.locale().clone();
        let wake = self.library_data.repaint.clone();
        let (send, results) = mpsc::channel();
        if thread::Builder::new()
            .name("library game details".into())
            .spawn(move || {
                let key = &local.save_key;
                let facts = match tab {
                    SidebarData::Board => SidebarFacts {
                        board: top_i18n::with_locale(&locale, || {
                            read_board(&config, key, family?, &source)
                        }),
                        ..SidebarFacts::default()
                    },
                    SidebarData::Saves => running_files
                        .or_else(|| save_files(&folders, &config, key, family, pbc, Some(&source)))
                        .map_or_else(SidebarFacts::default, |files| SidebarFacts {
                            console_memories: family
                                .and_then(|family| Memories::new(family, key, &folders, &config))
                                .map_or_else(Vec::new, |memories| memories.rows()),
                            memory_cards: family
                                .and_then(|family| {
                                    Place::new(family, key, title, &folders, &config)
                                })
                                .map_or_else(Vec::new, |place| place.rows(&config)),
                            ..read_saves(files)
                        }),
                    SidebarData::Variants => super::variants::read(
                        &config,
                        &source,
                        &folders.path(DataFolder::Packs, &config),
                        super::variants::added(&config, key),
                    ),
                };
                if send.send(facts).is_ok()
                    && let Some(wake) = wake
                {
                    wake();
                }
            })
            .is_ok()
        {
            self.library_data.details.pending = Some((request, results));
        }
    }

    pub(super) fn reveal_library_game(&mut self, id: GameId) -> std::io::Result<()> {
        let source = self
            .library
            .source_of(id)
            .or_else(|| self.recent_xband.get(&id));
        if let Some(source) = source {
            let path = source.path.clone();
            thread::Builder::new()
                .name("show library file".into())
                .spawn(move || {
                    if let Err(error) = crate::folders::reveal_screenshot(&path) {
                        super::say(&error.to_string());
                    }
                })?;
        }
        Ok(())
    }
}

fn read_saves(files: GameFiles) -> SidebarFacts {
    let save_ram = fs::metadata(&files.save)
        .ok()
        .filter(fs::Metadata::is_file)
        .map(|metadata| {
            let bytes = metadata.len();
            metadata.modified().map_or_else(
                |_| format!("{bytes} bytes"),
                |modified| format!("{bytes} bytes · {}", timestamp(modified)),
            )
        });
    let slots = files
        .slots
        .map(|path| Slot::read(&path).ok().flatten().map(Slot::sidebar));
    SidebarFacts {
        save_ram,
        slots,
        ..SidebarFacts::default()
    }
}

/// The save files of a library game, as the sidebar and the recent-saves
/// query find them. May list a directory; call it off the UI thread.
pub(super) fn save_files(
    folders: &Folders,
    config: &Config,
    key: &str,
    family: Option<Family>,
    pbc: bool,
    source: Option<&Source>,
) -> Option<GameFiles> {
    if top_runtime::content_key::is_saturn_disc(key) {
        return Some(crate::launch::family::library_files(
            folders,
            config,
            Family::Saturn,
            key,
            source,
        ));
    }
    if family == Some(Family::Jaguar) || crate::launch::jag::cd_game_key(key) {
        return crate::launch::jag::library_save_files(folders, config, key);
    }
    if family == Some(Family::S32x) || crate::launch::x32cd_game_key(key) {
        return crate::launch::mars_library_files(folders, config, key);
    }
    if crate::launch::tdo::game_key(key) {
        return crate::launch::tdo::library_save_files(folders, config, key);
    }
    match family {
        Some(
            family @ (Family::MasterSystem
            | Family::GameGear
            | Family::Sg1000
            | Family::Sc3000
            | Family::Snes),
        ) => Some(z80_files(folders, config, key, family, pbc)),
        Some(Family::GameBoy | Family::GameBoyColor) => {
            Some(crate::launch::gb::save_files(folders, config, key))
        }
        Some(Family::Lynx) => Some(crate::launch::lynx::save_files(folders, config, key)),
        Some(Family::Psx) => Some(crate::launch::psx::save_files(folders, config, key)),
        Some(Family::Dc) => Some(crate::launch::dc::save_files(folders, config, key)),
        Some(Family::Odyssey) => Some(crate::launch::odyssey::save_files(folders, config, key)),
        Some(Family::Channelf) => Some(crate::launch::channelf::save_files(folders, config, key)),
        Some(Family::N64) => Some(crate::launch::n64::save_files(folders, config, key)),
        Some(Family::Atari7800) => Some(crate::launch::a7800::save_files(folders, config, key)),
        Some(Family::Atari8Bit) => Some(crate::launch::a8::save_files(folders, config, key)),
        Some(Family::GameBoyAdvance) => Some(crate::launch::gba::save_files(folders, config, key)),
        Some(Family::PcEngine | Family::SuperGrafx) => {
            Some(crate::launch::pce::save_files(folders, config, key))
        }
        Some(Family::Nes) => Some(crate::launch::nes::save_files(folders, config, key)),
        Some(Family::Fds) => Some(crate::launch::nes::fds_save_files(folders, config, key)),
        None
        | Some(
            Family::MegaDrive
            | Family::S32x
            | Family::Atari2600
            | Family::Atari5200
            | Family::Jaguar
            | Family::NeoGeo
            | Family::NeoGeoCd
            | Family::Pcfx
            | Family::Tdo
            | Family::NeoGeoPocket
            | Family::NeoGeoPocketColor,
        ) => folders.library_save_files(config, key),
        Some(family) => Some(crate::launch::family::library_files(
            folders, config, family, key, source,
        )),
    }
}

fn read_board(config: &Config, key: &str, family: Family, source: &Source) -> Option<String> {
    let (bytes, _) = source.read_library_payload_bounded().ok()?;
    match family {
        Family::MegaDrive | Family::S32x => crate::cartridge_settings(config, key, family, &bytes)
            .board_in_use(&bytes, top_session::Format::Auto)
            .ok()
            .map(|board| {
                format!(
                    "{} · {}",
                    top_session::short_board(&board),
                    crate::launch::board_source(board.provenance).label(),
                )
            }),
        Family::GameBoy | Family::GameBoyColor => {
            Some(crate::launch::gb::cartridge_status(config, key, &bytes, source).0)
        }
        Family::Coleco => Some(crate::launch::coleco::cartridge_status(config, key, &bytes).0),
        Family::Lynx => Some(crate::launch::lynx::cartridge_status(config, key, &bytes).0),
        Family::Odyssey2 => Some(crate::family::odyssey2::library_board(config, key, &bytes)),
        Family::Jaguar => Some(crate::launch::jag::cartridge_status(config, key, &bytes, source).0),
        Family::Atari7800 => crate::launch::a7800::describe_board_short(config, key, &bytes),
        Family::GameBoyAdvance => {
            if crate::library::is_gsf_path(source.game_path()) {
                Some("GSF".into())
            } else {
                Some(crate::launch::gba::cartridge_status(config, key, &bytes).0)
            }
        }
        Family::PcEngine | Family::SuperGrafx => {
            crate::launch::pce::describe_board_short(config, key, &bytes)
        }
        Family::Snes => {
            if crate::library::is_spc_path(source.game_path()) {
                Some("SPC700".into())
            } else {
                crate::launch::snes::describe_board_short(source, &bytes)
            }
        }
        Family::Nes => {
            if crate::library::is_nsf_path(source.game_path()) {
                Some(
                    top_runtime::nes_nsf::NsfFile::parse(&bytes)
                        .map_or_else(|_| "NSF".into(), |file| file.metadata().board_summary()),
                )
            } else {
                crate::launch::nes::describe_board_short(config, key, &bytes)
            }
        }
        Family::Fds => crate::launch::nes::describe_fds_board_short(&bytes),
        _ => Some(
            crate::launch::sms_settings(family, config, key, &bytes)
                .ok()?
                .cartridge_board(bytes.len() as u64)
                .board
                .label()
                .to_owned(),
        ),
    }
}

fn z80_files(
    folders: &Folders,
    config: &Config,
    key: &str,
    family: Family,
    pbc: bool,
) -> GameFiles {
    let system = family.key();
    let saves = folders.path(DataFolder::Saves, config);
    let states = folders.path(DataFolder::States, config);
    let base = format!("{system}-{key}");
    let stem = if pbc {
        format!("pbc-{key}")
    } else {
        base.clone()
    };
    let prefix = format!("{base}-");
    let save = fs::read_dir(&saves)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            (name.to_str()?.starts_with(&prefix)
                && entry.path().extension()?.eq_ignore_ascii_case("srm"))
            .then(|| entry.path())
        })
        .min()
        .unwrap_or_else(|| saves.join(format!("{stem}.srm")));
    let slots: [PathBuf; 10] =
        std::array::from_fn(|i| states.join(format!("{stem}.slot{}.state", i + 1)));
    GameFiles {
        save,
        slots,
        notice: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saturn_disc_slots_use_the_launch_key_without_a_cartridge_family() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_owned());
        let config = Config::default();
        let key = top_runtime::content_key::saturn_disc([0xab; 32]);
        let files = save_files(&folders, &config, &key, None, false, None).unwrap();
        assert!(files.slots[0].ends_with(format!("{key}.slot1.state")));
        assert!(!top_runtime::content_key::is_saturn_disc(
            "saturn-disc-../invalid"
        ));
    }

    #[test]
    fn changing_the_console_discards_old_board_reads_and_keeps_other_tabs() {
        let board = (GameId(1), SidebarData::Board);
        let saves = (GameId(1), SidebarData::Saves);
        let (send, receive) = mpsc::channel();
        let mut details = Details {
            shown: Some(board),
            pending: Some(((GameId(2), SidebarData::Board), receive)),
            cache: [(board, Arc::default()), (saves, Arc::default())].into(),
        };
        assert!(details.invalidate_boards());
        assert!(send.send(SidebarFacts::default()).is_err());
        assert_eq!(details.cache.len(), 1);
        assert_eq!(details.cache[0].0, saves);
        assert!(details.shown.is_none());
        details.shown = Some(saves);
        assert!(!details.invalidate_boards());
        assert_eq!(details.shown, Some(saves));
    }
}
