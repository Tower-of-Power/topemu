// SPDX-License-Identifier: MPL-2.0
use std::{
    collections::{BTreeMap, HashMap},
    io,
};

use serde::{Deserialize, de::DeserializeOwned};
use top_ui::game_list::{
    Compat, Compatibility, DatabaseGame, DatabaseHack, GameCheat, GameMedia, GameTrack, MediaFile,
    NameRegion, RegionName,
};

use super::{
    Cache, INDEX_LIMIT, ROOT, TDO, asset_url, cover_url, hacks, hex, index, supports_rom_hacks,
};

type Records = HashMap<[u8; 20], DatabaseGame>;

fn sha1_key(value: &str) -> Option<[u8; 20]> {
    if !hex(value, 40) {
        return None;
    }
    let mut sha1 = [0; 20];
    for (i, byte) in sha1.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(sha1)
}

/// One regional name (ADR-0066 rule N1). Where it was read is not shown.
#[derive(Default, Deserialize)]
#[serde(default)]
struct NameWire {
    region: String,
    name: String,
}

/// The names of the regions this build knows, the first one of each.
fn clean_names(names: &[NameWire]) -> Vec<RegionName> {
    let mut out: Vec<RegionName> = Vec::new();
    for wire in names {
        let name = wire.name.trim();
        if let Some(region) = NameRegion::from_key(&wire.region)
            && !name.is_empty()
            && out.iter().all(|known| known.region != region)
        {
            out.push(RegionName {
                region,
                name: name.to_owned(),
            });
        }
    }
    out
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct CompatibilityWire {
    state: String,
    title: Option<String>,
    names: Vec<NameWire>,
    tested_by: Vec<String>,
    updated_at: Option<String>,
    human_build: Option<String>,
    auto_build: Option<String>,
    auto_stale: bool,
    evidence: Vec<String>,
    issue_number: Option<std::num::NonZeroU64>,
    issue_url: Option<String>,
    regions: Vec<String>,
    serial: Option<String>,
    crc32: Option<String>,
    md5: Option<String>,
    issues: Option<Vec<String>>,
    features: Option<Vec<String>>,
    kind: Option<Vec<String>>,
    note: Option<String>,
}

impl From<CompatibilityWire> for Compatibility {
    fn from(entry: CompatibilityWire) -> Self {
        Self {
            state: Compat::from_key(&entry.state).unwrap_or(Compat::Untested),
            tested_by: entry.tested_by,
            updated_at: entry.updated_at,
            human_build: entry.human_build,
            auto_build: entry.auto_build,
            auto_stale: entry.auto_stale,
            evidence: entry.evidence,
            issue_url: entry.issue_url.filter(|url| {
                url.strip_prefix("https://github.com/Tower-of-Power/games/issues/")
                    .is_some_and(|number| number.parse::<std::num::NonZeroU64>().is_ok())
            }),
            regions: entry.regions,
            serial: entry.serial,
            crc32: entry.crc32.filter(|value| hex(value, 8)),
            md5: entry.md5.filter(|value| hex(value, 32)),
            issues: entry.issues,
            features: entry.features,
            kind: entry.kind,
            note: entry.note,
        }
    }
}

#[derive(Deserialize)]
struct Entry<T> {
    data: T,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum MediaWire {
    Url(String),
    Hashed { url: String, sha256: Option<String> },
}

impl MediaWire {
    fn file(self, front_cover: bool) -> Option<MediaFile> {
        let (url, sha256) = match self {
            Self::Url(url) => (url, None),
            Self::Hashed { url, sha256 } => (url, sha256.filter(|hash| hex(hash, 64))),
        };
        (asset_url(&url) || front_cover && cover_url(&url)).then_some(MediaFile { url, sha256 })
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Media {
    front: Option<MediaWire>,
    title: Option<MediaWire>,
    screenshots: Vec<MediaWire>,
    back: Option<MediaWire>,
    cart: Option<MediaWire>,
}

impl From<Media> for GameMedia {
    fn from(media: Media) -> Self {
        Self {
            front: media.front.and_then(|file| file.file(true)),
            title: media.title.and_then(|file| file.file(false)),
            screenshots: media
                .screenshots
                .into_iter()
                .filter_map(|file| file.file(false))
                .take(5)
                .collect(),
            back: media.back.and_then(|file| file.file(false)),
            cart: media.cart.and_then(|file| file.file(false)),
        }
    }
}

#[derive(Deserialize)]
struct CheatSet {
    cheats: Vec<Cheat>,
}

#[derive(Deserialize)]
struct Cheat {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    codes: Vec<String>,
    validated_sha1: Option<String>,
}

#[derive(Deserialize)]
struct TrackSet {
    #[serde(default)]
    tracks: Vec<TrackWire>,
}

#[derive(Deserialize)]
struct TrackWire {
    command: u8,
    name: String,
    #[serde(default)]
    duration_secs: Option<u32>,
}

fn clean_tracks(entries: Vec<Entry<TrackSet>>) -> Vec<GameTrack> {
    let mut out = Vec::new();
    for track in entries.into_iter().flat_map(|entry| entry.data.tracks) {
        let name = track.name.trim();
        if track.command == 0 || name.is_empty() || out.len() >= 255 {
            continue;
        }
        out.push(GameTrack {
            command: track.command,
            name: name.to_owned(),
            duration_secs: track.duration_secs,
        });
    }
    out
}

/// Read cached track names for a Neo Geo cartridge offline by `M1` SHA-1
/// from `index/music/neogeo.json` (never performs network I/O).
pub(crate) fn cached_music_tracks(cache: &Cache, system: &str, sha1_hex: &str) -> Vec<GameTrack> {
    let Some(key) = sha1_key(sha1_hex) else {
        return Vec::new();
    };
    let offline = cache.clone().offline();
    get_index::<Vec<Entry<TrackSet>>>(&offline, "index/music", system)
        .remove(&key)
        .map(clean_tracks)
        .unwrap_or_default()
}

fn get_index<T: DeserializeOwned>(
    cache: &Cache,
    path: &str,
    system: &str,
) -> BTreeMap<[u8; 20], T> {
    cache
        .get(
            &format!("{ROOT}{path}/{system}.json"),
            INDEX_LIMIT,
            |bytes| parse_index(bytes, system),
        )
        .unwrap_or_default()
}

fn parse_index<T: DeserializeOwned>(
    bytes: &[u8],
    system: &str,
) -> io::Result<BTreeMap<[u8; 20], T>> {
    Ok(index::<serde_json::Value>(bytes, system)?
        .into_iter()
        .filter_map(|(hash, value)| Some((sha1_key(&hash)?, serde_json::from_value(value).ok()?)))
        .collect())
}

/// Only whole-system URLs are looked up here. File URLs are retained as
/// metadata for the sidebar and the later media worker.
pub(crate) fn library_records(cache: &Cache, system: &str) -> Records {
    let mut records = Records::new();
    let mut canonical_issues = BTreeMap::new();
    for (sha1, wire) in get_index::<CompatibilityWire>(cache, "compat", system) {
        if let Some(issue) = wire.issue_number {
            canonical_issues.insert(sha1, issue);
        }
        let record = records.entry(sha1).or_default();
        record.title = wire
            .title
            .as_deref()
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .map(str::to_owned);
        record.names = clean_names(&wire.names);
        record.compatibility = Some(wire.into());
    }
    for (sha1, entries) in get_index::<Vec<Entry<Media>>>(cache, "index/media", system) {
        records.entry(sha1).or_default().media =
            entries.into_iter().map(|entry| entry.data.into()).collect();
    }
    for (sha1, entries) in get_index::<Vec<Entry<CheatSet>>>(cache, "index/cheats", system) {
        records.entry(sha1).or_default().cheats = entries
            .into_iter()
            .flat_map(|entry| entry.data.cheats)
            .filter(|code| {
                system != TDO
                    || (sha1 != [0; 20]
                        && code
                            .validated_sha1
                            .as_deref()
                            .is_none_or(|hash| sha1_key(hash) == Some(sha1)))
            })
            .map(|code| GameCheat {
                name: code.name,
                kind: code.kind,
                codes: code.codes,
            })
            .collect();
    }
    for (sha1, entries) in get_index::<Vec<Entry<TrackSet>>>(cache, "index/music", system) {
        let tracks = clean_tracks(entries);
        if !tracks.is_empty() {
            records.entry(sha1).or_default().tracks = tracks;
        }
    }
    if supports_rom_hacks(system) {
        let result = cache.get(
            &format!("{ROOT}index/hacks/{system}.json"),
            INDEX_LIMIT,
            |bytes| hacks(bytes, system),
        );
        attach_hacks(&mut records, canonical_issues, result.unwrap_or_default());
    }
    records
}

/// As in the hack browser, a canonical issue relates alternate dumps. When
/// there is no issue record yet, the exact base SHA-1 supplies that relation.
fn attach_hacks(
    records: &mut Records,
    canonical_issues: BTreeMap<[u8; 20], std::num::NonZeroU64>,
    hacks: Vec<super::Hack>,
) {
    let mut names = BTreeMap::<_, Vec<_>>::new();
    let mut base_issues = BTreeMap::<_, std::collections::BTreeSet<_>>::new();
    for hack in hacks {
        if let Some(sha1) = sha1_key(&hack.base.sha1) {
            base_issues.entry(sha1).or_default().insert(hack.game_issue);
            names
                .entry(hack.game_issue)
                .or_default()
                .push(DatabaseHack {
                    id: hack.id,
                    name: hack.name,
                    base_sha1: sha1,
                });
        }
    }
    for (sha1, issue) in canonical_issues {
        if let Some(hacks) = names.get(&issue) {
            records.entry(sha1).or_default().hacks.clone_from(hacks);
        }
        base_issues.remove(&sha1);
    }
    for (sha1, issues) in base_issues {
        records.entry(sha1).or_default().hacks = issues
            .into_iter()
            .flat_map(|issue| names[&issue].iter().cloned())
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::games_index::tests::{cache_file, fixture};
    use serde_json::json;
    use std::sync::{Arc, atomic::AtomicBool};

    #[test]
    fn library_indexes_join_by_sha1_offline_and_accept_additive_fields() {
        let dir = tempfile::tempdir().unwrap();
        let base = vec![0; 0x400];
        fixture(dir.path(), &base);
        let hash = crate::games_index::rom_sha1(&base);
        let key = sha1_key(&hash).unwrap();
        let wrap = |games| json!({"schema_version":1,"system":"md","games":games});
        for (index, games) in [
            (
                "compat",
                json!({
                    &hash: {"state":"playable","issues":["audio"],"features":["sram"],"kind":["translation"],"note":"Quiet audio","other":42},
                    "a".repeat(40): {"state":"future-value"},
                    "b".repeat(40): {}
                }),
            ),
            (
                "index/media",
                json!({
                    &hash: [{"data":{"front":format!("{ROOT}media/front.png"),"title":{"url":format!("{ROOT}media/title.png"),"sha256":"c".repeat(64)}}}]
                }),
            ),
            (
                "index/cheats",
                json!({
                    &hash: [{"data":{"cheats":[{"name":"Unlimited lives","type":"ram","codes":["000000:00"],"unused":true}]}}]
                }),
            ),
            (
                "index/music",
                json!({
                    &hash: [{"data":{"tracks":[
                        {"command":0,"name":"Ignored zero"},
                        {"command":2,"name":"  Stage 1  ","duration_secs":95,"extra":true},
                        {"command":5,"name":"   "}
                    ]}}]
                }),
            ),
        ] {
            cache_file(
                dir.path(),
                &format!("{ROOT}{index}/md.json"),
                &serde_json::to_vec(&wrap(games)).unwrap(),
            );
        }
        let cache = Cache::new(dir.path().into(), Arc::new(AtomicBool::new(false)));
        let records = library_records(&cache, "md");
        let game = &records[&key];
        let compat = game.compatibility.as_ref().unwrap();
        assert_eq!(compat.state, Compat::Playable);
        assert_eq!(compat.issues.as_deref().unwrap(), ["audio"]);
        assert_eq!(compat.features.as_deref().unwrap(), ["sram"]);
        assert_eq!(compat.kind.as_deref().unwrap(), ["translation"]);
        assert_eq!(compat.note.as_deref(), Some("Quiet audio"));
        assert!(game.hacks.iter().any(|hack| hack.name == "Arcade colors"));
        assert_eq!(game.cheats[0].kind, "ram");
        assert_eq!(game.cheats[0].codes, ["000000:00"]);
        assert_eq!(
            game.tracks,
            [GameTrack {
                command: 2,
                name: "Stage 1".into(),
                duration_secs: Some(95),
            }]
        );
        assert_eq!(cached_music_tracks(&cache, "md", &hash), game.tracks);
        assert!(game.media[0].front.as_ref().unwrap().sha256.is_none());
        assert_eq!(
            game.media[0].title.as_ref().unwrap().sha256,
            Some("c".repeat(64))
        );
        for unknown in [[0xaa; 20], [0xbb; 20]] {
            let compat = records[&unknown].compatibility.as_ref().unwrap();
            assert_eq!(compat.state, Compat::Untested);
            assert!(compat.issues.is_none());
        }
    }

    /// ADR-0066 step 11: the field is additive, so the version stays 1.
    #[test]
    fn regional_names_are_read_and_a_reader_without_them_ignores_them() {
        let hash = "a".repeat(40);
        let file = |version: u32, game: serde_json::Value| {
            let games = json!({"schema_version":version,"system":"odyssey2","games":{&hash:game}});
            serde_json::to_vec(&games).unwrap()
        };
        let entry = json!({
            "state": "playable", "title": "Synthetic", "issue_number": 7,
            "names": [
                {"region":"brazil","name":" Nome Um ","source":"Box"},
                {"region":"france","name":"Nom Deux","source":"Box"},
                {"region":"usa","name":"  ","source":"Box"},
                {"region":"brazil","name":"Second","source":"Box"},
                {"region":"future","name":"Unknown","source":"Box"}
            ]
        });
        let bytes = file(1, entry.clone());

        let dir = tempfile::tempdir().unwrap();
        cache_file(dir.path(), &format!("{ROOT}compat/odyssey2.json"), &bytes);
        let cache = Cache::new(dir.path().into(), Arc::new(AtomicBool::new(false)));
        let records = library_records(&cache, "odyssey2");
        let record = &records[&[0xaa; 20]];
        assert_eq!(record.title.as_deref(), Some("Synthetic"));
        let names: Vec<_> = record
            .names
            .iter()
            .map(|name| (name.region, name.name.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                (NameRegion::Brazil, "Nome Um"),
                (NameRegion::France, "Nom Deux")
            ]
        );

        // The hack browser's reader has no such field, as every reader had
        // before it. It reads the record and refuses only another version.
        let old = crate::games_index::compat::parse(&bytes, "odyssey2").unwrap();
        assert_eq!(old[&hash].title, "Synthetic");
        assert!(crate::games_index::compat::parse(&file(2, entry), "odyssey2").is_err());
    }
}
