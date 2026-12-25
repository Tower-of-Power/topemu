// SPDX-License-Identifier: MPL-2.0
//! What only a desktop has for a declared family: pages, words and slots
//! (ADR-0064 §2.5). Everything has a default, so a family with nothing to add
//! has no file here. How it starts is in `top_runtime::family`.

use top_content::Family;
use top_host_api::{OptionCategory, OptionDef};
use top_i18n::LocaleSnapshot;
use top_runtime::start::StartError;

use crate::attached::Slot;

mod gamecom;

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

    /// Words of the family for a failure. `None` is the error's own text.
    fn problem(&self, _error: &StartError, _locale: &LocaleSnapshot) -> Option<String> {
        None
    }
}

struct Plain;

impl FamilyDesktop for Plain {}

const FAMILIES: &[(Family, &dyn FamilyDesktop)] = &[(Family::Gamecom, &gamecom::Gamecom)];

pub(crate) fn of(family: Family) -> &'static dyn FamilyDesktop {
    let row = FAMILIES.iter().find(|(row, _)| *row == family);
    row.map_or(&Plain, |(_, desktop)| *desktop)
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
