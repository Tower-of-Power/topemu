// SPDX-License-Identifier: MPL-2.0
//! Track names keyed by `(disc identity, track number)` (UX-C4, #1048).
//!
//! # Contract
//!
//! The games repository publishes track names in `index/music/<system>.json`
//! and in each game record's `tracks`, as `{ command, name, duration_secs }`
//! entries under one SHA-1. This module gives that a typed key:
//!
//! * [`DiscIdentity`] is the SHA-1 the names are filed under: the library's
//!   SHA-1 of the disc or cartridge for a game record, or the SHA-1 of a
//!   Neo Geo cartridge's `M1` sound program for the music index.
//! * [`TrackKey`] adds the track's number on that disc: the CD track
//!   number for a CD album, the sound command byte for a Neo Geo
//!   cartridge. Both are what the repository's `command` field holds.
//!
//! A lookup succeeds only for the disc the names were filed under, so a
//! list read for one disc never names another's tracks. A track without a
//! name is shown as "Track 02" by the player
//! (`top_ui::game_list::Soundtrack::track_title`).
//!
//! # Quirks
//!
//! 1. Command 0 and blank names are dropped when the index is read
//!    (`games_index::library::clean_tracks`); a repeated number keeps its
//!    first name.
//!
//! # References
//!
//! * `apps/top-app/src/games_index/library.rs` (`cached_music_tracks`,
//!   `clean_tracks`).
//! * `crates/top-ui/src/game_list/database.rs` (`GameTrack`).
use std::{collections::BTreeMap, sync::Arc};

use top_ui::game_list::{CartridgeHashes, GameTrack};

/// The SHA-1 a disc's or cartridge's track names are filed under.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(in crate::desktop) struct DiscIdentity(pub [u8; 20]);

impl DiscIdentity {
    /// The identity of a library entry, from its hashes.
    pub(in crate::desktop) const fn of(hashes: &CartridgeHashes) -> Self {
        Self(hashes.sha1)
    }

    /// Parses 40 hexadecimal digits, as the music index writes them.
    pub(in crate::desktop) fn from_hex(text: &str) -> Option<Self> {
        if text.len() != 40 || !text.is_ascii() {
            return None;
        }
        let mut sha1 = [0; 20];
        for (index, byte) in sha1.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[2 * index..2 * index + 2], 16).ok()?;
        }
        Some(Self(sha1))
    }
}

/// One track's metadata key: the disc and the track's number on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(in crate::desktop) struct TrackKey {
    pub disc: DiscIdentity,
    pub number: u8,
}

/// What the repository says about one track.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::desktop) struct TrackMeta {
    pub name: String,
    pub duration_secs: Option<u32>,
}

/// The names of one disc's tracks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::desktop) struct TrackNames {
    tracks: BTreeMap<TrackKey, TrackMeta>,
}

impl TrackNames {
    /// Files `tracks` under `disc`. A repeated number keeps its first name.
    pub(in crate::desktop) fn new(disc: DiscIdentity, tracks: &[GameTrack]) -> Self {
        let mut names = BTreeMap::new();
        for track in tracks {
            names
                .entry(TrackKey {
                    disc,
                    number: track.command,
                })
                .or_insert_with(|| TrackMeta {
                    name: track.name.clone(),
                    duration_secs: track.duration_secs,
                });
        }
        Self { tracks: names }
    }

    /// The metadata of the track at `key`, when the repository has it.
    pub(in crate::desktop) fn get(&self, key: TrackKey) -> Option<&TrackMeta> {
        self.tracks.get(&key)
    }

    /// The name of the track at `key`, when the repository has one.
    pub(in crate::desktop) fn name(&self, key: TrackKey) -> Option<&str> {
        self.get(key).map(|meta| meta.name.as_str())
    }

    /// The names of `numbers` on `disc`, in order, for the player's view.
    pub(in crate::desktop) fn aligned(
        &self,
        disc: DiscIdentity,
        numbers: impl IntoIterator<Item = u8>,
    ) -> Arc<[Option<String>]> {
        numbers
            .into_iter()
            .map(|number| self.name(TrackKey { disc, number }).map(str::to_owned))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_ui::game_list::{AudioTrack, Soundtrack};

    fn track(command: u8, name: &str) -> GameTrack {
        GameTrack {
            command,
            name: name.into(),
            duration_secs: Some(90),
        }
    }

    #[test]
    fn names_are_found_by_disc_and_number_and_fall_back_to_the_number() {
        let disc = DiscIdentity([0x11; 20]);
        let other = DiscIdentity([0x22; 20]);
        let names = TrackNames::new(
            disc,
            &[
                track(2, "Opening"),
                track(3, "Stage 1"),
                track(2, "Ignored"),
            ],
        );
        let key = |disc, number| TrackKey { disc, number };
        assert_eq!(names.name(key(disc, 2)), Some("Opening"));
        assert_eq!(names.get(key(disc, 3)).unwrap().duration_secs, Some(90));
        // Another disc's track 2 is not this one's.
        assert_eq!(names.name(key(other, 2)), None);
        assert_eq!(names.name(key(disc, 4)), None);
        assert_eq!(
            &*names.aligned(disc, [2, 4, 3]),
            &[Some("Opening".into()), None, Some("Stage 1".into())]
        );
        assert_eq!(&*names.aligned(other, [2]), &[None]);
        // The player falls back to the track number without a name.
        let player = Soundtrack {
            tracks: [2, 4, 3]
                .map(|number| AudioTrack {
                    number,
                    sectors: 75,
                })
                .into(),
            track_names: names.aligned(disc, [2, 4, 3]),
            ..Soundtrack::default()
        };
        assert_eq!(player.track_title(0), "Opening");
        assert_eq!(player.track_title(1), "Track 04");
        assert_eq!(player.track_title(2), "Stage 1");
    }

    #[test]
    fn identities_parse_the_music_index_digest() {
        let hex = "00112233445566778899aabbccddeeff00112233";
        let identity = DiscIdentity::from_hex(hex).unwrap();
        assert_eq!(identity.0[0], 0x00);
        assert_eq!(identity.0[9], 0x99);
        assert_eq!(identity.0[19], 0x33);
        assert_eq!(DiscIdentity::from_hex(&hex[1..]), None);
        assert_eq!(DiscIdentity::from_hex(&"zz".repeat(20)), None);
        let hashes = CartridgeHashes {
            crc32: 0,
            md5: [0; 16],
            sha1: [7; 20],
        };
        assert_eq!(DiscIdentity::of(&hashes), DiscIdentity([7; 20]));
    }
}
