//! The message that a game's own saves no longer reach their file (ADR-0070
//! T4, O4, O5 and B4).
//!
//! It is kept apart from the other notices. A state load reports the lost
//! file before its own "Loaded slot" notice, which would replace the message
//! at once. Any other notice therefore covers this one, and it is shown for
//! its whole time once nothing covers it.

use top_i18n::t;
use top_session::save_set::DetachReason;
use top_ui::{game_list::GameId, shell::Screen};

use super::{Desktop, input};

/// Long enough to read a paragraph.
const SECONDS: f64 = 12.;

#[derive(Debug, Default)]
pub(super) struct DetachedSaves {
    /// Each reason once per game: a game can have several save files.
    said: Vec<(Screen, GameId, DetachReason)>,
    text: String,
    /// Set when the message is first drawn uncovered.
    until: Option<f64>,
}

fn text(screen: Screen, why: DetachReason) -> String {
    let message = match why {
        DetachReason::Loaded => t!("save-detached-loaded"),
        DetachReason::Locked => t!("save-detached-locked"),
        DetachReason::Replaced => t!("save-detached-replaced"),
        DetachReason::Unfit => t!("save-detached-unfit"),
    };
    match screen {
        Screen::One => message,
        Screen::Two => format!("Screen 2: {message}"),
    }
}

impl DetachedSaves {
    fn write(&mut self) {
        let lines: Vec<_> = self
            .said
            .iter()
            .map(|(on, _, why)| text(*on, *why))
            .collect();
        self.text = lines.join("\n");
    }

    fn add(&mut self, screen: Screen, game: GameId, why: DetachReason) {
        if !self.said.contains(&(screen, game, why)) {
            self.said.push((screen, game, why));
            self.write();
        }
        self.until = None;
    }

    /// Bring the message up to date before a draw. `covered` says that another
    /// notice is on the screen. `games` are the running games: what was said
    /// about any other is dropped.
    pub(super) fn update(&mut self, now: f64, covered: bool, games: [Option<GameId>; 2]) {
        if self.said.is_empty() {
            return;
        }
        let before = self.said.len();
        self.said
            .retain(|(_, game, _)| games.contains(&Some(*game)));
        if self.said.is_empty() || self.until.is_some_and(|until| until <= now) {
            *self = Self::default();
            return;
        }
        if self.said.len() != before {
            self.write();
        }
        if covered {
            self.until = None;
        } else {
            self.until.get_or_insert(now + SECONDS);
        }
    }

    /// The message to draw and the time it ends.
    pub(super) fn shown(&self) -> Option<(&str, f64)> {
        self.until.map(|until| (self.text.as_str(), until))
    }
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    /// The launches on the two screens; each launch has its own identity.
    pub(super) fn running_ids(&self) -> [Option<GameId>; 2] {
        [
            self.game.as_ref().map(|game| game.id),
            self.compare.as_ref().map(|compare| compare.running.id),
        ]
    }

    pub(super) fn save_detached(&mut self, screen: Screen, why: DetachReason) {
        self.diagnostic(format_args!("Notice: {}", text(screen, why)));
        let [one, two] = self.running_ids();
        let game = match screen {
            Screen::One => one,
            Screen::Two => two,
        };
        if let Some(game) = game {
            self.detached_saves.add(screen, game, why);
        }
    }
}
