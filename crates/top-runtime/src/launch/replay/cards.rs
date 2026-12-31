// SPDX-License-Identifier: MPL-2.0
//! The e-Reader cards of a movie, found again in the user's files.
//!
//! A movie names each strip that was swiped by its size and digest and holds
//! no data of it. One card file can hold several strips, so the files are
//! matched by what is in them and their order does not matter.

use std::{collections::BTreeSet, fmt::Write as _, path::PathBuf};

use top_core::gba::CardId;
use top_host_api::HostEventKind;
use top_session::gba::cards::Swipe;
use top_workbench::{BenchMovie, Record};

use super::{at, hex};
use crate::launch::gba::read_card;

/// What a card strip is called where files are asked for.
pub(super) const STRIP: &str = "e-Reader card strip";

/// A strip that the movie swipes, once for all its swipes.
pub(super) struct Strip {
    pub(super) id: CardId,
    /// The field of the first swipe, counted from the power-on.
    pub(super) field: u64,
}

/// In the order of the first swipes.
pub(super) fn strips(movie: &BenchMovie) -> Vec<Strip> {
    let mut seen = BTreeSet::new();
    let records = movie.log.records().iter();
    records
        .filter_map(|record| match record {
            Record::Input { turn, event, .. } => match event.kind {
                HostEventKind::GbaCardSwipe { len, sha256, .. } => {
                    seen.insert((len, sha256)).then_some(Strip {
                        id: CardId { len, sha256 },
                        field: *turn,
                    })
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// The data of every strip of the movie.
///
/// # Errors
/// Refuses a file that is no card. If strips are missing, the text names all
/// of them, and what the files that hold none of them have instead.
pub(super) fn find(mut wanted: Vec<Strip>, files: &[PathBuf]) -> Result<Vec<Swipe>, String> {
    let mut found = Vec::new();
    let mut others = String::new();
    for path in files {
        let mut useless = String::new();
        let mut used = false;
        for swipe in read_card(path).map_err(|error| at(path, &error).to_string())? {
            let id = swipe.id();
            if let Some(index) = wanted.iter().position(|strip| strip.id == id) {
                wanted.remove(index);
                found.push(swipe);
                used = true;
            } else {
                let _ = write!(useless, " {}", digest(&id));
            }
        }
        if !used {
            let _ = write!(others, ". {} has{useless}", path.display());
        }
    }
    if wanted.is_empty() {
        return Ok(found);
    }
    let mut text = format!(
        "{} {STRIP}(s) of the movie are in none of the given files",
        wanted.len()
    );
    list(&mut text, 1, &wanted);
    text.push_str(&others);
    Err(text)
}

/// Add the strips to a text, numbered from `first`.
pub(super) fn list(text: &mut String, first: usize, strips: &[Strip]) {
    for (number, strip) in (first..).zip(strips) {
        let _ = write!(
            text,
            "; {number}. {STRIP}, {}, first swiped in field {}",
            digest(&strip.id),
            strip.field
        );
    }
}

fn digest(id: &CardId) -> String {
    format!("SHA-256 {} ({} bytes)", hex(&id.sha256), id.len)
}
