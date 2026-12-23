// SPDX-License-Identifier: MPL-2.0
use std::{io, path::PathBuf, sync::mpsc, thread};

use toml::Value;
use top_runtime::{Command, config::Config, input};
use top_ui::{
    game_list::{
        BackdropChoice, Column, Game, GameId, LibraryStatus, LibraryView, MediaGame, Sort, System,
        TileSize, ViewMode,
    },
    shell::Audience,
};

use super::Desktop;
use crate::{
    library::{Listed, ListedDisc},
    pairing::{MODE1_BADGE, Mode1},
};

fn mode1_badge(
    game: &Listed,
    key: Option<&str>,
    pairings: &[(&str, Mode1)],
) -> Option<top_ui::game_list::DiscBadge> {
    if game.disc.is_some() {
        return None;
    }
    pairings
        .iter()
        .find(|(expected, _)| key == Some(*expected))
        .or_else(|| pairings.iter().find(|(_, pair)| pair.matches(&game.source)))
        .map(|(_, pair)| pair.badge())
}

fn system_label(disc: Option<ListedDisc>, game: &Listed, paired: bool) -> Option<String> {
    let label = match disc {
        Some(ListedDisc::MegaCd) => "Mega CD",
        Some(ListedDisc::X32Cd) => "32X CD",
        Some(ListedDisc::MegaLd) => crate::launch::mld::NAME,
        Some(ListedDisc::PceLd) => crate::launch::pceld::NAME,
        Some(ListedDisc::NeoGeoCd) => crate::launch::ngcd::NAME,
        Some(ListedDisc::Tdo) => "3DO",
        Some(ListedDisc::PcFx) => crate::launch::pcfx::NAME,
        Some(ListedDisc::PceCd) => top_content::DiscFamily::PceCd.label(),
        Some(ListedDisc::JaguarCd) => top_content::DiscFamily::JaguarCd.label(),
        _ if paired && game.family == Some(top_content::Family::S32x) => MODE1_BADGE,
        _ if game.pbc => top_content::PBC_LABEL,
        // The full names do not fit the list's chip; the sidebar keeps them.
        _ if game.family == Some(top_content::Family::NeoGeo) => "Neo Geo",
        _ if game.family == Some(top_content::Family::NeoGeoPocket) => "Pocket",
        _ if game.family == Some(top_content::Family::NeoGeoPocketColor) => "Pocket Color",
        _ if game.family == Some(top_content::Family::GameBoy) => "GB",
        _ if game.family == Some(top_content::Family::GameBoyColor) => "GBC",
        _ => top_runtime::content::family_label(game.family?),
    };
    Some(label.into())
}

/// The stored view, over the defaults of the stored audience (UX-A5): a
/// property the player never changed follows the audience, one they saved
/// stays as they left it.
pub(super) fn load(config: &Config) -> LibraryView {
    let table = &config.library_view;
    let mut view = LibraryView::for_audience(audience(config));
    if let Some(mode) = table.get("mode").and_then(Value::as_str) {
        view.mode = ViewMode::from_key(mode);
    }
    if let Some(tile) = table.get("tile").and_then(Value::as_str) {
        view.tile = TileSize::from_key(tile);
    }
    if let Some(toolbar) = table.get("toolbar").and_then(Value::as_bool) {
        view.toolbar = toolbar;
    }
    if let Some(toolbar) = table.get("toolbar_in_play").and_then(Value::as_bool) {
        view.toolbar_in_play = toolbar;
    }
    if let Some(open) = table.get("systems_open").and_then(Value::as_bool) {
        view.systems_open = open;
    }
    if let Some(open) = table.get("details_open").and_then(Value::as_bool) {
        view.details_open = open;
    }
    if let Some(width) = table
        .get("details_width")
        .and_then(Value::as_integer)
        .and_then(|width| u16::try_from(width).ok())
        .filter(|width| LibraryView::DETAILS_WIDTH_RANGE.contains(width))
    {
        view.details_width = width;
    }
    if let Some(system) = table
        .get("system")
        .and_then(Value::as_str)
        .and_then(System::from_key)
    {
        view.system = system;
    }
    view.performance = table
        .get("performance")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    view.cheats = table
        .get("cheats")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    for column in Column::ALL {
        let style = &mut view.columns[column as usize];
        let key = column.key();
        let property = |suffix| {
            table.get(&format!("{key}_{suffix}")).or_else(|| {
                (column == Column::System)
                    .then(|| table.get(&format!("type_{suffix}")))
                    .flatten()
            })
        };
        if let Some(width) = property("width")
            .and_then(Value::as_integer)
            .and_then(|n| u16::try_from(n).ok())
            .filter(|w| LibraryView::WIDTH_RANGE.contains(w))
        {
            style.width = width;
        }
        if let Some(visible) = property("visible").and_then(Value::as_bool) {
            style.visible = visible;
        }
    }
    if !view.columns.iter().any(|c| c.visible) {
        view.columns[Column::Title as usize].visible = true;
    }
    for (key, sort) in [
        ("sort", &mut view.all_sort),
        ("recent_sort", &mut view.recent_sort),
    ] {
        if let Some(text) = table.get(key).and_then(Value::as_str) {
            let descending = text.strip_prefix('-');
            let key = descending.unwrap_or(text);
            let key = if key == "type" {
                Column::System.key()
            } else {
                key
            };
            if let Some(column) = Column::ALL.into_iter().find(|c| c.key() == key) {
                *sort = Sort {
                    column,
                    descending: descending.is_some(),
                };
            }
        }
    }
    view
}

/// The config key of the interface's view (UX-A1), beside the other
/// presentation preferences.
pub(super) const AUDIENCE_KEY: &str = "audience";

/// The stored view, or Player when none is stored or the value is one this
/// build does not know.
pub(super) fn audience(config: &Config) -> Audience {
    config
        .library_view
        .get(AUDIENCE_KEY)
        .and_then(Value::as_str)
        .and_then(Audience::from_key)
        .unwrap_or_default()
}

/// Change only the edited properties, so a newer shell's columns and values survive.
pub(super) fn store(config: &mut Config, old: LibraryView, view: LibraryView) {
    let table = &mut config.library_view;
    if old.mode != view.mode {
        table.insert("mode".into(), view.mode.key().into());
    }
    if old.tile != view.tile {
        table.insert("tile".into(), view.tile.key().into());
    }
    if old.systems_open != view.systems_open {
        table.insert("systems_open".into(), view.systems_open.into());
    }
    if old.details_open != view.details_open {
        table.insert("details_open".into(), view.details_open.into());
    }
    if old.details_width != view.details_width {
        table.insert("details_width".into(), i64::from(view.details_width).into());
    }
    if old.system != view.system {
        table.insert("system".into(), view.system.info().key.into());
    }
    if old.performance != view.performance {
        table.insert("performance".into(), view.performance.into());
    }
    if old.cheats != view.cheats {
        table.insert("cheats".into(), view.cheats.into());
    }
    for (legacy, current) in [
        ("type_width", "system_width"),
        ("type_visible", "system_visible"),
    ] {
        if let Some(value) = table.remove(legacy) {
            table.entry(current.to_owned()).or_insert(value);
        }
    }
    if old.toolbar != view.toolbar {
        table.insert("toolbar".into(), view.toolbar.into());
    }
    if old.toolbar_in_play != view.toolbar_in_play {
        table.insert("toolbar_in_play".into(), view.toolbar_in_play.into());
    }
    for column in Column::ALL {
        let key = column.key();
        let before = old.columns[column as usize];
        let after = view.columns[column as usize];
        if before.width != after.width {
            table.insert(format!("{key}_width"), i64::from(after.width).into());
        }
        if before.visible != after.visible {
            table.insert(format!("{key}_visible"), after.visible.into());
        }
    }
    for (key, before, after) in [
        ("sort", old.all_sort, view.all_sort),
        ("recent_sort", old.recent_sort, view.recent_sort),
    ] {
        let legacy = matches!(
            table.get(key).and_then(Value::as_str),
            Some("type" | "-type")
        );
        if before != after || legacy {
            let sign = if after.descending { "-" } else { "" };
            table.insert(key.into(), format!("{sign}{}", after.column.key()).into());
        }
    }
}

fn catalogue_system(family: Option<top_content::Family>, pbc: bool) -> System {
    use top_content::Family;
    match (family, pbc) {
        (_, true) | (Some(Family::MasterSystem), false) => System::MasterSystem,
        (Some(Family::MegaDrive), false) => System::MegaDrive,
        (Some(Family::S32x), false) => System::S32x,
        (Some(Family::GameGear), false) => System::GameGear,
        (Some(Family::Sg1000), false) => System::Sg1000,
        (Some(Family::Sc3000), false) => System::Sc3000,
        (Some(Family::Atari2600), false) => System::Atari2600,
        (Some(Family::Atari7800), false) => System::Atari7800,
        (Some(Family::Atari5200), false) => System::Atari5200,
        (Some(Family::Atari8Bit), false) => System::Atari8Bit,
        (Some(Family::Jaguar), false) => System::Jaguar,
        (Some(Family::NeoGeo), false) => System::NeoGeo,
        (Some(Family::NeoGeoCd), false) => System::NeoGeoCd,
        (Some(Family::NeoGeoPocket), false) => System::NeoGeoPocket,
        (Some(Family::NeoGeoPocketColor), false) => System::NeoGeoPocketColor,
        (Some(Family::GameBoy), false) => System::GameBoy,
        (Some(Family::GameBoyColor), false) => System::GameBoyColor,
        (Some(Family::Nes), false) => System::Nes,
        (Some(Family::Fds), false) => System::Fds,
        (Some(Family::Snes), false) => System::Snes,
        (Some(Family::Lynx), false) => System::Lynx,
        (Some(Family::PcEngine), false) => System::PcEngine,
        (Some(Family::SuperGrafx), false) => System::SuperGrafx,
        (Some(Family::GameBoyAdvance), false) => System::Gba,
        (None, false) => System::Unidentified,
    }
}

pub(super) struct PendingSettings {
    opener: top_ui::Response,
    id: GameId,
    result: mpsc::Receiver<io::Result<(crate::launch::GameConsole, top_content::Source)>>,
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn library_cache_path(&self) -> PathBuf {
        self.folders
            .path(top_ui::settings::DataFolder::Root, &self.config.settings)
            .join("Cache/library.json")
    }

    pub(super) fn restore_library(&mut self) {
        self.library = crate::library::Scanner::load(
            self.library_cache_path(),
            &self.config.settings.content_paths,
        );
        let uncovered: Vec<_> = self
            .config
            .settings
            .content_paths
            .iter()
            .filter(|root| !self.library.covered(root))
            .cloned()
            .collect();
        self.library_scan_finished();
        self.publish_library();
        if !uncovered.is_empty() {
            self.scan_folders(uncovered);
        }
    }

    pub(super) fn scan(&mut self) {
        self.scan_folders(self.config.settings.content_paths.clone());
    }

    pub(super) fn scan_folders(&mut self, folders: Vec<PathBuf>) {
        if let Err(error) = self.library.enqueue(
            folders,
            crate::pairing::Overrides::from_config(&self.config.settings),
            crate::pairing::Overrides::indexed(
                &self.config.settings,
                top_runtime::content::CARTRIDGE_SYSTEM,
                top_runtime::content::CARTRIDGE_SYSTEM_PREFIX,
            ),
        ) {
            self.report(error);
        }
        self.publish_library_status();
    }

    pub(super) fn refresh_library(&mut self) {
        if !self.library.scanning() {
            self.disc_reports.clear();
            if let Some(game) = &self.game
                && let Some(cd) = &game.cd
            {
                self.disc_reports.insert(game.source.clone(), cd.badge());
            }
            self.folder_note = None;
            self.scan();
            self.publish_library();
        }
    }

    /// Marks or unmarks a library game as a favourite (UX-D2).
    pub(super) fn toggle_favourite(&mut self, id: GameId) {
        let Some(source) = self.library.source_of(id).cloned() else {
            return;
        };
        self.library_meta.toggle_favourite(&source);
        self.publish_library();
    }

    #[allow(clippy::too_many_lines)] // Collects catalogue, hashes, saves, and metadata.
    pub(super) fn publish_library(&mut self) {
        let mut report_names = std::collections::HashMap::new();
        let logging = self.config.settings.save_diagnostic_logs;
        let current_log = self.game.as_ref().and_then(super::Running::report_log);
        let pairings = Mode1::entries(&self.config.settings).collect::<Vec<_>>();
        let mut recent: std::collections::BTreeMap<_, _> =
            super::xband::recent(&self.config.settings)
                .map(|(source, family, played)| (source, (family, played)))
                .collect();
        let now = super::library_meta::now();
        let mut games: Vec<_> = self
            .library
            .listed()
            .into_iter()
            .map(|(id, game)| {
                if logging
                    && let Some(name) = self.report_logs.filename(id, &game.source, current_log)
                {
                    report_names.insert(id, name);
                }
                let disc = game.resolved_disc(&self.config.settings);
                let local = self.library_data.local(id);
                let badge = mode1_badge(
                    game,
                    local.as_ref().map(|local| local.save_key.as_ref()),
                    &pairings,
                );
                let paired = badge.is_some();
                let meta = self.library_meta.observe(&game.source, now);
                let mut details = game.details.clone();
                details.file = Some(game.source.path.display().to_string());
                details.disc = badge
                    .or_else(|| self.disc_reports.get(&game.source).cloned())
                    .or(details.disc);
                details.disc_target = (game.disc == Some(ListedDisc::MegaCd))
                    .then(|| crate::disc_target::choice(&game.disc_members, &self.config.settings));
                Game {
                    id,
                    title: game.title(),
                    system: system_label(disc, game, paired),
                    details,
                    sha1: local.map(|local| local.hashes.sha1),
                    catalogue_system: match disc {
                        Some(ListedDisc::MegaCd) => System::MegaCd,
                        Some(ListedDisc::X32Cd) => System::X32Cd,
                        Some(ListedDisc::MegaLd) => System::MegaLd,
                        Some(ListedDisc::PceLd) => System::PcEngineLd,
                        Some(ListedDisc::NeoGeoCd) => System::NeoGeoCd,
                        Some(ListedDisc::Tdo) => System::Tdo,
                        Some(ListedDisc::PceCd) => System::PcEngineCd,
                        Some(ListedDisc::PcFx) => System::PcFx,
                        Some(ListedDisc::JaguarCd) => System::JaguarCd,
                        Some(ListedDisc::Ambiguous) => System::Unidentified,
                        None => catalogue_system(game.family, game.pbc),
                    },
                    size_bytes: Some(game.size),
                    region: game.region.clone(),
                    date_added: meta.added,
                    favourite: meta.favourite,
                    last_played: recent
                        .remove(&game.source)
                        .map(|(_, played)| played)
                        .or_else(|| meta.played.and_then(super::library_meta::last_played)),
                }
            })
            .collect();
        self.recent_xband.clear();
        for (source, (family, played)) in recent {
            let id = self.library.id_for(&source);
            if logging && let Some(name) = self.report_logs.filename(id, &source, current_log) {
                report_names.insert(id, name);
            }
            let missing = !self
                .library
                .saved_path_exists(&source.path)
                .unwrap_or_else(|| source.path.is_file());
            let title = source.title();
            games.push(Game {
                id,
                title: if missing {
                    format!("{title} (file missing)")
                } else {
                    title
                },
                details: top_ui::game_list::CartridgeDetails {
                    xband: true,
                    file: Some(source.path.display().to_string()),
                    recent_only: true,
                    missing,
                    ..Default::default()
                },
                sha1: None,
                system: Some(top_runtime::content::family_label(family).into()),
                catalogue_system: catalogue_system(Some(family), false),
                size_bytes: None,
                region: None,
                date_added: None,
                favourite: false,
                last_played: Some(played),
            });
            self.recent_xband.insert(id, source);
        }
        if !self.library.scanning() {
            self.library_meta.settle();
        }
        if let Err(error) = self.library_meta.flush() {
            self.report(format_args!(
                "Could not save the library's favourites and dates. {error}"
            ));
        }
        self.shell.library.set_report_logs(report_names);
        self.shell.library.set_games(games);
        for (id, _) in self.library.listed() {
            if let Some(local) = self.library_data.local(id) {
                self.shell
                    .library
                    .set_cartridge_hashes(id, local.hashes, local.has_saves);
            }
        }
        self.publish_library_status();
    }

    pub(super) fn publish_library_status(&mut self) {
        self.shell.library.set_scan_progress(self.library.status());
        self.shell.library.set_status(LibraryStatus {
            folders: self.config.settings.content_paths.len(),
            scanning: self.library.scanning(),
        });
    }
    pub(super) fn set_disc_target(
        &mut self,
        id: GameId,
        choice: top_ui::game_list::DiscTargetChoice,
    ) -> io::Result<()> {
        let Some(game) = self
            .library
            .game_of(id)
            .filter(|game| game.disc == Some(ListedDisc::MegaCd))
        else {
            return Ok(());
        };
        let source = game.source.clone();
        self.save_disc_target(&source, choice)
    }

    pub(super) fn save_disc_target(
        &mut self,
        source: &top_content::Source,
        choice: top_ui::game_list::DiscTargetChoice,
    ) -> io::Result<()> {
        let paths = top_runtime::mdcd::disc_set_paths(&source.path)?;
        let previous = self.config.settings.game_options.clone();
        for path in paths {
            crate::disc_target::Member::new(&path, None)
                .set_choice(&mut self.config.settings, choice);
        }
        if let Err(error) = self.config.save() {
            self.config.settings.game_options = previous;
            return Err(error);
        }
        self.invalidate_library_details();
        self.publish_library();
        Ok(())
    }

    #[allow(clippy::too_many_lines)] // One settings key per kind of entry.
    pub(super) fn open_library_settings(&mut self, id: GameId, opener: &top_ui::Response) {
        self.library_settings = None;
        let Some(game) = self.library.game_of(id) else {
            return;
        };
        let source = game.source.clone();
        let disc = game.disc;
        let regional = disc.is_none()
            && matches!(
                game.family,
                Some(top_content::Family::Md | top_content::Family::X32)
            );
        if let Some(key) = self
            .game
            .as_ref()
            .filter(|game| game.source == source)
            .map(|game| game.key.clone())
            .or_else(|| {
                if self.library.uses_saved_row(&source.path) {
                    return None;
                }
                self.library_data
                    .local(id)
                    .map(|game| game.save_key.to_string())
                    // The worker reads the region the header declares.
                    .filter(|key| !regional || self.consoles.contains_key(key))
            })
        {
            self.show_library_settings(opener, id, key, source);
            return;
        }
        if disc == Some(ListedDisc::Ambiguous) {
            self.report("Play this disc to choose its system, then open Game settings.");
            return;
        }
        let folders = self.folders.clone();
        let config = self.config.settings.clone();
        let wake = self.frame_wake.clone();
        let (send, result) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("library game settings".into())
            .spawn(move || {
                let mut region = None;
                let settings = match disc {
                    Some(ListedDisc::MegaCd | ListedDisc::X32Cd) => {
                        let result = crate::launch::sega_disc_console(&config, &folders, &source)
                            .map(|console| (console, source));
                        let _ = send.send(result);
                        if let Some(wake) = wake {
                            wake();
                        }
                        return;
                    }
                    Some(ListedDisc::NeoGeoCd | ListedDisc::Tdo | ListedDisc::JaguarCd) => {
                        crate::launch::ngcd::probe(
                            &source.path,
                            &top_content::ImportOptions::new(),
                            &crate::launch::ngcd::stream_options(&folders, &config),
                        )
                        .map(|probe| {
                            let key = match disc {
                                Some(ListedDisc::Tdo) => crate::launch::tdo::disc_key(&probe.disc),
                                Some(ListedDisc::JaguarCd) => {
                                    crate::launch::jag::disc_key(&probe.disc)
                                }
                                _ => probe.key(),
                            };
                            (key, source)
                        })
                        .map_err(io::Error::other)
                    }
                    // Settings open without the System Card the start needs.
                    Some(ListedDisc::PceCd) => {
                        let streaming = crate::launch::ngcd::stream_options(&folders, &config);
                        crate::launch::ngcd::probe(
                            &source.path,
                            &top_content::ImportOptions::new(),
                            &streaming,
                        )
                        .and_then(|probe| {
                            crate::launch::pcecd::disc_key(
                                &probe.disc,
                                streaming.cache_dir.as_deref(),
                            )
                        })
                        .map(|key| (key, source))
                        .map_err(io::Error::other)
                    }
                    Some(ListedDisc::PcFx) if crate::launch::pcfx::is_huexe(&source.path) => {
                        crate::launch::pcfx::huexe_key(&source.path).map(|key| (key, source))
                    }
                    Some(ListedDisc::PcFx) => {
                        // A playlist is keyed by the disc it boots.
                        if crate::disc_target::is_playlist(&source.path) {
                            top_content::read_disc_playlist(&source.path).and_then(|members| {
                                members
                                    .into_iter()
                                    .next()
                                    .ok_or_else(|| io::ErrorKind::NotFound.into())
                            })
                        } else {
                            Ok(source.path.clone())
                        }
                        .and_then(|path| {
                            crate::launch::ngcd::probe(
                                &path,
                                &top_content::ImportOptions::new(),
                                &crate::launch::ngcd::stream_options(&folders, &config),
                            )
                            .map_err(io::Error::other)
                        })
                        .map(|probe| (crate::launch::pcfx::disc_key(&probe.disc), source))
                    }
                    Some(ListedDisc::PceLd) => {
                        crate::launch::pceld::key_at(&source.path).map(|key| (key, source))
                    }
                    Some(ListedDisc::MegaLd) => {
                        crate::launch::mld::game_key(&source.path).map(|key| (key, source))
                    }
                    Some(ListedDisc::Ambiguous) => {
                        unreachable!("checked before spawning")
                    }
                    None => crate::launch::read(&source).map(|(bytes, source)| {
                        region = Some(
                            top_content::cartridge_region(&bytes, bytes.len() as u64)
                                .unwrap_or(top_session::CdRegion::Usa),
                        );
                        (crate::game_key(&bytes), source)
                    }),
                };
                let settings = settings.map(|(key, source)| {
                    let console = crate::launch::GameConsole {
                        key,
                        machine_key: None,
                        region,
                        cd: false,
                    };
                    (console, source)
                });
                if send.send(settings).is_ok()
                    && let Some(wake) = wake
                {
                    wake();
                }
            });
        match worker {
            Ok(_) => {
                self.library_settings = Some(PendingSettings {
                    opener: opener.clone(),
                    id,
                    result,
                });
            }
            Err(error) => self.report(error),
        }
    }

    pub(super) fn poll_library_settings(&mut self) -> bool {
        let Some(pending) = &self.library_settings else {
            return false;
        };
        let result = match pending.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => Err(io::Error::other(
                "Game settings worker stopped unexpectedly.",
            )),
        };
        let pending = self.library_settings.take().unwrap();
        match result {
            Ok((console, source)) if self.library.source_of(pending.id) == Some(&source) => {
                let key = console.key.clone();
                self.consoles.insert(key.clone(), console);
                self.show_library_settings(&pending.opener, pending.id, key, source);
            }
            Ok(_) => {}
            Err(error) => self.report(error),
        }
        true
    }

    fn show_library_settings(
        &mut self,
        opener: &top_ui::Response,
        id: GameId,
        key: String,
        source: top_content::Source,
    ) {
        let title = self
            .library
            .game_of(id)
            .map_or_else(|| source.title(), crate::library::Listed::title);
        self.settings_window.open_game(opener, key.clone(), title);
        self.known.insert(key, source);
    }

    /// Switch the interface between the Player and Developer views and
    /// store the choice. Leaving Developer closes the developer windows, so
    /// nothing the Player view cannot reach stays open.
    pub(super) fn set_audience(&mut self, audience: Audience) {
        if audience == self.audience {
            return;
        }
        // Keep the player's explicit view choices before the defaults move.
        self.save_library_view();
        self.audience = audience;
        if !audience.is_developer() {
            let _ = self.stop_jag_capture();
            self.show_debugger = false;
            self.events.open = false;
            self.debugger.close_memory_windows();
            self.debugger.close_console();
            // A performance recording has no control in the Player view:
            // finish it the way its own button does, so it is still saved.
            self.stop_recording();
            if self.vdp_viewers.any_open() {
                self.vdp_viewers.close_all();
            }
            if let Some(game) = &mut self.game {
                game.refresh = true;
            }
        }
        self.config
            .settings
            .library_view
            .insert(AUDIENCE_KEY.into(), audience.key().into());
        // The properties the player never set follow the new audience's
        // defaults (UX-A5); the saved ones stay.
        let view = load(&self.config.settings);
        self.shell.library.view = view;
        self.saved_view = view;
        self.save_config();
    }

    /// Store the backdrop the player chose in the picture viewer (UX-C3).
    /// The library already shows it; this keeps it for the next session.
    pub(super) fn set_library_backdrop(&mut self, id: GameId, choice: BackdropChoice) {
        let Some(game) = self.shell.library.media_game(id) else {
            return;
        };
        if store_library_backdrop(&mut self.config.settings, game, choice) {
            self.save_config();
        }
    }

    /// Whether the library or Recently played lists this file, so a
    /// launch-failure dialog can offer to remove it (UX-A5).
    pub(super) fn lists_source(&mut self, source: &top_content::Source) -> bool {
        self.recent_xband.values().any(|recent| recent == source)
            || self
                .library
                .listed()
                .iter()
                .any(|(_, game)| game.source == *source)
    }

    /// Drop a missing file's entry: a recent XBAND file leaves Recently
    /// played, a scanned file leaves the library now rather than at the
    /// next rescan (UX-A5).
    pub(super) fn remove_missing_file(&mut self, source: &top_content::Source) {
        if let Some(id) = self
            .recent_xband
            .iter()
            .find(|(_, recent)| *recent == source)
            .map(|(id, _)| *id)
        {
            self.remove_xband_recent(id);
            return;
        }
        if self.library.forget_file(&source.path) {
            // A scanned XBAND modem may also be remembered as recently
            // played; clear that too, or it comes back as a recent-only
            // "(file missing)" row.
            self.forget_xband_recent(source);
            self.publish_library();
        }
    }

    pub(super) fn save_library_view(&mut self) {
        let view = self.shell.library.view;
        if view != self.saved_view {
            if self.saved_view.performance != view.performance
                && let Some(game) = &mut self.game
            {
                self.performance = view.performance.then(Default::default);
                if let Err(error) = game.core.send(Command::Performance(view.performance)) {
                    self.report(error);
                }
            }
            let before = self.saved_view;
            store(&mut self.config.settings, before, view);
            self.saved_view = view;
            if view
                == (LibraryView {
                    system: view.system,
                    details_width: view.details_width,
                    ..before
                })
            {
                self.defer_config_save();
            } else {
                self.save_config();
            }
        }
    }
    /// Start the game the player selected, including its archive
    /// member when listed. An ID that disappeared during a rescan, or a
    /// recent XBAND file that is gone, says so in the launch dialog.
    pub(super) fn launch(&mut self, id: GameId) {
        let Some(source) = self
            .library
            .source_of(id)
            .or_else(|| self.recent_xband.get(&id))
            .cloned()
        else {
            let problem = crate::load_error::Problem::not_in_library();
            self.log_launch(format_args!(
                "Launch failed: library entry {} kind={} stage=library: {} ({})",
                id.0,
                problem.log_kind(),
                problem.summary,
                problem.detail
            ));
            self.dialog = Some(super::Dialog::launch_failure(super::LaunchFailure {
                game: None,
                problem,
                mega_cd_note: false,
            }));
            return;
        };
        if self.recent_xband.contains_key(&id) && !source.path.is_file() {
            let missing = io::Error::new(
                io::ErrorKind::NotFound,
                format!("{}: file not found", source.path.display()),
            );
            self.refuse(&source, None, crate::load_error::unreadable(&missing));
            return;
        }
        if crate::library::is_music_path(&source.path) {
            self.shell.library.open_soundtrack(id);
            return;
        }
        self.request_library(id, &source);
    }
}

/// Writes a game's backdrop into `[library_view.backdrops]`. Returns
/// whether the stored value changed, so an unchanged choice is not saved.
fn store_library_backdrop(config: &mut Config, game: MediaGame, choice: BackdropChoice) -> bool {
    if super::visual::backdrop(config, game) == choice {
        return false;
    }
    super::visual::store_backdrop(config, game, choice);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch::tests::Scratch;
    use top_runtime::config::ConfigFile;

    /// The library lists a Power Base Converter cartridge under this label;
    /// its cover and badge are the Master System's.
    #[test]
    fn a_pbc_listing_draws_as_master_system() {
        let mark = top_ui::game_list::cover::system_mark;
        assert_eq!(mark(top_content::PBC_LABEL), mark("Master System"));
    }

    #[test]
    fn library_family_and_pbc_assign_catalogue_systems() {
        use top_content::Family;
        for (family, system) in [
            (Family::MegaDrive, System::MegaDrive),
            (Family::MasterSystem, System::MasterSystem),
            (Family::GameGear, System::GameGear),
            (Family::S32x, System::S32x),
            (Family::Sg1000, System::Sg1000),
            (Family::Sc3000, System::Sc3000),
        ] {
            assert_eq!(catalogue_system(Some(family), false), system);
        }
        assert_eq!(
            catalogue_system(Some(Family::MegaDrive), true),
            System::MasterSystem
        );
        assert_eq!(catalogue_system(None, false), System::Unidentified);
    }

    #[test]
    fn old_type_preferences_migrate_to_system() {
        let root = Scratch::new("library-view-migration");
        let path = root.0.join("config.toml");
        std::fs::write(
            &path,
            "[library_view]\ntype_width = 77\ntype_visible = false\nsort = '-type'\nrecent_sort = 'type'\n",
        )
        .unwrap();
        let mut file = ConfigFile::open(path.clone()).unwrap();
        let view = load(&file.settings);
        assert_eq!(view.columns[Column::System as usize].width, 77);
        assert!(!view.columns[Column::System as usize].visible);
        assert_eq!(
            view.all_sort,
            Sort {
                column: Column::System,
                descending: true
            }
        );
        assert_eq!(
            view.recent_sort,
            Sort {
                column: Column::System,
                descending: false
            }
        );
        assert!(!view.columns[Column::HeaderName as usize].visible);
        assert!(view.systems_open);
        assert_eq!(view.system, System::All);
        let mut edited = view;
        edited.toggle(Column::HeaderName);
        store(&mut file.settings, view, edited);
        file.save().unwrap();
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(!written.contains("type"));
        let reopened = ConfigFile::open(path).unwrap();
        let table = &reopened.settings.library_view;
        assert_eq!(table["sort"].as_str(), Some("-system"));
        assert_eq!(table["recent_sort"].as_str(), Some("system"));
        assert_eq!(load(&reopened.settings), edited);
    }

    /// UX-C3: "Set as backdrop" writes `[library_view.backdrops]`, the
    /// saved file reads back the same choice, and the library is seeded
    /// from it on the next start.
    #[test]
    fn set_as_backdrop_persists_in_the_library_view_table() {
        use top_ui::game_list::MediaSlot;
        let root = Scratch::new("library-backdrop");
        let path = root.0.join("config.toml");
        std::fs::write(&path, "[library_view]\nmode = 'grid'\n").unwrap();
        let game = MediaGame {
            system: "md",
            sha1: [0x5a; 20],
        };
        let shot = BackdropChoice::Slot(MediaSlot::Screenshot(3));
        let mut file = ConfigFile::open(path.clone()).unwrap();
        assert!(store_library_backdrop(&mut file.settings, game, shot));
        assert!(!store_library_backdrop(&mut file.settings, game, shot));
        file.save().unwrap();
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(written.contains("backdrops"), "{written}");
        assert!(written.contains(&"5a".repeat(20)), "{written}");
        assert!(written.contains("shot-3"), "{written}");
        let mut reopened = ConfigFile::open(path.clone()).unwrap();
        // Other library_view keys are kept.
        assert_eq!(load(&reopened.settings).mode, ViewMode::Grid);
        assert_eq!(
            super::super::visual::backdrop(&reopened.settings, game),
            shot
        );
        let mut list = top_ui::game_list::GameList::default();
        list.set_backdrops(super::super::visual::backdrops(&reopened.settings));
        list.set_games([Game {
            id: GameId(7),
            title: "Backdrop".into(),
            system: Some("Mega Drive".into()),
            catalogue_system: System::MegaDrive,
            details: top_ui::game_list::CartridgeDetails::default(),
            sha1: Some([0x5a; 20]),
            region: None,
            size_bytes: None,
            date_added: None,
            favourite: false,
            last_played: None,
        }]);
        assert_eq!(list.media_game(GameId(7)), Some(game));
        assert_eq!(list.backdrop(GameId(7)), shot);
        // Back to the default removes the entry and the empty table.
        assert!(store_library_backdrop(
            &mut reopened.settings,
            game,
            BackdropChoice::Default
        ));
        reopened.save().unwrap();
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(!written.contains("backdrops"), "{written}");
    }

    #[test]
    fn library_mode_falls_back_to_table_for_unavailable_modes() {
        let mut config = Config::default();
        for key in ["table", "future-view"] {
            config.library_view.insert("mode".into(), key.into());
            assert_eq!(load(&config).mode, ViewMode::Table);
        }
    }

    /// UX-A5: a fresh library opens on covers for players and on the
    /// table for developers; a saved choice wins over either default.
    #[test]
    fn library_defaults_follow_the_audience_until_the_player_chooses() {
        let mut config = Config::default();
        let player = load(&config);
        assert_eq!(player.mode, ViewMode::Grid);
        assert!(!player.columns[Column::Size as usize].visible);
        assert!(!player.columns[Column::HeaderName as usize].visible);

        config
            .library_view
            .insert(AUDIENCE_KEY.into(), Audience::Developer.key().into());
        let developer = load(&config);
        assert_eq!(developer.mode, ViewMode::Table);
        assert!(developer.columns[Column::Size as usize].visible);
        assert!(developer.columns[Column::HeaderName as usize].visible);

        // A Player who chose the List and showed Size keeps both.
        config
            .library_view
            .insert(AUDIENCE_KEY.into(), Audience::Player.key().into());
        let mut chosen = LibraryView {
            mode: ViewMode::List,
            ..player
        };
        chosen.toggle(Column::Size);
        store(&mut config, player, chosen);
        assert_eq!(load(&config), chosen);
        // The same choices survive a switch to the Developer view, while
        // Header name, never set, follows the new default.
        config
            .library_view
            .insert(AUDIENCE_KEY.into(), Audience::Developer.key().into());
        let switched = load(&config);
        assert_eq!(switched.mode, ViewMode::List);
        assert!(switched.columns[Column::Size as usize].visible);
        assert!(switched.columns[Column::HeaderName as usize].visible);
    }

    #[test]
    fn library_grid_preferences_round_trip() {
        let root = Scratch::new("library-grid-view");
        let path = root.0.join("config.toml");
        let mut file = ConfigFile::open(path.clone()).unwrap();
        let initial = load(&file.settings);
        assert_eq!(initial.tile, TileSize::Medium);
        let grid = LibraryView {
            mode: ViewMode::Grid,
            tile: TileSize::Large,
            ..initial
        };
        store(&mut file.settings, initial, grid);
        file.save().unwrap();
        let reopened = ConfigFile::open(path).unwrap();
        assert_eq!(load(&reopened.settings), grid);
    }

    #[test]
    fn library_preferences_survive_reopening_the_file() {
        let root = Scratch::new("library-view");
        let path = root.0.join("config.toml");
        let source = "# library\nfuture = 7\n[library_view]\nother = ['future'] # keep\ncode_visible = true\nyear_visible = true\npublisher_visible = true\nsort = '-publisher'\n";
        std::fs::write(&path, source).unwrap();
        let mut file = ConfigFile::open(path.clone()).unwrap();
        let old = load(&file.settings);
        // No audience stored: the Player view's Grid (UX-A5).
        assert_eq!(old.mode, ViewMode::Grid);
        assert_eq!(old.all_sort.column, Column::Title);
        let mut view = old;
        view.mode = ViewMode::List;
        view.toggle(Column::Region);
        view.toolbar = false;
        // Never asked for: quiet play (#2120).
        assert!(!old.toolbar_in_play);
        view.toolbar_in_play = true;
        view.systems_open = false;
        view.system = System::GameGear;
        view.performance = true;
        view.columns[Column::Title as usize].width = 210;
        view.all_sort = Sort {
            column: Column::Region,
            descending: true,
        };
        store(&mut file.settings, old, view);
        file.save().unwrap();
        drop(file);
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(written.contains("other = ['future'] # keep"));
        assert!(written.contains("future = 7"));
        assert!(written.contains("sega.gg"));
        assert_eq!(
            ConfigFile::open(path.clone())
                .unwrap()
                .settings
                .library_view["mode"]
                .as_str(),
            Some("list")
        );
        assert_eq!(load(&ConfigFile::open(path).unwrap().settings), view);
    }
}
