// SPDX-License-Identifier: MPL-2.0
//! What only a desktop has for a declared family: pages, words and slots
//! (ADR-0064 §2.5). Everything has a default, so a family with nothing to add
//! has no file here. A file has the name of the declaration in `top-families`
//! and a `pub(crate) static DESKTOP: &dyn FamilyDesktop`; the build script
//! collects it. How it starts is in `top_runtime::family`.

use top_content::{Family, firmware::Slot as FirmwareSlot};
use top_host_api::{OptionCategory, OptionDef, achievements::AchievementConsole};
use top_i18n::LocaleSnapshot;
use top_runtime::{
    config::Config,
    start::{Content, StartError},
};
use top_ui::game_list::NameRegion;

use crate::attached::Slot;

include!(concat!(env!("OUT_DIR"), "/family.rs"));

pub(crate) trait FamilyDesktop: Sync {
    /// Sort the settings into pages and give them longer texts.
    fn arrange(&self, rows: Vec<OptionDef>) -> (Vec<OptionCategory>, Vec<OptionDef>) {
        one_page(rows)
    }

    /// The places for a medium that the player adds, in the order of the
    /// machine (ADR-0066 §2.8). The entry's own medium is not among them.
    fn slots(&self) -> &'static [Slot] {
        &[]
    }

    /// The line about the medium, and whether it states a problem.
    fn medium_line(
        &self,
        _config: &Config,
        _key: &str,
        _content: &Content,
    ) -> Option<(String, bool)> {
        None
    }

    /// Firmware rows to leave out of the BIOS page: those of an optional
    /// module that no game has.
    fn unused_firmware(&self, _config: &Config) -> &'static [FirmwareSlot] {
        &[]
    }

    /// The console of its achievement sets, if there is a map of its memory.
    fn achievements(&self) -> Option<AchievementConsole> {
        None
    }

    /// The regions whose name counts for a game, the first one first
    /// (ADR-0066 §2.14).
    fn name_regions(&self, _config: &Config, _key: &str) -> &'static [NameRegion] {
        &[]
    }

    /// Words of the family for a failure. `None` is the error's own text.
    fn problem(&self, _error: &StartError, _locale: &LocaleSnapshot) -> Option<String> {
        None
    }
}

struct Plain;

impl FamilyDesktop for Plain {}

pub(crate) fn of(family: Family) -> &'static dyn FamilyDesktop {
    let row = FAMILIES.iter().find(|(row, _)| *row == family);
    row.map_or(&Plain, |(_, desktop)| *desktop)
}

/// See [`FamilyDesktop::unused_firmware`].
pub(crate) fn unused_firmware(config: &Config) -> Vec<FirmwareSlot> {
    let rows = FAMILIES.iter();
    rows.flat_map(|(_, desktop)| desktop.unused_firmware(config))
        .copied()
        .collect()
}

/// The settings page of a family that starts through `top_runtime::family`,
/// without the picture's own rows.
pub(crate) fn options(family: Family) -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let rows = top_runtime::family::of(family)
        .map_or_else(Vec::new, top_runtime::family::FamilyRuntime::options);
    of(family).arrange(rows)
}

/// Every row on the page "General".
fn one_page(mut rows: Vec<OptionDef>) -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let general = general();
    for row in &mut rows {
        row.category.get_or_insert_with(|| general.key.clone());
    }
    let pages = if rows.is_empty() {
        Vec::new()
    } else {
        vec![general]
    };
    (pages, rows)
}

fn general() -> OptionCategory {
    OptionCategory {
        key: "general".into(),
        label: "General".into(),
        description: String::new(),
    }
}
