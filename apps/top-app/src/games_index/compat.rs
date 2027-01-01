// SPDX-License-Identifier: MPL-2.0
use super::{hex, index};
use serde::Deserialize;
use std::{collections::BTreeMap, io, num::NonZeroU64};

#[derive(Deserialize)]
pub(super) struct Game {
    /// Only a game with a problem has an issue.
    pub issue_number: Option<NonZeroU64>,
    pub title: String,
}

pub(super) fn parse(bytes: &[u8], system: &str) -> io::Result<BTreeMap<String, Game>> {
    Ok(index::<serde_json::Value>(bytes, system)?
        .into_iter()
        .filter_map(|(key, value)| {
            let game: Game = serde_json::from_value(value).ok()?;
            (hex(&key, 40) && !game.title.trim().is_empty()).then_some((key, game))
        })
        .collect())
}
