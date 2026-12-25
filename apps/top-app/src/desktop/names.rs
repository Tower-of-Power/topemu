// SPDX-License-Identifier: MPL-2.0
//! Which regional name the library shows for a game (ADR-0066 §2.14).

use top_runtime::{config::Config, launch::odyssey2::ODYSSEY2_MODEL_KEY};
use top_ui::game_list::{GameId, GameList, NameRegion, System};

use super::library_data::LocalGame;

/// The option "Use database names" in the library's settings.
const OPTION: &str = "database_names";

pub(super) fn enabled(config: &Config) -> bool {
    config
        .library_view
        .get(OPTION)
        .and_then(toml::Value::as_bool)
        .unwrap_or(true)
}

pub(super) fn set_enabled(config: &mut Config, enabled: bool) {
    config.library_view.insert(OPTION.into(), enabled.into());
}

/// The regions whose name counts for a game, the first one first, as its
/// family reads them from the settings stored under `key`. A family that gives
/// none keeps the titles it has.
pub(super) fn regions(system: System, config: &Config, key: &str) -> &'static [NameRegion] {
    match system {
        System::Odyssey2 => crate::launch::odyssey2::name_regions(config, key),
        _ => &[],
    }
}

/// Whether [`regions`] reads this setting.
pub(super) fn follows(setting: &str) -> bool {
    setting == ODYSSEY2_MODEL_KEY
}

/// Give a listed game what its file was read for: the hashes, and with them the
/// settings that decide its name.
pub(super) fn set_local(library: &mut GameList, config: &Config, id: GameId, local: &LocalGame) {
    library.set_cartridge_hashes(id, local.hashes, local.has_saves);
    if let Some(system) = library.tv_game(id).map(|game| game.catalogue_system) {
        library.set_name_regions(id, regions(system, config, &local.save_key));
    }
}
