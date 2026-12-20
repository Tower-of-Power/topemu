// SPDX-License-Identifier: MPL-2.0
//! View models for the latest save state of several games at once, as the
//! Continue Playing shelf (UX-C2) and the living-room home shelf (UX-D2)
//! show them (UX-C0 #1044).
//!
//! The host answers a bounded batch query off the UI thread: at most
//! [`MAX_RECENT_SAVES`] games, in the order asked, each with the most
//! recently written slot that decodes. Screens render these values and never
//! read save files themselves.
use std::sync::Arc;

use egui::ColorImage;

use crate::{game_list::GameId, shell::SlotNumber};

/// The most games one query answers. A larger request is cut to this many
/// games, in the order given.
pub const MAX_RECENT_SAVES: usize = 12;

/// The latest readable save state of one game.
#[derive(Clone, Debug, PartialEq)]
pub struct LatestSave {
    pub slot: SlotNumber,
    /// When the slot file was written, in seconds since the Unix epoch, if
    /// the file system reports it. Used for ordering only.
    pub unix_seconds: Option<i64>,
    /// The same time formatted by the host for display.
    pub saved: Option<String>,
    /// The thumbnail stored in the state, decoded to RGBA.
    pub thumbnail: Arc<ColorImage>,
}

/// One answer of the batch query.
#[derive(Clone, Debug, PartialEq)]
pub struct RecentSave {
    pub game: GameId,
    /// `None` when the game has no slot file or none of them decodes.
    pub latest: Option<LatestSave>,
    /// Slot files newer than `latest` (all of them when `latest` is `None`)
    /// that exist but could not be read or decoded. The query stops at the
    /// newest slot that decodes, so older files are not counted.
    pub unreadable: u8,
}

impl RecentSave {
    /// A thumbnail is available to show.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.latest.is_some()
    }
}

/// Cuts a request to the bound, keeping the first occurrence of each game
/// in the order given.
#[must_use]
pub fn bounded_request(games: &[GameId], limit: usize) -> Vec<GameId> {
    let mut wanted = Vec::with_capacity(limit.min(MAX_RECENT_SAVES));
    for game in games {
        if wanted.len() == limit.min(MAX_RECENT_SAVES) {
            break;
        }
        if !wanted.contains(game) {
            wanted.push(*game);
        }
    }
    wanted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_keep_order_drop_duplicates_and_respect_the_bound() {
        let games: Vec<_> = (0..40).map(GameId).collect();
        assert_eq!(bounded_request(&games, 100).len(), MAX_RECENT_SAVES);
        assert_eq!(
            bounded_request(&games, 3),
            [GameId(0), GameId(1), GameId(2)]
        );
        assert_eq!(
            bounded_request(&[GameId(5), GameId(2), GameId(5), GameId(9)], 3),
            [GameId(5), GameId(2), GameId(9)]
        );
        assert!(bounded_request(&games, 0).is_empty());
    }
}
