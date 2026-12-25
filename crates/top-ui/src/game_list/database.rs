// SPDX-License-Identifier: MPL-2.0
use super::{Compat, RegionName};

/// The normalized cartridge hashes, available even without a database record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CartridgeHashes {
    pub crc32: u32,
    pub md5: [u8; 16],
    pub sha1: [u8; 20],
}

/// Whole-system snapshots joined on the cartridge payload SHA-1.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DatabaseGame {
    pub title: Option<String>,
    /// The names of its releases, at most one for a region.
    pub names: Vec<RegionName>,
    pub compatibility: Option<Compatibility>,
    pub media: Vec<GameMedia>,
    pub hacks: Vec<DatabaseHack>,
    pub cheats: Vec<GameCheat>,
    pub tracks: Vec<GameTrack>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DatabaseHack {
    pub id: String,
    pub name: String,
    pub base_sha1: [u8; 20],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Compatibility {
    pub state: Compat,
    pub tested_by: Vec<String>,
    pub updated_at: Option<String>,
    pub human_build: Option<String>,
    pub auto_build: Option<String>,
    pub auto_stale: bool,
    pub evidence: Vec<String>,
    pub issue_url: Option<String>,
    pub regions: Vec<String>,
    pub serial: Option<String>,
    pub crc32: Option<String>,
    pub md5: Option<String>,
    pub issues: Option<Vec<String>>,
    pub features: Option<Vec<String>>,
    pub kind: Option<Vec<String>>,
    pub note: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameMedia {
    pub front: Option<MediaFile>,
    pub title: Option<MediaFile>,
    pub screenshots: Vec<MediaFile>,
    pub back: Option<MediaFile>,
    pub cart: Option<MediaFile>,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct MediaFile {
    pub url: String,
    pub sha256: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GameCheat {
    pub name: String,
    pub kind: String,
    /// The code strings from the index entry, in order. A cheat may
    /// need several codes at once; they are enabled as one unit.
    pub codes: Vec<String>,
}

/// Optional track metadata from the `games` repository (`index/music/<system>.json`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GameTrack {
    /// Sound command byte (for example `0x01..=0xFF` on Neo Geo).
    pub command: u8,
    /// Human-readable track title.
    pub name: String,
    /// Optional track duration in seconds.
    pub duration_secs: Option<u32>,
}
