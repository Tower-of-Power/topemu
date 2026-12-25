// SPDX-License-Identifier: MPL-2.0
//! Titles that are in the build and have no file (ADR-0066 §2.8, B1 to B3).
//!
//! A family declares them with a function in its launch module and adds that
//! function to [`FAMILIES`]. The library lists them beside the scanned rows.
//! They are never in the scan cache, and they need no library folder.
use top_content::{BuiltInId, ContentId};
use top_runtime::config::Config;
use top_ui::game_list::{NameRegion, System};

use crate::{
    folders::Folders,
    launch::{Refusal, Staged},
};

/// How a family prepares one of its entries. It runs on the loading thread,
/// reads what it needs from the settings and folders. The game gets the entry's
/// id as its locator, whatever the family put there.
pub(crate) type Start = fn(&Config, &Folders, &Entry) -> Result<Staged, Refusal>;

/// One title of the build.
#[derive(Clone, Debug)]
pub(crate) struct Entry {
    /// Permanent once released. The player's marks are stored under it.
    pub id: BuiltInId,
    /// The catalogue message with its name. Two entries with the same content
    /// may differ here (rule L5).
    pub name: &'static str,
    /// The names it had in some regions, as catalogue messages (ADR-0066
    /// rule N6).
    pub names: &'static [(NameRegion, &'static str)],
    /// The catalogue message with what its package held, one line for each
    /// game. `None` shows nothing.
    pub box_contents: Option<&'static str>,
    pub content: ContentId,
    /// The key of its settings and states, from the family's builder in
    /// `top_runtime::content_key`. The settings page and `start` both take it
    /// from here.
    pub key: String,
    pub start: Start,
}

impl Entry {
    /// The system the entry is listed under and hidden with.
    pub(crate) fn system(&self) -> Option<System> {
        System::from_key(self.content.profile.key())
    }
}

/// The families that declare entries.
const FAMILIES: &[fn() -> Vec<Entry>] = &[
    crate::launch::channelf::entries,
    crate::launch::odyssey::entries,
    crate::launch::a8::entries,
];

/// Every entry of the build, in the order the families declare them.
pub(crate) fn entries() -> Vec<Entry> {
    FAMILIES.iter().flat_map(|family| family()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_entry_has_its_own_id_and_a_system() {
        let mut ids = std::collections::HashSet::new();
        for entry in entries() {
            assert!(ids.insert(entry.id), "{} twice", entry.id.as_str());
            assert!(entry.system().is_some(), "{}", entry.id.as_str());
        }
    }

    /// Rule L4: settings and states are shared by the entries with the same
    /// content, and by no others. Entries with no medium at all are different
    /// titles and keep different keys.
    #[test]
    fn the_key_of_an_entry_follows_its_content() {
        let entries = entries();
        for a in &entries {
            assert!(!a.key.is_empty(), "{}", a.id.as_str());
            for b in &entries {
                let (a_id, b_id) = (a.id.as_str(), b.id.as_str());
                if a.key == b.key {
                    assert_eq!(a.content, b.content, "{a_id} {b_id}");
                } else if !a.content.media.is_empty() {
                    assert_ne!(a.content, b.content, "{a_id} {b_id}");
                }
            }
        }
    }
}
