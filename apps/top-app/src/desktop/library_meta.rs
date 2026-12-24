// SPDX-License-Identifier: MPL-2.0
//! What the library remembers about each game beyond its file (UX-D2): when
//! it entered the library, whether the player marked it as a favourite and
//! when it last started. The living room's Recently added, Favourites and
//! Continue playing shelves read it through `Game::date_added`,
//! `Game::favourite` and `Game::last_played`.
//!
//! It also keeps the system a file ran as when the scan could not settle
//! it, so the library lists the file there (see `library.rs`).
//!
//! It lives in `library-meta.toml` in the data root, apart from the
//! settings, so a large library does not weigh on every settings save. A
//! game is keyed by its path, plus the member's index and name for a game
//! inside an archive.
//!
//! Dates added: while the file is new (the first scan after this feature
//! arrives), a game takes its file's modification time, so Recently added
//! starts out meaningful; once that scan settles, a newly found game takes
//! the time it was found.
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use top_content::Locator;
use top_ui::game_list::{LastPlayed, System};

/// The file's name in the data root.
pub(super) const FILE: &str = "library-meta.toml";

/// One game's record. Times are seconds since the Unix epoch.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub(super) struct Record {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) added: Option<i64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) favourite: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) played: Option<i64>,
    /// The key of the system the game last ran as, for a file the scan
    /// could not settle. The library lists the file there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) system: Option<String>,
}

#[derive(Deserialize)]
struct Stored {
    #[serde(default)]
    games: BTreeMap<String, Record>,
}

#[derive(Serialize)]
struct Storing<'a> {
    games: &'a BTreeMap<String, Record>,
}

/// The records and where they are kept.
#[derive(Debug, Default)]
pub(super) struct LibraryMeta {
    /// `None` keeps everything in memory: no data root, or a file that
    /// could not be read and must not be overwritten.
    path: Option<PathBuf>,
    games: BTreeMap<String, Record>,
    /// The file did not exist: dates added come from file times.
    fresh: bool,
    dirty: bool,
}

impl LibraryMeta {
    /// Reads the records at `path`. A missing file starts fresh; an
    /// unreadable one is reported and left alone.
    pub(super) fn load(path: PathBuf) -> (Self, Option<io::Error>) {
        match std::fs::read_to_string(&path) {
            Ok(text) => match parse(&text) {
                Ok(games) => (
                    Self {
                        path: Some(path),
                        games,
                        ..Self::default()
                    },
                    None,
                ),
                Err(error) => (Self::default(), Some(error)),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => (
                Self {
                    path: Some(path),
                    fresh: true,
                    ..Self::default()
                },
                None,
            ),
            Err(error) => (Self::default(), Some(error)),
        }
    }

    /// Notes a listed game, giving it a date added the first time, and
    /// returns its record.
    pub(super) fn observe(&mut self, locator: &Locator, now: i64) -> Record {
        let record = self.games.entry(key(locator)).or_default();
        if record.added.is_none() {
            let found = if self.fresh {
                locator
                    .file()
                    .and_then(|source| modified(&source.path))
                    .unwrap_or(now)
            } else {
                now
            };
            record.added = Some(found);
            self.dirty = true;
        }
        record.clone()
    }

    /// Marks or unmarks a favourite. Returns whether it is one now.
    pub(super) fn toggle_favourite(&mut self, locator: &Locator) -> bool {
        let record = self.games.entry(key(locator)).or_default();
        record.favourite = !record.favourite;
        self.dirty = true;
        record.favourite
    }

    /// Notes that the game started.
    pub(super) fn played(&mut self, locator: &Locator, now: i64) {
        self.games.entry(key(locator)).or_default().played = Some(now);
        self.dirty = true;
    }

    /// Notes the system a file the scan could not settle ran as.
    pub(super) fn ran_as(&mut self, locator: &Locator, system: System) {
        let known = system.info().key;
        let record = self.games.entry(key(locator)).or_default();
        if record.system.as_deref() != Some(known) {
            record.system = Some(known.to_owned());
            self.dirty = true;
        }
    }

    /// Whether any file has a recorded system.
    pub(super) fn has_systems(&self) -> bool {
        self.games.values().any(|record| record.system.is_some())
    }

    /// The system a file last ran as. A key this build does not know
    /// counts as none.
    pub(super) fn system(&self, locator: &Locator) -> Option<System> {
        let stored = self.games.get(&key(locator))?.system.as_deref()?;
        System::from_key(stored).filter(|&system| system != System::All)
    }

    /// The library scan finished: games found from now on are new.
    pub(super) fn settle(&mut self) {
        self.fresh = false;
    }

    /// Writes the records if they changed.
    pub(super) fn flush(&mut self) -> io::Result<()> {
        if !self.dirty {
            return Ok(());
        }
        let Some(path) = &self.path else {
            self.dirty = false;
            return Ok(());
        };
        let text = self.to_toml()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        top_runtime::atomic_replace(path, text.as_bytes())?;
        self.dirty = false;
        Ok(())
    }

    fn to_toml(&self) -> io::Result<String> {
        toml::to_string(&Storing { games: &self.games }).map_err(io::Error::other)
    }
}

fn parse(text: &str) -> io::Result<BTreeMap<String, Record>> {
    toml::from_str::<Stored>(text)
        .map(|stored| stored.games)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

/// A game's key: its path, and its member inside an archive. These texts are
/// in every player's file and never change (ADR-0066 rule L2).
fn key(locator: &Locator) -> String {
    let Locator::File(source) = locator;
    match &source.member {
        Some(member) => format!(
            "{}#{}:{}",
            source.path.display(),
            member.index(),
            member.name()
        ),
        None => source.path.display().to_string(),
    }
}

/// Seconds since the Unix epoch now.
pub(super) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        })
}

fn modified(path: &Path) -> Option<i64> {
    let time = std::fs::metadata(path).ok()?.modified().ok()?;
    i64::try_from(time.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()
}

/// A start time as the library shows it.
pub(super) fn last_played(seconds: i64) -> Option<LastPlayed> {
    let time = UNIX_EPOCH.checked_add(Duration::from_secs(u64::try_from(seconds).ok()?))?;
    let date = super::slots::timestamp(time);
    Some(LastPlayed {
        unix_seconds: seconds,
        label: date.split_whitespace().next()?.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use top_content::Source;

    use super::*;

    const NOW: i64 = 1_734_567_890;

    fn gone(name: &str) -> Locator {
        Source::file(PathBuf::from("no-such-folder-for-library-meta").join(name)).into()
    }

    #[test]
    fn date_added_and_favourite_survive_a_round_trip() {
        let mut meta = LibraryMeta::default();
        let game = gone("a.md");
        let record = meta.observe(&game, NOW);
        assert_eq!(record.added, Some(NOW));
        assert!(!record.favourite);
        assert!(meta.toggle_favourite(&game));
        meta.played(&game, NOW + 60);
        meta.ran_as(&game, System::GameGear);

        let text = meta.to_toml().expect("serialises");
        let mut again = LibraryMeta {
            games: parse(&text).expect("parses"),
            ..LibraryMeta::default()
        };
        let record = again.observe(&game, NOW + 3600);
        assert_eq!(
            record,
            Record {
                added: Some(NOW),
                favourite: true,
                played: Some(NOW + 60),
                system: Some("sega.gg".into()),
            },
            "a known game keeps its date added"
        );
        assert!(!again.toggle_favourite(&game));
    }

    #[test]
    fn a_fresh_file_dates_games_by_file_time_then_by_discovery() {
        let mut meta = LibraryMeta {
            fresh: true,
            ..LibraryMeta::default()
        };
        // A file with no modification time falls back to now.
        assert_eq!(meta.observe(&gone("a.md"), NOW).added, Some(NOW));
        meta.settle();
        assert_eq!(meta.observe(&gone("b.md"), NOW + 1).added, Some(NOW + 1));
    }

    #[test]
    fn archive_members_are_separate_games() {
        let path = PathBuf::from("pack.zip");
        let first = Locator::from(Source::archive_member(path.clone(), 0, "a.md".into()));
        let second = Locator::from(Source::archive_member(path, 1, "b.md".into()));
        assert_ne!(key(&first), key(&second));
        let mut meta = LibraryMeta::default();
        meta.toggle_favourite(&first);
        assert!(!meta.observe(&second, NOW).favourite);
    }

    /// ADR-0066 step 3: a locator changes no stored byte. This text is what
    /// the program wrote before it had locators.
    #[test]
    fn a_stored_file_reads_and_writes_back_byte_for_byte() {
        const STORED: &str = r#"[games."games/a.md"]
added = 1734567890
favourite = true
played = 1734567950

[games."games/pack.zip#1:sub/b.md"]
added = 1734567891
system = "sega.gg"
"#;
        let mut meta = LibraryMeta {
            games: parse(STORED).expect("parses"),
            ..LibraryMeta::default()
        };
        assert_eq!(meta.to_toml().expect("serialises"), STORED);

        // The locators of today's rows find those records, and add none.
        let loose = Locator::from(Source::file("games/a.md"));
        let member = Locator::from(Source::archive_member(
            "games/pack.zip".into(),
            1,
            "sub/b.md".into(),
        ));
        assert!(meta.observe(&loose, NOW + 9).favourite);
        assert_eq!(meta.observe(&member, NOW + 9).added, Some(NOW + 1));
        assert_eq!(meta.system(&member), Some(System::GameGear));
        meta.ran_as(&member, System::GameGear);
        assert!(!meta.dirty);
        meta.played(&loose, NOW + 60);
        assert_eq!(meta.to_toml().expect("serialises"), STORED);
    }

    #[test]
    fn an_unreadable_file_is_not_overwritten() {
        let mut meta = LibraryMeta::default();
        meta.toggle_favourite(&gone("a.md"));
        meta.flush().expect("nothing to write to");
        assert!(!meta.dirty);
        assert!(parse("games = 3").is_err());
    }
}
