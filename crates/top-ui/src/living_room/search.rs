// SPDX-License-Identifier: MPL-2.0
//! Living room Search (UX-D4, ADR-0024 §2.2 and §5): find a game by name
//! with a pad alone.
//!
//! An on-screen keyboard on the left, the games whose names hold the query
//! on the right. North opens Search from Home.
//!
//! Rules:
//!
//! 1. **Live.** Every key changes the results at once: the games of the
//!    library whose titles contain the query, ignoring case, by title. An
//!    empty query lists every game.
//! 2. **Pad shortcuts.** West deletes the last character and North types a
//!    space from anywhere on the keyboard; Right past a row's last key, or
//!    Done, moves to the results; Left on a result returns to the key it
//!    left from. Back on the results returns to the keyboard; Back on the
//!    keyboard closes Search, and the focus returns to the tile that
//!    opened it.
//! 3. **Jump to a letter.** The triggers (`PagePrev`, `PageNext`) jump to
//!    the first game of the previous or next initial: `#` for a title
//!    that starts with anything but a letter A–Z, else the letter. A pill
//!    shows the letter until the next press.
//! 4. **A keyboard too.** Typed text joins the query and Backspace deletes
//!    from it; the arrow keys, Enter and Escape act as on every screen.
//! 5. **Confirm opens the page.** A result opens the game's page, never the
//!    game itself, as on Home.
//!
//! References: `docs/adr/0024-living-room.md` §2, §4 and §5;
//! `crates/top-ui/tests/living_room_mockups.rs` (`search`).
use egui::{Align2, Id, Rect, Stroke, StrokeKind, pos2, vec2};
use top_i18n::t;

use super::{
    Direction, Fit, ItemKey, LivingRoom, LivingRoomModel, LivingRoomOutput, NavSound, Screen,
    Shelf, ShelfKey, Target, cue,
    home::facts,
    paint::{Drawn, Tv, fit, float, token},
    settings::{ROW_GAP, list_row, list_top},
};
use crate::{
    design::DARK,
    game_list::{GameId, GameList},
    pad::{PadAction, PadControl},
};

/// The character rows of the keyboard, top to bottom.
const CHARACTERS: [&str; 4] = ["1234567890", "ABCDEFGHIJ", "KLMNOPQRST", "UVWXYZ-'&."];
/// The rows of the keyboard: the character rows, then Space, Delete, Clear
/// and Done.
const KEY_ROWS: u8 = 5;
/// The keys across a character row.
const COLUMNS: usize = 10;
/// A key's side, in reference pixels.
const KEY: f32 = token::TARGET;
/// Between two keys.
const KEY_GAP: f32 = 8.;
/// Between the keyboard and the results.
const COLUMN_GAP: f32 = 64.;
/// The longest query, in characters.
const QUERY_MAX: usize = 64;

/// The Search screen's state across passes.
#[derive(Debug, Default)]
pub(super) struct State {
    query: String,
    /// The initial the last jump landed on, shown until the next press.
    letter: Option<char>,
    /// The key the focus left the keyboard from.
    key: Option<Target>,
}

/// Text from a physical keyboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Typed {
    Text(String),
    /// Backspace.
    Delete,
}

/// A key of the on-screen keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Char(char),
    Space,
    Delete,
    Clear,
    Done,
}

impl Key {
    /// How many character columns the key spans.
    const fn span(self) -> usize {
        match self {
            Self::Char(_) => 1,
            Self::Space => 4,
            Self::Delete | Self::Clear | Self::Done => 2,
        }
    }

    fn label(self) -> String {
        match self {
            Self::Char(c) => c.to_string(),
            Self::Space => t!("living-room-search-space"),
            Self::Delete => t!("living-room-search-delete"),
            Self::Clear => t!("living-room-search-clear"),
            Self::Done => t!("living-room-search-done"),
        }
    }
}

fn keys(row: u8) -> Vec<Key> {
    match CHARACTERS.get(usize::from(row)) {
        Some(characters) => characters.chars().map(Key::Char).collect(),
        None => vec![Key::Space, Key::Delete, Key::Clear, Key::Done],
    }
}

fn key_target(row: u8, index: usize) -> Target {
    Target {
        shelf: ShelfKey::Keys(row),
        item: ItemKey::Choice(index),
    }
}

/// The key a target names.
fn key_at(target: Target) -> Option<Key> {
    let (ShelfKey::Keys(row), ItemKey::Choice(index)) = (target.shelf, target.item) else {
        return None;
    };
    keys(row).get(index).copied()
}

/// The games whose titles contain `query`, ignoring case, by title.
fn results(library: &GameList, query: &str) -> Vec<GameId> {
    let needle = query.trim().to_lowercase();
    let mut games: Vec<(String, GameId)> = library
        .tv_games()
        .map(|game| (game.title.to_lowercase(), game.id))
        .filter(|(title, _)| title.contains(&needle))
        .collect();
    games.sort();
    games.into_iter().map(|(_, id)| id).collect()
}

/// A title's initial for jumping: its first letter A–Z, else `#`.
fn initial(library: &GameList, id: GameId) -> char {
    library
        .tv_game(id)
        .and_then(|game| game.title.trim_start().chars().next())
        .filter(char::is_ascii_alphabetic)
        .map_or('#', |c| c.to_ascii_uppercase())
}

/// Where a trigger jumps from the result at `at`: the first game of the
/// next initial, or of the current one (when not on it already) or the
/// previous one.
fn jump(initials: &[char], at: Option<usize>, forward: bool) -> Option<usize> {
    let last = initials.len().checked_sub(1)?;
    let Some(at) = at.map(|at| at.min(last)) else {
        return Some(if forward { 0 } else { start_of(initials, last) });
    };
    if forward {
        (at + 1..initials.len()).find(|&next| initials[next] != initials[at])
    } else {
        let start = start_of(initials, at);
        if start < at {
            Some(start)
        } else {
            start
                .checked_sub(1)
                .map(|previous| start_of(initials, previous))
        }
    }
}

/// The first index of the run of equal initials that holds `at`.
fn start_of(initials: &[char], at: usize) -> usize {
    let mut start = at;
    while start > 0 && initials[start - 1] == initials[at] {
        start -= 1;
    }
    start
}

fn shelves(found: &[GameId], fit: Fit) -> Vec<Shelf> {
    let mut shelves: Vec<Shelf> = (0..KEY_ROWS)
        .map(|row| {
            let count = keys(row).len();
            Shelf {
                key: ShelfKey::Keys(row),
                items: (0..count).map(ItemKey::Choice).collect(),
                vertical: false,
                visible: count,
            }
        })
        .collect();
    shelves.push(Shelf {
        key: ShelfKey::Results,
        items: found.iter().copied().map(ItemKey::Game).collect(),
        vertical: true,
        visible: fit.results,
    });
    shelves
}

impl LivingRoom {
    /// Opens Search over the front screen, with an empty query and the
    /// focus on its first key.
    pub fn open_search(&mut self) {
        self.search = State::default();
        self.focus.push(Screen::Search);
    }

    /// The query typed so far.
    #[must_use]
    pub fn search_query(&self) -> &str {
        &self.search.query
    }

    /// The initial the last trigger jumped to, while its pill shows.
    #[must_use]
    pub fn search_letter(&self) -> Option<char> {
        self.search.letter
    }

    pub(super) fn search_shelves(&self, library: &GameList, fit: Fit) -> Vec<Shelf> {
        shelves(&results(library, &self.search.query), fit)
    }

    /// Typed text and Backspace from a physical keyboard.
    pub(super) fn search_type(&mut self, typed: Vec<Typed>) {
        for typed in typed {
            match typed {
                Typed::Text(text) => {
                    for c in text.chars().filter(|c| !c.is_control()) {
                        self.type_char(c);
                    }
                }
                Typed::Delete => {
                    self.search.query.pop();
                }
            }
            self.search.letter = None;
        }
    }

    fn type_char(&mut self, c: char) {
        if self.search.query.chars().count() < QUERY_MAX {
            self.search.query.push(c);
        }
    }

    /// A pad action on Search. Returns whether Search used it.
    #[allow(clippy::too_many_lines)] // One arm per pad action, side by side.
    pub(super) fn search_act(
        &mut self,
        action: PadAction,
        library: &GameList,
        model: &LivingRoomModel<'_>,
        fit: Fit,
        out: &mut LivingRoomOutput,
    ) -> bool {
        let found = results(library, &self.search.query);
        let shelves = shelves(&found, fit);
        self.focus.validate(&shelves);
        let Some(target) = self.focus.target() else {
            return false;
        };
        let on_results = target.shelf == ShelfKey::Results;
        if !matches!(action, PadAction::PagePrev | PadAction::PageNext) {
            self.search.letter = None;
        }
        match action {
            PadAction::Up | PadAction::Down => {
                let last_row = target.shelf == ShelfKey::Keys(KEY_ROWS - 1);
                let moved = if action == PadAction::Up {
                    self.focus.step(Direction::Up, &shelves)
                } else {
                    !last_row && self.focus.step(Direction::Down, &shelves)
                };
                cue(out, moved);
            }
            PadAction::Left => {
                let moved = if on_results {
                    self.leave_results(&shelves)
                } else {
                    self.focus.step(Direction::Left, &shelves)
                };
                cue(out, moved);
            }
            PadAction::Right => {
                let moved = !on_results
                    && (self.focus.step(Direction::Right, &shelves)
                        || self.enter_results(target, &found, &shelves));
                cue(out, moved);
            }
            PadAction::Confirm => match (target.item, key_at(target)) {
                (ItemKey::Game(id), _) => {
                    out.sounds.push(NavSound::Select);
                    self.open_page(id, library, model, fit);
                }
                (_, Some(key)) => {
                    out.sounds.push(NavSound::Select);
                    self.press_key(key, target, &found, &shelves);
                }
                _ => out.sounds.push(NavSound::Error),
            },
            PadAction::Details => {
                out.sounds.push(NavSound::Select);
                self.search.query.pop();
            }
            PadAction::Search => {
                out.sounds.push(NavSound::Select);
                self.type_char(' ');
            }
            PadAction::PagePrev | PadAction::PageNext => {
                let initials: Vec<char> = found.iter().map(|id| initial(library, *id)).collect();
                let at = match target.item {
                    ItemKey::Game(id) if on_results => found.iter().position(|game| *game == id),
                    _ => None,
                };
                if let Some(next) = jump(&initials, at, action == PadAction::PageNext)
                    && let Some(&id) = found.get(next)
                {
                    if !on_results {
                        self.search.key = Some(target);
                    }
                    let result = Target {
                        shelf: ShelfKey::Results,
                        item: ItemKey::Game(id),
                    };
                    self.focus.set_target(result, &shelves);
                    self.search.letter = initials.get(next).copied();
                    out.sounds.push(NavSound::Move);
                } else {
                    out.sounds.push(NavSound::Error);
                }
            }
            PadAction::Back => {
                out.sounds.push(NavSound::Back);
                if on_results {
                    self.leave_results(&shelves);
                } else {
                    self.focus.pop();
                }
            }
            _ => return false,
        }
        true
    }

    fn press_key(&mut self, key: Key, target: Target, found: &[GameId], shelves: &[Shelf]) {
        match key {
            Key::Char(c) => self.type_char(c),
            Key::Space => self.type_char(' '),
            Key::Delete => {
                self.search.query.pop();
            }
            Key::Clear => self.search.query.clear(),
            Key::Done => {
                self.enter_results(target, found, shelves);
            }
        }
    }

    /// Moves the focus to the first result shown, remembering the key.
    /// Returns whether it moved: false when nothing matches.
    fn enter_results(&mut self, from: Target, found: &[GameId], shelves: &[Shelf]) -> bool {
        let start = self.focus.start(ShelfKey::Results);
        let Some(&id) = found.get(start).or_else(|| found.first()) else {
            return false;
        };
        self.search.key = Some(from);
        let result = Target {
            shelf: ShelfKey::Results,
            item: ItemKey::Game(id),
        };
        self.focus.set_target(result, shelves)
    }

    /// Returns the focus to the key it left the keyboard from. Returns
    /// whether it moved.
    fn leave_results(&mut self, shelves: &[Shelf]) -> bool {
        let key = self
            .search
            .key
            .filter(|key| key_at(*key).is_some())
            .unwrap_or(key_target(1, COLUMNS - 1));
        self.focus.set_target(key, shelves)
    }

    /// Draws Search. Returns the key or result the pointer clicked.
    pub(super) fn draw_search(
        &self,
        tv: &mut Tv<'_>,
        library: &GameList,
        shelves: &[Shelf],
    ) -> Option<Target> {
        tv.painter.rect_filled(tv.screen, 0, DARK.sunken);
        tv.top_bar(&t!("living-room-search-title"));
        let left = tv.safe.left() + tv.px(token::GUTTER);
        let top = list_top(tv);
        let width = keyboard_width(tv);
        let field = Rect::from_min_size(pos2(left, top), vec2(width, tv.px(token::TARGET)));
        tv.painter.rect(
            field,
            token::RADIUS,
            DARK.panel,
            Stroke::new(tv.px(2.), DARK.border_strong),
            StrokeKind::Inside,
        );
        let query = &self.search.query;
        let (words, ink) = if query.is_empty() {
            (t!("living-room-search-placeholder"), DARK.muted)
        } else {
            (format!("{query}_"), DARK.strong)
        };
        tv.text(
            field.left_center() + vec2(tv.px(token::GUTTER), 0.),
            Align2::LEFT_CENTER,
            &words,
            (token::BODY, !query.is_empty()),
            ink,
            field.width() - tv.px(2. * token::GUTTER),
        );
        let found: Vec<GameId> = shelves
            .iter()
            .find(|shelf| shelf.key == ShelfKey::Results)
            .map(|shelf| {
                shelf
                    .items
                    .iter()
                    .filter_map(|item| match item {
                        ItemKey::Game(id) => Some(*id),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let count = t!("living-room-search-count", count = found.len());
        let mut clicked = self.draw_keys(tv, &count);
        clicked = self.draw_results(tv, library, shelves, &found).or(clicked);
        let on_results = self
            .focus
            .target()
            .is_some_and(|target| target.shelf == ShelfKey::Results);
        let mut hints = vec![
            (
                PadControl::South,
                if on_results {
                    t!("living-room-hint-open")
                } else {
                    t!("living-room-hint-type")
                },
            ),
            (PadControl::East, t!("living-room-hint-back")),
            (PadControl::West, t!("living-room-hint-delete")),
            (PadControl::North, t!("living-room-hint-space")),
        ];
        if !found.is_empty() {
            hints.push((PadControl::RightTrigger, t!("living-room-hint-letter")));
        }
        tv.hint_bar(&hints);
        clicked
    }

    fn draw_keys(&self, tv: &mut Tv<'_>, count: &str) -> Option<Target> {
        let left = tv.safe.left() + tv.px(token::GUTTER);
        let top = keys_top(tv);
        let step = tv.px(KEY + KEY_GAP);
        let focused = self.focus.target();
        let query = if self.search.query.is_empty() {
            t!("living-room-search-placeholder")
        } else {
            self.search.query.clone()
        };
        let description = t!("living-room-search-key-help", query = query, count = count);
        let mut clicked = None;
        for row in 0..KEY_ROWS {
            let mut column = 0;
            for (index, key) in keys(row).into_iter().enumerate() {
                let target = key_target(row, index);
                let span = key.span();
                let rect = Rect::from_min_size(
                    pos2(left + float(column) * step, top + f32::from(row) * step),
                    vec2(float(span) * step - tv.px(KEY_GAP), tv.px(KEY)),
                );
                column += span;
                let label = key.label();
                let drawn = key_button(
                    tv,
                    Id::unique(("living room", Screen::Search, target)),
                    rect,
                    &label,
                    &description,
                    focused == Some(target),
                );
                if drawn.clicked {
                    clicked = Some(target);
                }
            }
        }
        clicked
    }

    fn draw_results(
        &self,
        tv: &mut Tv<'_>,
        library: &GameList,
        shelves: &[Shelf],
        found: &[GameId],
    ) -> Option<Target> {
        let column = results_left(tv);
        let width = tv.safe.right() - tv.px(token::GUTTER) - column;
        let top = list_top(tv);
        let heading = tv.text(
            pos2(column, top + tv.px(token::TARGET) / 2.),
            Align2::LEFT_CENTER,
            &t!("living-room-search-count", count = found.len()),
            (token::TITLE, true),
            DARK.strong,
            width - tv.px(token::TARGET + token::GAP),
        );
        if let Some(letter) = self.search.letter {
            let side = tv.px(token::TARGET);
            let pill = Rect::from_min_size(
                pos2(heading.right() + tv.px(token::GAP), top),
                vec2(side, side),
            );
            tv.painter.rect_filled(pill, token::RADIUS, DARK.accent);
            tv.text(
                pill.center(),
                Align2::CENTER_CENTER,
                &letter.to_string(),
                (token::TITLE, true),
                DARK.on_accent,
                side,
            );
        }
        let rows_top = keys_top(tv);
        if found.is_empty() {
            tv.lines(
                pos2(column, rows_top),
                Align2::LEFT_TOP,
                &t!("living-room-search-empty"),
                (token::BODY, false),
                DARK.text,
                (width, 3),
            );
            return None;
        }
        let shelf = shelves
            .iter()
            .find(|shelf| shelf.key == ShelfKey::Results)?;
        let start = self.focus.start(ShelfKey::Results);
        let focused = self.focus.target();
        let mut clicked = None;
        for (line, item) in shelf
            .items
            .iter()
            .skip(start)
            .take(shelf.visible.max(1))
            .enumerate()
        {
            let ItemKey::Game(id) = *item else {
                continue;
            };
            let Some(game) = library.tv_game(id) else {
                continue;
            };
            let target = Target {
                shelf: ShelfKey::Results,
                item: *item,
            };
            let rect = Rect::from_min_size(
                pos2(
                    column,
                    rows_top + float(line) * tv.px(token::TARGET + ROW_GAP),
                ),
                vec2(width, tv.px(token::TARGET)),
            );
            let about = facts(game);
            let drawn = list_row(
                tv,
                Id::unique(("living room", Screen::Search, target)),
                rect,
                &game.title,
                Some(game.catalogue_system.info().label),
                Some(&about),
                (focused == Some(target), false),
            );
            if drawn.clicked {
                clicked = Some(target);
            }
        }
        clicked
    }
}

/// One key: a focus target with its label centred.
fn key_button(
    tv: &mut Tv<'_>,
    id: Id,
    rect: Rect,
    label: &str,
    description: &str,
    focused: bool,
) -> Drawn {
    let drawn = tv.target(id, label, Some(description), rect, focused);
    let (fill, ink) = if focused {
        (DARK.hover, DARK.strong)
    } else {
        (DARK.raised, DARK.text)
    };
    tv.painter.rect(
        drawn.rect,
        token::RADIUS,
        fill,
        Stroke::new(tv.px(2.), DARK.border),
        StrokeKind::Inside,
    );
    tv.text(
        drawn.rect.center(),
        Align2::CENTER_CENTER,
        label,
        (token::BODY, true),
        ink,
        drawn.rect.width() - tv.px(8.),
    );
    if focused {
        tv.ring(drawn.rect);
    }
    drawn
}

/// The keyboard's width, in points.
fn keyboard_width(tv: &Tv<'_>) -> f32 {
    float(COLUMNS) * tv.px(KEY + KEY_GAP) - tv.px(KEY_GAP)
}

/// The top of the first key row, in points: under the query.
fn keys_top(tv: &Tv<'_>) -> f32 {
    list_top(tv) + tv.px(token::TARGET + token::GAP)
}

/// The left of the results, in points.
fn results_left(tv: &Tv<'_>) -> f32 {
    tv.safe.left() + tv.px(token::GUTTER) + keyboard_width(tv) + tv.px(COLUMN_GAP)
}

/// How many results the screen shows.
pub(super) fn fit_results(tv: &Tv<'_>) -> usize {
    fit(
        tv.hint_top() - keys_top(tv),
        tv.px(token::TARGET),
        tv.px(ROW_GAP),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triggers_jump_between_initials() {
        let initials = ['#', '#', 'A', 'A', 'A', 'C', 'Z'];
        assert_eq!(jump(&initials, None, true), Some(0));
        assert_eq!(jump(&initials, None, false), Some(6));
        assert_eq!(jump(&initials, Some(0), true), Some(2));
        assert_eq!(jump(&initials, Some(3), true), Some(5));
        assert_eq!(jump(&initials, Some(6), true), None);
        // Back to the start of the run, then to the run before.
        assert_eq!(jump(&initials, Some(4), false), Some(2));
        assert_eq!(jump(&initials, Some(2), false), Some(0));
        assert_eq!(jump(&initials, Some(0), false), None);
        assert_eq!(jump(&[], None, true), None);
    }

    #[test]
    fn the_keyboard_rows_span_ten_columns() {
        for row in 0..KEY_ROWS {
            let span: usize = keys(row).into_iter().map(Key::span).sum();
            assert_eq!(span, COLUMNS, "row {row}");
        }
        assert_eq!(key_at(key_target(1, 0)), Some(Key::Char('A')));
        assert_eq!(key_at(key_target(4, 3)), Some(Key::Done));
        assert_eq!(key_at(key_target(4, 4)), None);
    }
}
