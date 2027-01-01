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
//! A title of the build has no path. Its record is in the table `builtin`,
//! under its permanent id (ADR-0066 rule B3).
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
use top_content::{Locator, Source};
use top_runtime::firmware::identity::is_cloud_only;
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
    /// The player marked or unmarked the game in this session, so `favourite`
    /// counts also when it is `false`.
    #[serde(skip)]
    marked: bool,
}

impl Record {
    /// Whether it says more than a date added, which a game gets when it is
    /// first drawn.
    const fn is_of_player(&self) -> bool {
        self.marked || self.played.is_some() || self.system.is_some()
    }
}

#[derive(Deserialize)]
struct Stored {
    #[serde(default)]
    games: BTreeMap<String, Record>,
    #[serde(default)]
    builtin: BTreeMap<String, Record>,
}

impl Stored {
    /// Old XEGS starts wrote these exact path keys under `games`.
    fn migrate_xegs(&mut self) -> bool {
        use crate::launch::a8::{BASIC_ID, BUILT_IN_GAME_ID};

        let mut changed = false;
        for (old_key, id) in [
            ("Atari XEGS (built-in game)", BUILT_IN_GAME_ID),
            ("Atari XEGS (BASIC)", BASIC_ID),
        ] {
            let Some(old) = self.games.remove(old_key) else {
                continue;
            };
            let record = self.builtin.entry(id.as_str().to_owned()).or_default();
            record.added = record.added.into_iter().chain(old.added).min();
            record.played = record.played.max(old.played);
            record.favourite |= old.favourite;
            changed = true;
        }
        changed
    }
}

#[derive(Serialize)]
struct Storing<'a> {
    games: &'a BTreeMap<String, Record>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    builtin: &'a BTreeMap<String, Record>,
}

/// The records and where they are kept.
#[derive(Debug, Default)]
pub(super) struct LibraryMeta {
    /// `None` keeps everything in memory: no data root, or a file that
    /// could not be read and must not be overwritten.
    path: Option<PathBuf>,
    games: BTreeMap<String, Record>,
    /// The titles of the build. An id this build does not have is kept.
    builtin: BTreeMap<String, Record>,
    /// The file is not read yet, so nothing is written. What the player does
    /// meanwhile waits for [`Self::adopt`].
    waiting: bool,
    /// The file did not exist: dates added come from file times.
    fresh: bool,
    dirty: bool,
}

impl LibraryMeta {
    /// The records until the file is read.
    pub(super) fn waiting() -> Self {
        Self {
            waiting: true,
            ..Self::default()
        }
    }

    pub(super) const fn is_waiting(&self) -> bool {
        self.waiting
    }

    /// The file cannot be read. What is known stays in memory only.
    pub(super) const fn give_up(&mut self) {
        self.waiting = false;
    }

    /// Whether the player did something that the file does not have yet.
    pub(super) fn has_early_records(&self) -> bool {
        self.waiting
            && self
                .games
                .values()
                .chain(self.builtin.values())
                .any(Record::is_of_player)
    }

    /// [`Self::load`] for the end of the program: a file that is only in the
    /// cloud is not downloaded.
    ///
    /// # Errors
    /// Says why the file cannot be read, or must not be read now.
    pub(super) fn load_here(path: PathBuf) -> io::Result<Self> {
        if std::fs::metadata(&path).is_ok_and(|meta| is_cloud_only(&path, &meta)) {
            return Err(io::Error::other("The file is only in the cloud."));
        }
        match Self::load(path) {
            (loaded, None) => Ok(loaded),
            (_, Some(error)) => Err(error),
        }
    }

    /// Reads the records at `path`. A missing file starts fresh; an
    /// unreadable one is reported and left alone.
    pub(super) fn load(path: PathBuf) -> (Self, Option<io::Error>) {
        match std::fs::read_to_string(&path) {
            Ok(text) => match parse(&text) {
                Ok(mut stored) => {
                    let dirty = stored.migrate_xegs();
                    (
                        Self {
                            path: Some(path),
                            games: stored.games,
                            builtin: stored.builtin,
                            dirty,
                            ..Self::default()
                        },
                        None,
                    )
                }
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

    /// Take the place of records that were kept before the file was read, and
    /// add to `loaded` what the player did in that time.
    pub(super) fn adopt(&mut self, loaded: Self) {
        let early = std::mem::replace(self, loaded);
        for (records, early) in [
            (&mut self.games, early.games),
            (&mut self.builtin, early.builtin),
        ] {
            for (key, early) in early {
                if !early.is_of_player() {
                    continue;
                }
                let record = records.entry(key).or_default();
                if early.marked {
                    record.favourite = early.favourite;
                }
                record.played = record.played.max(early.played);
                record.system = early.system.or(record.system.take());
                self.dirty = true;
            }
        }
    }

    /// The record of a title, made if there is none.
    fn record(&mut self, locator: &Locator) -> &mut Record {
        match locator {
            Locator::File(source) => self.games.entry(key(source)),
            Locator::BuiltIn(id) => self.builtin.entry(id.as_str().to_owned()),
        }
        .or_default()
    }

    /// Notes a listed game, giving it a date added the first time, and
    /// returns its record.
    pub(super) fn observe(&mut self, locator: &Locator, now: i64) -> Record {
        let fresh = self.fresh;
        let record = self.record(locator);
        if record.added.is_none() {
            let found = if fresh {
                locator
                    .file()
                    .and_then(|source| modified(&source.path))
                    .unwrap_or(now)
            } else {
                now
            };
            record.added = Some(found);
            let record = record.clone();
            self.dirty = true;
            return record;
        }
        record.clone()
    }

    /// Marks or unmarks a favourite. Returns whether it is one now.
    pub(super) fn toggle_favourite(&mut self, locator: &Locator) -> bool {
        let record = self.record(locator);
        record.favourite = !record.favourite;
        record.marked = true;
        let favourite = record.favourite;
        self.dirty = true;
        favourite
    }

    /// Notes that the game started.
    pub(super) fn played(&mut self, locator: &Locator, now: i64) {
        self.record(locator).played = Some(now);
        self.dirty = true;
    }

    /// Notes the system a file the scan could not settle ran as.
    pub(super) fn ran_as(&mut self, source: &Source, system: System) {
        let known = system.info().key;
        let record = self.games.entry(key(source)).or_default();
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
    pub(super) fn system(&self, source: &Source) -> Option<System> {
        let stored = self.games.get(&key(source))?.system.as_deref()?;
        System::from_key(stored).filter(|&system| system != System::All)
    }

    /// The library scan finished: games found from now on are new.
    pub(super) fn settle(&mut self) {
        self.fresh = false;
    }

    /// Writes the records if they changed. While the file is not read yet they
    /// wait for it.
    pub(super) fn flush(&mut self) -> io::Result<()> {
        if !self.dirty || self.waiting {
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
        toml::to_string(&Storing {
            games: &self.games,
            builtin: &self.builtin,
        })
        .map_err(io::Error::other)
    }
}

fn parse(text: &str) -> io::Result<Stored> {
    toml::from_str(text).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

/// A game's key: its path, and its member inside an archive. These texts are
/// in every player's file and never change (ADR-0066 rule L2).
fn key(source: &Source) -> String {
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
    use top_content::BuiltInId;

    use super::*;

    const NOW: i64 = 1_734_567_890;

    fn gone(name: &str) -> Locator {
        Source::file(PathBuf::from("no-such-folder-for-library-meta").join(name)).into()
    }

    #[test]
    fn what_the_player_did_before_the_file_was_read_is_added_to_it() {
        let known = gone("known.md");
        let new = gone("new.md");
        let drawn = gone("drawn.md");
        let mut saved = LibraryMeta {
            path: Some("library-meta.toml".into()),
            ..LibraryMeta::default()
        };
        saved.observe(&known, 10);
        saved.played(&known, 20);
        saved.dirty = false;

        let mut meta = LibraryMeta::default();
        meta.observe(&known, 100);
        meta.observe(&drawn, 100);
        meta.played(&known, 101);
        meta.toggle_favourite(&new);
        meta.adopt(saved);

        assert!(meta.dirty && meta.path.is_some());
        let record = meta.games[&key(known.file().unwrap())].clone();
        assert_eq!((record.added, record.played), (Some(10), Some(101)));
        assert!(meta.games[&key(new.file().unwrap())].favourite);
        // The date of a first look at an empty library is no date added.
        assert!(!meta.games.contains_key(&key(drawn.file().unwrap())));
    }

    #[test]
    fn the_last_choice_before_the_file_was_read_counts() {
        let (taken_back, untouched) = (gone("taken back.md"), gone("untouched.md"));
        let mut saved = LibraryMeta::default();
        saved.toggle_favourite(&taken_back);
        saved.toggle_favourite(&untouched);

        let mut meta = LibraryMeta::waiting();
        meta.observe(&untouched, NOW);
        assert!(meta.toggle_favourite(&taken_back));
        assert!(!meta.toggle_favourite(&taken_back));
        assert!(meta.has_early_records());
        meta.adopt(saved);
        assert!(!meta.observe(&taken_back, NOW).favourite);
        assert!(meta.observe(&untouched, NOW).favourite);
    }

    #[test]
    fn a_flush_before_the_file_is_read_loses_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let game = gone("a.md");
        let mut meta = LibraryMeta::waiting();
        meta.observe(&game, NOW);
        assert!(!meta.has_early_records());
        meta.toggle_favourite(&game);
        meta.flush().unwrap();
        assert!(meta.has_early_records() && !path.exists());

        meta.adopt(LibraryMeta::load_here(path.clone()).unwrap());
        assert!(!meta.has_early_records());
        meta.flush().unwrap();
        let (mut again, problem) = LibraryMeta::load(path);
        assert!(problem.is_none());
        assert!(again.observe(&game, NOW).favourite);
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
        meta.ran_as(game.file().unwrap(), System::GameGear);

        let text = meta.to_toml().expect("serialises");
        let mut again = LibraryMeta {
            games: parse(&text).expect("parses").games,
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
                marked: false,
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
        assert_ne!(key(first.file().unwrap()), key(second.file().unwrap()));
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
            games: parse(STORED).expect("parses").games,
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
        assert_eq!(meta.system(member.file().unwrap()), Some(System::GameGear));
        meta.ran_as(member.file().unwrap(), System::GameGear);
        assert!(!meta.dirty);
        meta.played(&loose, NOW + 60);
        assert_eq!(meta.to_toml().expect("serialises"), STORED);
    }

    /// ADR-0066 rule B3: the marks of a title of the build are in a table of
    /// their own, and an id this build does not have stays in the file.
    #[test]
    fn a_built_in_title_has_its_own_table() {
        const STORED: &str = r#"[games."games/a.md"]
added = 1734567890

[builtin."test/card-1"]
added = 1734567890
favourite = true
played = 1734567950

[builtin."test/retired"]
favourite = true
"#;
        let stored = parse(STORED).expect("parses");
        let mut meta = LibraryMeta {
            games: stored.games,
            builtin: stored.builtin,
            ..LibraryMeta::default()
        };
        let card = Locator::BuiltIn(BuiltInId::new("test/card-1"));
        assert!(meta.observe(&card, NOW + 9).favourite);
        assert!(!meta.dirty);
        assert!(!meta.toggle_favourite(&card));
        assert!(meta.toggle_favourite(&card));
        meta.played(&card, NOW + 60);
        assert_eq!(meta.games.len(), 1);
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
