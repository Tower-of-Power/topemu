// SPDX-License-Identifier: MPL-2.0
//! The media a player adds to a game (ADR-0066 §2.8, B5 to B7): the slots each
//! family has, and their files at a start.
//!
//! `top_runtime::attachment` holds the rules. Here are the family's slots, the
//! words for them, and the search in the library's hashes.

use std::collections::HashMap;

use top_content::{Family, MediumId, Source};
use top_runtime::{
    attachment::{self, Attachment, Found, read_image},
    config::Config,
    start::Medium,
};

use crate::{
    launch::{Refusal, odyssey2},
    load_error::{Problem, ProblemKind},
};

/// A place for a second medium that takes effect at the next power-on. A family
/// declares its own in `crate::family`.
#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Slot {
    pub family: Family,
    /// Permanent: it is in the settings and in the name of the states.
    pub role: &'static str,
    /// The catalogue message that names the slot.
    pub label: &'static str,
}

impl Slot {
    /// Whether the slot takes this image.
    #[allow(clippy::result_large_err)] // Cold launch-error path.
    pub(crate) fn check(&self, image: &[u8]) -> Result<(), Problem> {
        if self.family == Family::Odyssey2 {
            return odyssey2::check_speech(image);
        }
        let Some(runtime) = top_runtime::family::of(self.family) else {
            return Ok(());
        };
        runtime
            .check_medium(self.role, &Medium::Bytes(image.into()))
            .map_err(|error| Problem::family(self.family, error))
    }
}

/// The slots of a family, in the order of the machine.
pub(crate) fn slots(family: Option<Family>) -> &'static [Slot] {
    if family == Some(Family::Odyssey2) {
        return odyssey2::SLOTS;
    }
    family.map_or(&[], |family| crate::family::of(family).slots())
}

/// What the player attached to a game, in the order of its slots.
#[allow(clippy::result_large_err)] // Cold launch-error path.
pub(crate) fn stored(
    config: &Config,
    key: &str,
    family: Family,
) -> Result<Vec<Attachment>, Problem> {
    let mut attached = Vec::new();
    for slot in slots(Some(family)) {
        match Attachment::stored(config, key, slot.role) {
            Ok(attachment) => attached.extend(attachment),
            Err(_) => return Err(Problem::attached_unreadable(slot)),
        }
    }
    Ok(attached)
}

/// Read what the player attached, from where each file was last. A file that is
/// not there any more, or has other bytes, is refused; [`search`] looks further.
#[allow(clippy::result_large_err)] // Cold launch-error path.
pub(crate) fn read(
    config: &Config,
    key: &str,
    family: Family,
) -> Result<Vec<Found<Vec<u8>>>, Problem> {
    let attached = stored(config, key, family)?;
    attachment::find(
        &attached,
        |medium, source| read_image(&medium.role, source),
        |_| Vec::new(),
    )
    .map_err(|missing| Problem::attached_missing(family, &missing))
}

/// Where the library has files that may be an attached medium, by digest.
pub(crate) type Candidates = HashMap<[u8; 32], Vec<Source>>;

/// Look in the library for the media that a start did not find. It reads whole
/// files, on the worker of the start. Returns the ones it found, with the place
/// they are in now.
pub(crate) fn search(refusal: &Refusal, candidates: &Candidates) -> Vec<Attachment> {
    let ProblemKind::AttachedMissing(missing) = &refusal.problem.kind else {
        return Vec::new();
    };
    missing
        .iter()
        .filter_map(|(_, medium)| {
            let wanted = Attachment {
                medium: medium.clone(),
                hint: None,
            };
            let found = attachment::find(
                &[wanted],
                |medium, source| read_image(&medium.role, source),
                |medium: &MediumId| candidates.get(&medium.digest).cloned().unwrap_or_default(),
            );
            let found = found.ok()?.pop()?;
            Some(Attachment::new(found.medium, &found.source))
        })
        .collect()
}
