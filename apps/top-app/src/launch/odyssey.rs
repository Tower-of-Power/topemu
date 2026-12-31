// SPDX-License-Identifier: MPL-2.0
//! Starting a game card of the Magnavox Odyssey (ADR-0047).
//!
//! A card is wiring and holds no program, so all twelve are in the build and
//! there is no file to open (ADR-0066 §3.1).

use std::{
    io,
    num::NonZeroU64,
    sync::{Arc, LazyLock},
};

use top_content::{BuiltInId, Family};
use top_host_api::{OptionCategory, OptionDef};
use top_i18n::t;
use top_runtime::{
    Clock, FrameReceiver, Runtime, RuntimeOptions,
    config::Config,
    launch::odyssey::{self as rt, Card, Console},
    movie::BenchMovie,
};
use top_session::{
    OdysseySession,
    odyssey::{ODYSSEY_RUN_KEY, odyssey_option_schema},
};
use top_ui::{settings::DataFolder, shell::BoardSource};

use super::{
    BoardStatus, Launch, Refusal, Staged,
    replay::{self, Replays},
};
use crate::{
    folders::{Folders, GameFiles},
    library::built_in::Entry,
    load_error::{Problem, ProblemKind},
};

const GENERAL: &str = "general";

/// The id of a card is permanent: the player's marks are stored under it.
const CARDS: [(Card, BuiltInId, &str, &str); 12] = [
    (
        Card::Card1,
        BuiltInId::new("odyssey/card-1"),
        "game-odyssey-card-1",
        "game-odyssey-notes-1",
    ),
    (
        Card::Card2,
        BuiltInId::new("odyssey/card-2"),
        "game-odyssey-card-2",
        "game-odyssey-notes-2",
    ),
    (
        Card::Card3,
        BuiltInId::new("odyssey/card-3"),
        "game-odyssey-card-3",
        "game-odyssey-notes-3",
    ),
    (
        Card::Card4,
        BuiltInId::new("odyssey/card-4"),
        "game-odyssey-card-4",
        "game-odyssey-notes-4",
    ),
    (
        Card::Card5,
        BuiltInId::new("odyssey/card-5"),
        "game-odyssey-card-5",
        "game-odyssey-notes-5",
    ),
    (
        Card::Card6,
        BuiltInId::new("odyssey/card-6"),
        "game-odyssey-card-6",
        "game-odyssey-notes-6",
    ),
    (
        Card::Card7,
        BuiltInId::new("odyssey/card-7"),
        "game-odyssey-card-7",
        "game-odyssey-notes-7",
    ),
    (
        Card::Card8,
        BuiltInId::new("odyssey/card-8"),
        "game-odyssey-card-8",
        "game-odyssey-notes-8",
    ),
    (
        Card::Card9,
        BuiltInId::new("odyssey/card-9"),
        "game-odyssey-card-9",
        "game-odyssey-notes-9",
    ),
    (
        Card::Card10,
        BuiltInId::new("odyssey/card-10"),
        "game-odyssey-card-10",
        "game-odyssey-notes-10",
    ),
    (
        Card::Card11,
        BuiltInId::new("odyssey/card-11"),
        "game-odyssey-card-11",
        "game-odyssey-notes-11",
    ),
    (
        Card::Card12,
        BuiltInId::new("odyssey/card-12"),
        "game-odyssey-card-12",
        "game-odyssey-notes-12",
    ),
];

/// The titles this family has in the build.
pub(crate) fn entries() -> Vec<Entry> {
    CARDS
        .iter()
        .map(|&(card, id, name, notes)| Entry {
            id,
            name,
            names: &[],
            box_contents: Some(notes),
            content: rt::content(card),
            key: rt::card_key(card),
            start: stage,
        })
        .collect()
}

fn card(entry: &Entry) -> Option<Card> {
    let row = CARDS.iter().find(|(_, id, ..)| *id == entry.id);
    row.map(|(card, ..)| *card)
}

/// The rows of the Odyssey settings page.
pub(crate) fn options() -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let mut rows = odyssey_option_schema();
    for row in &mut rows {
        row.category = Some(GENERAL.into());
    }
    let general = OptionCategory {
        key: GENERAL.into(),
        label: "General".into(),
        description: String::new(),
    };
    (vec![general], rows)
}

/// A console with a card in it, ready to start.
#[derive(Clone)]
pub(crate) struct OdysseyStart(Console);

impl OdysseyStart {
    /// The board run, in the words of its option.
    pub(super) fn board_label(&self) -> &'static str {
        static LABELS: LazyLock<Vec<OptionDef>> = LazyLock::new(odyssey_option_schema);
        let chosen = top_session::odyssey::odyssey_run_key(self.0.run);
        LABELS
            .iter()
            .filter(|row| row.key == ODYSSEY_RUN_KEY)
            .flat_map(|row| &row.values)
            .find(|value| value.key == chosen)
            .map_or("", |value| value.label.as_str())
    }

    fn boot(&self) -> io::Result<OdysseySession> {
        OdysseySession::boot(self.0, NonZeroU64::MIN)
            .map_err(|error| io::Error::other(format!("Magnavox Odyssey: {error:?}")))
    }

    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
    ) -> io::Result<(Runtime, top_runtime::FrameReceiver)> {
        let start = self.clone();
        Runtime::spawn_with(clock, None, options, move |_| start.boot())
    }
}

impl<C: Clock + Send + 'static> Replays<C> for OdysseyStart {
    fn replay(
        &self,
        movie: Arc<BenchMovie>,
        clock: C,
        options: RuntimeOptions,
        _: Vec<u8>,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        let links = self.0.links;
        Runtime::spawn_with(clock, None, options, move |_| {
            let session = rt::from_movie(&movie).map_err(replay::refused)?;
            // The movie brings its own card, which is not the running game's.
            if session.config().links == links {
                Ok(session)
            } else {
                Err(io::Error::other(t!("shell-notice-movie-other-card")))
            }
        })
    }
}

/// Prepare a card before the running game is touched.
#[allow(clippy::result_large_err)] // Cold launch-error path.
fn stage(config: &Config, folders: &Folders, entry: &Entry) -> Result<Staged, Refusal> {
    let refuse = |key, problem| Refusal::of(entry.id.into(), key, problem);
    let Some(card) = card(entry) else {
        let problem = Problem::typed(ProblemKind::NotInLibrary, "", entry.id.as_str());
        return Err(refuse(None, problem));
    };
    let key = entry.key.clone();
    let start = OdysseyStart(rt::for_card(card, config));
    // A trial start, so that a refusal leaves the running game alone.
    start.boot().map_err(|error| {
        let problem = Problem::typed(ProblemKind::CouldNotStart, "", error.to_string());
        refuse(Some(key.clone()), problem)
    })?;
    let label = start.board_label();
    Ok(Staged {
        trace: crate::load_trace::Trace::default(),
        discovery: None,
        mdplus: None,
        mdplus_off: None,
        patch_title: None,
        content: Vec::new(),
        // The loader puts the entry's id here (ADR-0066 §2.8).
        locator: entry.id.into(),
        files: save_files(folders, config, &key),
        key,
        board: BoardStatus {
            short: label.into(),
            full: label.into(),
            source: BoardSource::Odyssey {
                run: top_session::odyssey::odyssey_run_key(start.0.run),
                rifle: start.0.rifle,
            },
            sms_profile: None,
        },
        svp_cartridge_boot: false,
        movie: None,
        family: Family::Odyssey,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Odyssey(Box::new(start)),
        // Nothing in the console keeps its state without power.
        save_enabled: false,
        bytes: Vec::new(),
    })
}

/// Savestate paths of one card. The key has the family's name in it already.
/// The save path is never written.
pub(crate) fn save_files(folders: &Folders, config: &Config, key: &str) -> GameFiles {
    let saves = folders.path(DataFolder::Saves, config);
    let states = folders.path(DataFolder::States, config);
    GameFiles {
        save: saves.join(format!("{key}.sav")),
        slots: std::array::from_fn(|i| states.join(format!("{key}.slot{}.state", i + 1))),
        notice: None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use top_content::Locator;
    use top_runtime::content_key;

    use super::*;

    #[test]
    fn twelve_cards_have_twelve_ids_names_and_keys() {
        let entries = entries();
        let locale = top_i18n::LocaleSnapshot::source();
        let mut seen: [HashSet<String>; 3] = std::array::from_fn(|_| HashSet::new());
        for (number, entry) in (1..).zip(&entries) {
            assert_eq!(entry.id.as_str(), format!("odyssey/card-{number}"));
            assert_eq!(card(entry).unwrap().number(), number);
            let key = entry.key.clone();
            assert!(content_key::is_odyssey_card(&key), "{key}");
            let name = locale.t(entry.name);
            assert!(name.contains(&format!("{number:02}")), "{name}");
            // `t` gives the id back when there is no such message.
            let notes = entry.box_contents.unwrap();
            assert_eq!(notes, format!("game-odyssey-notes-{number}"));
            assert_ne!(locale.t(notes), notes);
            for (seen, text) in seen.iter_mut().zip([entry.name.to_owned(), key, name]) {
                assert!(seen.insert(text.clone()), "{text} twice");
            }
        }
        assert_eq!(entries.len(), 12);
    }

    #[test]
    fn a_card_starts_with_no_file_and_no_folder_of_games() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_path_buf());
        for (card, entry) in Card::ALL.into_iter().zip(entries()) {
            let staged = stage(&Config::default(), &folders, &entry)
                .unwrap_or_else(|refusal| panic!("{}", refusal.problem.summary));
            assert_eq!(staged.locator, Locator::BuiltIn(entry.id));
            assert_eq!(staged.key, entry.key);
            let slot = staged.files.slots[0].file_name().unwrap();
            assert_eq!(slot.to_str(), Some(&*format!("{}.slot1.state", staged.key)));
            assert!(staged.bytes.is_empty() && !staged.save_enabled);
            // The two cards of the rifle games start with the rifle.
            let Launch::Odyssey(start) = &staged.launch else {
                panic!("another machine");
            };
            let session = start.boot().unwrap();
            assert_eq!(session.config().links, card.links().canonical());
            assert_eq!(staged.key, rt::card_key(card));
            let shooting = ["odyssey/card-9", "odyssey/card-10"].contains(&entry.id.as_str());
            assert_eq!(start.0.rifle, shooting, "{}", entry.id.as_str());
            assert_eq!(
                staged.board.source,
                BoardSource::Odyssey {
                    run: "blak-2",
                    rifle: shooting,
                }
            );
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_cards_own_settings_win_and_do_not_change_its_key() {
        let mut config = Config::default();
        let key = rt::card_key(Card::Card3);
        let board = |config: &Config| {
            OdysseyStart(rt::for_card(Card::Card3, config))
                .board_label()
                .to_owned()
        };
        let stock = board(&config);
        config.options.insert(ODYSSEY_RUN_KEY.into(), "bk12".into());
        let general = board(&config);
        assert_ne!(general, stock);
        config
            .game_options
            .entry(key.clone())
            .or_default()
            .insert(ODYSSEY_RUN_KEY.into(), "blak-1".into());
        assert!(![stock.clone(), general].contains(&board(&config)));
        config
            .game_options
            .get_mut(&key)
            .unwrap()
            .insert(ODYSSEY_RUN_KEY.into(), "of-the-future".into());
        assert_eq!(board(&config), stock);

        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_path_buf());
        let staged = stage(&config, &folders, &entries()[2]).ok().unwrap();
        assert_eq!(staged.key, key);
    }
}
