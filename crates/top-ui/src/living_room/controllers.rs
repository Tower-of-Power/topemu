// SPDX-License-Identifier: MPL-2.0
//! Living room Controllers (UX-D4, ADR-0024 §2.2 and §5): who plays on which
//! port of a console, and with which buttons, set from the sofa.
//!
//! The screen draws the Controls tab's model (UX-A10,
//! `settings::controls_model`) with 10-foot widgets: one card per player
//! across the top, then the chosen player's rows. It keeps the desktop's
//! capture state (`settings::controls::State`), so a capture, a guided
//! setup and test mode end exactly as they do in the Settings window, and
//! the host answers them the same way.
//!
//! Rules:
//!
//! 1. **Same model, same edits.** Cards, rows, conflicts and badges come
//!    from [`ControlsPage`] for [`TvSettings::system`]; swaps, resets and
//!    conflict answers leave as [`SettingsEdit::Binding`], applied live.
//! 2. **Press to answer.** "Assign by press", a button row and each step
//!    of "Set up all buttons" wait for the next press, shown full screen.
//!    While one waits, or while test mode lights the rows a press drives,
//!    every pad action is the answer: none moves the focus. Guide (or
//!    Escape) cancels; buttons already set by a guided setup stay set.
//! 3. **One press, one effect.** The press that ends a capture or test mode
//!    is swallowed for the pass it reaches the screen in.
//! 4. **Conflicts first.** When a capture moved a control away from another
//!    row, Swap and Keep both lead the rows and take the focus.
//! 5. **Positional words.** Badges follow the player's pad; the words a
//!    screen reader hears stay positional (ADR-0024 §5.4).
//!
//! References: `docs/adr/0024-living-room.md` §2, §4 and §5.4;
//! `crates/top-ui/src/settings/controls_model.rs`;
//! `crates/top-ui/tests/living_room_mockups.rs` (`controllers`).
use egui::{Align2, Color32, Id, Rect, pos2, vec2};
use top_i18n::t;

use super::{
    Direction, Fit, ItemKey, LivingRoom, LivingRoomOutput, NavSound, Screen, Shelf, ShelfKey,
    Target, cue, cue_select,
    paint::{Tv, fit, float, token},
    settings::{ROW_GAP, TvSettings, list_row, list_top},
};
use crate::{
    design::DARK,
    game_list::System,
    pad::{PadAction, PadControl},
    settings::{
        BindingEdit, BindingTarget, ConflictChoice, ControlsPage, ControlsState, GuidedSetup,
        PlayerCard, SettingsEdit,
        controls_model::{glyph_family, player_title},
    },
};

/// A player card's size, in reference pixels.
const CARD_WIDTH: f32 = 400.;
const CARD_HEIGHT: f32 = 2. * token::TARGET;
/// The note under the rows, in lines.
const NOTE_ROWS: usize = 2;

/// The Controllers screen's state across passes.
#[derive(Default)]
pub(super) struct State {
    /// The player shown, by index into [`ControlsPage::players`].
    card: usize,
    /// The desktop's capture state: what waits for a press, test mode and
    /// the last outcome.
    capture: ControlsState,
    /// The conflict the focus already moved to.
    conflict_seen: bool,
}

/// One row under the cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    /// Settle the conflict: the other row takes the captured row's old
    /// control.
    Swap,
    /// Settle the conflict: the control presses both rows.
    KeepBoth,
    /// Give this player the controller of the next button pressed.
    Assign,
    /// Exchange controllers with the player on this card.
    SwapWith(usize),
    /// "Set up all buttons".
    Guided,
    /// Test mode.
    Test,
    /// Return the port to its default buttons.
    Reset,
    /// One button of the port, by its row in [`PortBindings::rows`](crate::settings::PortBindings).
    Binding(usize),
}

/// The controls page of `system`, once the host resolved it.
fn page_of<'s>(settings: Option<&'s TvSettings<'_>>, system: System) -> Option<&'s ControlsPage> {
    settings
        .filter(|settings| settings.system == Some(system))
        .and_then(|settings| settings.model.controls)
}

/// The card shown: the remembered one, within the cards there are.
fn shown_card(state: &State, page: &ControlsPage) -> usize {
    state.card.min(page.players.len().saturating_sub(1))
}

fn row_list(page: &ControlsPage, card: usize) -> Vec<Row> {
    let mut rows = Vec::new();
    if let Some(conflict) = &page.conflict {
        if conflict.can_swap {
            rows.push(Row::Swap);
        }
        rows.push(Row::KeepBoth);
    }
    let Some(player) = page.players.get(card) else {
        return rows;
    };
    rows.push(Row::Assign);
    rows.extend(
        (0..page.players.len())
            .filter(|other| *other != card)
            .map(Row::SwapWith),
    );
    let buttons = page
        .ports
        .get(player.port)
        .map_or(0, |port| port.rows.len());
    if buttons > 0 {
        rows.extend([Row::Guided, Row::Test]);
    }
    rows.push(Row::Reset);
    rows.extend((0..buttons).map(Row::Binding));
    rows
}

fn shelf_list(page: Option<&ControlsPage>, card: usize, fit: Fit) -> Vec<Shelf> {
    let players = page.map_or(0, |page| page.players.len());
    let rows = page.map_or(0, |page| row_list(page, card).len());
    vec![
        Shelf {
            key: ShelfKey::Players,
            items: (0..players).map(ItemKey::Choice).collect(),
            vertical: false,
            visible: fit.players,
        },
        Shelf {
            key: ShelfKey::Rows,
            items: (0..rows).map(ItemKey::Choice).collect(),
            vertical: true,
            visible: fit.controls,
        },
    ]
}

fn card_target(card: usize) -> Target {
    Target {
        shelf: ShelfKey::Players,
        item: ItemKey::Choice(card),
    }
}

const FIRST_ROW: Target = Target {
    shelf: ShelfKey::Rows,
    item: ItemKey::Choice(0),
};

/// The control a button row has: the controller's, else the keyboard's.
fn binding_value(page: &ControlsPage, port: usize, index: usize) -> Option<String> {
    let row = page.ports.get(port)?.rows.get(index)?;
    let control = row
        .controller
        .clone()
        .or_else(|| row.keyboard.clone())
        .unwrap_or_else(|| t!("controls-howto-unbound"));
    Some(match &row.badge {
        Some(badge) if row.controller.is_some() => format!("{badge} · {control}"),
        _ => control,
    })
}

/// A row's name, its value and its description for the accessibility
/// tree.
fn describe(row: Row, page: &ControlsPage, card: usize) -> (String, Option<String>, String) {
    let port = page.players.get(card).map_or(0, |player| player.port);
    let player = player_title(port);
    match row {
        Row::Swap => (
            t!("living-room-controllers-conflict-swap"),
            None,
            page.conflict
                .as_ref()
                .map(|conflict| conflict.message.clone())
                .unwrap_or_default(),
        ),
        Row::KeepBoth => (
            t!("living-room-controllers-conflict-keep"),
            None,
            page.conflict
                .as_ref()
                .map(|conflict| conflict.message.clone())
                .unwrap_or_default(),
        ),
        Row::Assign => (
            t!("living-room-controllers-assign"),
            page.players.get(card).map(PlayerCard::controller),
            t!("living-room-controllers-assign-help", player = player),
        ),
        Row::SwapWith(other) => {
            let other = page
                .players
                .get(other)
                .map_or_else(String::new, PlayerCard::title);
            (
                t!("living-room-controllers-swap", player = other.as_str()),
                None,
                t!("living-room-controllers-swap-help", player = other),
            )
        }
        Row::Guided => (
            t!("living-room-controllers-guided"),
            None,
            t!("living-room-controllers-guided-help"),
        ),
        Row::Test => (
            t!("living-room-controllers-test"),
            None,
            t!("living-room-controllers-test-help"),
        ),
        Row::Reset => (
            t!("living-room-controllers-reset"),
            None,
            t!("living-room-controllers-reset-help", player = player),
        ),
        Row::Binding(index) => {
            let action = page
                .ports
                .get(port)
                .and_then(|bindings| bindings.rows.get(index))
                .map(|row| row.action.clone())
                .unwrap_or_default();
            (
                action,
                binding_value(page, port, index),
                t!("living-room-controllers-binding-help"),
            )
        }
    }
}

impl LivingRoom {
    /// Opens a console's Controllers screen over the front screen, on its
    /// first player.
    pub fn open_controllers(&mut self, system: System) {
        self.controllers = State::default();
        self.focus.push(Screen::Controllers(system));
    }

    /// Whether the Controllers screen is in front: the host routes
    /// captures, test presses and notes here instead of the Settings
    /// window.
    #[must_use]
    pub fn controllers_open(&self) -> bool {
        matches!(self.focus.screen(), Screen::Controllers(_))
    }

    /// The button row waiting for a press. The host answers with
    /// [`Self::finish_capture`].
    #[must_use]
    pub fn capturing(&self) -> Option<BindingTarget> {
        self.controllers_open()
            .then(|| self.controllers.capture.capturing())
            .flatten()
    }

    /// The port waiting for "Assign by press". The host gives it the
    /// controller of the next pad button pressed, then answers with
    /// [`Self::finish_capture`].
    #[must_use]
    pub fn assigning_pad(&self) -> Option<usize> {
        self.controllers_open()
            .then(|| self.controllers.capture.assigning_pad())
            .flatten()
    }

    /// Test mode is on: the host lights the rows of each press and ends it
    /// with [`Self::stop_test_mode`].
    #[must_use]
    pub fn testing_controls(&self) -> bool {
        self.controllers_open() && self.controllers.capture.testing()
    }

    /// The guided "Set up all buttons" in progress. Its current row is
    /// [`Self::capturing`].
    #[must_use]
    pub fn guided_setup(&self) -> Option<&GuidedSetup> {
        if self.controllers_open() {
            self.controllers.capture.guided()
        } else {
            None
        }
    }

    /// The host answered the capture; a guided setup moves to its next
    /// row at once.
    pub fn finish_capture(&mut self, outcome: impl Into<String>) {
        self.controllers.capture.finish(outcome.into());
    }

    /// Escape during a capture: end it, and a guided setup with it.
    pub fn cancel_capture(&mut self, outcome: impl Into<String>) {
        self.controllers.capture.cancel(outcome.into());
    }

    /// Leave test mode. The press that ended it does not reach the screen.
    pub fn stop_test_mode(&mut self) {
        self.controllers.capture.stop_testing();
    }

    /// Say `note` under the rows: the outcome of an edit without a
    /// capture, such as a swap.
    pub fn controls_note(&mut self, note: impl Into<String>) {
        self.controllers.capture.say(note.into());
    }

    /// The last outcome the Controllers screen shows, if any.
    #[must_use]
    pub fn controls_message(&self) -> Option<&str> {
        self.controllers.capture.note()
    }

    /// Whether the press that ended a capture reaches the screen this pass:
    /// its actions are dropped. Called once at the start of a pass.
    pub(super) fn controllers_swallow(&mut self) -> bool {
        self.controllers_open() && self.controllers.capture.take_swallow()
    }

    /// A conflict that appeared since the last pass takes the focus.
    pub(super) fn controllers_sync(
        &mut self,
        system: System,
        settings: Option<&TvSettings<'_>>,
        fit: Fit,
    ) {
        let Some(page) = page_of(settings, system) else {
            return;
        };
        let card = shown_card(&self.controllers, page);
        self.controllers.card = card;
        let conflict = page.conflict.is_some();
        if conflict && !self.controllers.conflict_seen {
            let shelves = shelf_list(Some(page), card, fit);
            self.focus.set_target(FIRST_ROW, &shelves);
        }
        self.controllers.conflict_seen = conflict;
    }

    pub(super) fn controllers_shelves(
        &self,
        system: System,
        settings: Option<&TvSettings<'_>>,
        fit: Fit,
    ) -> Vec<Shelf> {
        let page = page_of(settings, system);
        let card = page.map_or(0, |page| shown_card(&self.controllers, page));
        shelf_list(page, card, fit)
    }

    /// A pad action on Controllers. Returns whether the screen used it.
    #[allow(clippy::too_many_lines)] // One arm per pad action, side by side.
    pub(super) fn controllers_act(
        &mut self,
        action: PadAction,
        system: System,
        settings: Option<&TvSettings<'_>>,
        fit: Fit,
        out: &mut LivingRoomOutput,
    ) -> bool {
        let capture = &mut self.controllers.capture;
        let waiting = capture.capturing().is_some() || capture.assigning_pad().is_some();
        if waiting || capture.testing() {
            // Every press is the answer; Guide cancels.
            if action == PadAction::QuickMenu {
                out.sounds.push(NavSound::Back);
                if capture.testing() {
                    capture.stop_testing();
                } else {
                    capture.cancel(t!("living-room-controllers-cancelled"));
                }
                // Guide reaches no other control: nothing to swallow.
                capture.take_swallow();
            }
            return true;
        }
        let Some(page) = page_of(settings, system) else {
            if action == PadAction::Back {
                out.sounds.push(NavSound::Back);
                self.close_controllers();
            }
            return true;
        };
        let card = shown_card(&self.controllers, page);
        let rows = row_list(page, card);
        let shelves = shelf_list(Some(page), card, fit);
        self.focus.validate(&shelves);
        let target = self.focus.target();
        let row = match target {
            Some(Target {
                shelf: ShelfKey::Rows,
                item: ItemKey::Choice(index),
            }) => rows.get(index).copied(),
            _ => None,
        };
        match action {
            PadAction::Up => {
                let moved = self.focus.step(Direction::Up, &shelves)
                    || (row.is_some() && self.focus.set_target(card_target(card), &shelves));
                cue(out, moved);
            }
            PadAction::Down => {
                let moved = self.focus.step(Direction::Down, &shelves);
                cue(out, moved);
            }
            PadAction::Left | PadAction::Right => {
                if row.is_none() {
                    let direction = if action == PadAction::Left {
                        Direction::Left
                    } else {
                        Direction::Right
                    };
                    let moved = self.focus.step(direction, &shelves);
                    cue(out, moved);
                    if let Some(Target {
                        item: ItemKey::Choice(index),
                        ..
                    }) = self.focus.target()
                    {
                        self.show_card(index);
                    }
                } else {
                    out.sounds.push(NavSound::Error);
                }
            }
            PadAction::PrevTab | PadAction::NextTab => {
                let count = page.players.len();
                cue(out, count > 1);
                if count > 1 {
                    let next = if action == PadAction::PrevTab {
                        (card + count - 1) % count
                    } else {
                        (card + 1) % count
                    };
                    self.show_card(next);
                    let shelves = shelf_list(Some(page), next, fit);
                    let target = if row.is_some() {
                        FIRST_ROW
                    } else {
                        card_target(next)
                    };
                    self.focus.set_target(target, &shelves);
                }
            }
            PadAction::Confirm => match row {
                Some(row) => {
                    out.sounds.push(NavSound::Select);
                    self.control_row(row, page, card, out);
                }
                None => {
                    let moved = self.focus.set_target(FIRST_ROW, &shelves);
                    cue_select(out, moved);
                }
            },
            PadAction::Back => {
                out.sounds.push(NavSound::Back);
                if row.is_some() {
                    self.focus.set_target(card_target(card), &shelves);
                } else {
                    self.close_controllers();
                }
            }
            _ => return false,
        }
        true
    }

    /// Shows another player's card; a note about the last one goes.
    fn show_card(&mut self, card: usize) {
        if self.controllers.card != card {
            self.controllers.card = card;
            self.controllers.capture.leave();
        }
    }

    fn close_controllers(&mut self) {
        self.controllers.capture.leave();
        self.focus.pop();
    }

    /// Confirm on a row.
    fn control_row(
        &mut self,
        row: Row,
        page: &ControlsPage,
        card: usize,
        out: &mut LivingRoomOutput,
    ) {
        let Some(port) = page.players.get(card).map(|player| player.port) else {
            return;
        };
        let capture = &mut self.controllers.capture;
        match row {
            Row::Swap => out
                .edits
                .push(SettingsEdit::Binding(BindingEdit::ResolveConflict(
                    ConflictChoice::Swap,
                ))),
            Row::KeepBoth => out
                .edits
                .push(SettingsEdit::Binding(BindingEdit::ResolveConflict(
                    ConflictChoice::KeepBoth,
                ))),
            Row::Assign => capture.start_assign(port),
            Row::SwapWith(other) => {
                if let Some(other) = page.players.get(other) {
                    out.edits
                        .push(SettingsEdit::Binding(BindingEdit::SwapPlayers(
                            port, other.port,
                        )));
                }
            }
            Row::Guided => {
                if let Some(bindings) = page.ports.get(port) {
                    capture.start_guided(port, &bindings.rows);
                }
            }
            Row::Test => capture.start_testing(),
            Row::Reset => out
                .edits
                .push(SettingsEdit::Binding(BindingEdit::Reset(port))),
            Row::Binding(index) => {
                let action = page
                    .ports
                    .get(port)
                    .and_then(|bindings| bindings.rows.get(index))
                    .map(|row| row.action.clone())
                    .unwrap_or_default();
                capture.start_row(
                    BindingTarget { port, row: index },
                    t!(
                        "living-room-controllers-press",
                        action = action,
                        player = player_title(port)
                    ),
                );
            }
        }
    }

    /// Draws Controllers. Returns the card or row the pointer clicked.
    pub(super) fn draw_controllers(
        &self,
        tv: &mut Tv<'_>,
        system: System,
        settings: Option<&TvSettings<'_>>,
        shelves: &[Shelf],
    ) -> Option<Target> {
        tv.painter.rect_filled(tv.screen, 0, DARK.sunken);
        tv.top_bar(&t!(
            "living-room-controllers-title",
            system = system.info().label
        ));
        let Some(page) = page_of(settings, system) else {
            tv.ctx().request_repaint();
            tv.hint_bar(&[(PadControl::East, t!("living-room-hint-back"))]);
            return None;
        };
        let card = shown_card(&self.controllers, page);
        let mut clicked = self.draw_cards(tv, page, card, shelves);
        let left = tv.safe.left() + tv.px(token::GUTTER);
        let width = tv.safe.width() - tv.px(2. * token::GUTTER);
        if page.players.is_empty() {
            tv.lines(
                pos2(left, rows_top(tv)),
                Align2::LEFT_TOP,
                &t!("living-room-controllers-empty"),
                (token::BODY, false),
                DARK.text,
                (width, 2),
            );
        }
        clicked = self.draw_rows(tv, page, card, shelves).or(clicked);
        if let Some(note) = self.controllers.capture.note() {
            tv.lines(
                pos2(left, note_top(tv)),
                Align2::LEFT_TOP,
                note,
                (token::CAPTION, false),
                DARK.muted,
                (width, NOTE_ROWS),
            );
        }
        let capture = &self.controllers.capture;
        if capture.capturing().is_some() || capture.assigning_pad().is_some() {
            self.draw_prompt(tv, page);
            tv.hint_bar(&[(PadControl::Guide, t!("living-room-hint-cancel"))]);
        } else if capture.testing() {
            tv.hint_bar(&[(PadControl::Guide, t!("living-room-hint-stop-test"))]);
        } else {
            let on_rows = self
                .focus
                .target()
                .is_some_and(|target| target.shelf == ShelfKey::Rows);
            let mut hints = vec![
                (PadControl::South, t!("living-room-hint-select")),
                (PadControl::East, t!("living-room-hint-back")),
            ];
            if page.players.len() > 1 {
                hints.push((
                    PadControl::RightShoulder,
                    if on_rows {
                        t!("living-room-hint-player")
                    } else {
                        t!("living-room-hint-players")
                    },
                ));
            }
            tv.hint_bar(&hints);
        }
        clicked
    }

    #[allow(clippy::too_many_lines)] // A card: its frame, then three lines of words.
    fn draw_cards(
        &self,
        tv: &mut Tv<'_>,
        page: &ControlsPage,
        card: usize,
        shelves: &[Shelf],
    ) -> Option<Target> {
        let shelf = shelves
            .iter()
            .find(|shelf| shelf.key == ShelfKey::Players)?;
        let focused = self.focus.target();
        let start = self.focus.start(ShelfKey::Players);
        let left = tv.safe.left() + tv.px(token::GUTTER);
        let top = list_top(tv);
        let mut clicked = None;
        for (column, item) in shelf
            .items
            .iter()
            .skip(start)
            .take(shelf.visible.max(1))
            .enumerate()
        {
            let ItemKey::Choice(index) = *item else {
                continue;
            };
            let Some(player) = page.players.get(index) else {
                continue;
            };
            let target = card_target(index);
            let is_focused = focused == Some(target);
            let rect = Rect::from_min_size(
                pos2(left + float(column) * tv.px(CARD_WIDTH + token::GAP), top),
                vec2(tv.px(CARD_WIDTH), tv.px(CARD_HEIGHT)),
            );
            let title = player.title();
            let line = player.controller();
            let family = glyph_family(player.glyphs());
            let description = format!("{line}. {family}");
            let drawn = tv.target(
                Id::unique(("living room", Screen::Controllers(System::All), target)),
                &title,
                Some(&description),
                rect,
                is_focused,
            );
            let fill = if is_focused {
                DARK.hover
            } else if index == card {
                DARK.accent_subtle
            } else {
                DARK.raised
            };
            tv.painter.rect(
                drawn.rect,
                token::RADIUS,
                fill,
                egui::Stroke::new(tv.px(2.), DARK.border),
                egui::StrokeKind::Inside,
            );
            let inner = drawn.rect.width() - tv.px(2. * token::GUTTER);
            let x = drawn.rect.left() + tv.px(token::GUTTER);
            let mut y = drawn.rect.top() + tv.px(token::GAP / 2.);
            let mark = if player.connected() {
                DARK.success_text
            } else {
                DARK.muted
            };
            let name = tv.text(
                pos2(x, y),
                Align2::LEFT_TOP,
                &title,
                (token::BODY, true),
                if is_focused { DARK.strong } else { DARK.text },
                inner,
            );
            y = name.bottom() + tv.px(4.);
            let line_rect = tv.text(
                pos2(x, y),
                Align2::LEFT_TOP,
                &line,
                (token::CAPTION, false),
                mark,
                inner,
            );
            y = line_rect.bottom() + tv.px(4.);
            tv.text(
                pos2(x, y),
                Align2::LEFT_TOP,
                &family,
                (token::CAPTION, false),
                DARK.muted,
                inner,
            );
            if is_focused {
                tv.ring(drawn.rect);
            }
            if drawn.clicked {
                clicked = Some(target);
            }
        }
        clicked
    }

    fn draw_rows(
        &self,
        tv: &mut Tv<'_>,
        page: &ControlsPage,
        card: usize,
        shelves: &[Shelf],
    ) -> Option<Target> {
        let shelf = shelves.iter().find(|shelf| shelf.key == ShelfKey::Rows)?;
        let rows = row_list(page, card);
        let focused = self.focus.target();
        let start = self.focus.start(ShelfKey::Rows);
        let left = tv.safe.left() + tv.px(token::GUTTER);
        let width = tv.safe.width() - tv.px(2. * token::GUTTER);
        let top = rows_top(tv);
        let port = page.players.get(card).map(|player| player.port);
        let waiting = self.controllers.capture.capturing();
        let mut clicked = None;
        for (line, item) in shelf
            .items
            .iter()
            .skip(start)
            .take(shelf.visible.max(1))
            .enumerate()
        {
            let ItemKey::Choice(index) = *item else {
                continue;
            };
            let Some(&row) = rows.get(index) else {
                continue;
            };
            let target = Target {
                shelf: ShelfKey::Rows,
                item: *item,
            };
            let (label, mut value, help) = describe(row, page, card);
            let mut lit = false;
            if let (Row::Binding(button), Some(port)) = (row, port) {
                lit = page
                    .ports
                    .get(port)
                    .and_then(|bindings| bindings.rows.get(button))
                    .is_some_and(|binding| binding.pressed);
                if waiting == Some(BindingTarget { port, row: button }) {
                    value = Some(t!("living-room-controllers-waiting"));
                }
            }
            let description = match &value {
                Some(value) => format!("{value}. {help}"),
                None => help,
            };
            let rect = Rect::from_min_size(
                pos2(left, top + float(line) * tv.px(token::TARGET + ROW_GAP)),
                vec2(width, tv.px(token::TARGET)),
            );
            let drawn = list_row(
                tv,
                Id::unique(("living room", Screen::Controllers(System::All), target)),
                rect,
                &label,
                value.as_deref(),
                Some(&description),
                (focused == Some(target), lit),
            );
            if drawn.clicked {
                clicked = Some(target);
            }
        }
        clicked
    }

    /// The full-screen prompt while a press is awaited.
    fn draw_prompt(&self, tv: &mut Tv<'_>, page: &ControlsPage) {
        let capture = &self.controllers.capture;
        let (title, detail) = if let Some(port) = capture.assigning_pad() {
            (
                t!(
                    "living-room-controllers-assign-prompt",
                    player = player_title(port)
                ),
                t!("living-room-controllers-cancel-help"),
            )
        } else if let Some(target) = capture.capturing() {
            let action = page
                .ports
                .get(target.port)
                .and_then(|bindings| bindings.rows.get(target.row))
                .map(|row| row.action.clone())
                .unwrap_or_default();
            let title = t!(
                "living-room-controllers-press",
                action = action,
                player = player_title(target.port)
            );
            let detail = match capture.guided() {
                Some(guided) => {
                    let (step, steps) = guided.progress();
                    t!(
                        "living-room-controllers-guided-progress",
                        step = step,
                        steps = steps
                    )
                }
                None => t!("living-room-controllers-cancel-help"),
            };
            (title, detail)
        } else {
            return;
        };
        tv.painter
            .rect_filled(tv.screen, 0, Color32::from_black_alpha(200));
        let width = (tv.safe.width() - tv.px(2. * token::GUTTER)).min(tv.px(1200.));
        let height = tv.px(token::TITLE * 3. + token::BODY * 4.);
        let panel = Rect::from_center_size(tv.safe.center(), vec2(width, height));
        tv.painter.rect(
            panel,
            token::RADIUS,
            DARK.surface,
            egui::Stroke::new(tv.px(2.), DARK.border),
            egui::StrokeKind::Inside,
        );
        let inner = width - tv.px(2. * token::GUTTER);
        let heading = tv.lines(
            pos2(panel.center().x, panel.top() + tv.px(token::GAP)),
            Align2::CENTER_TOP,
            &title,
            (token::TITLE, true),
            DARK.strong,
            (inner, 2),
        );
        tv.lines(
            pos2(panel.center().x, heading.bottom() + tv.px(token::GAP)),
            Align2::CENTER_TOP,
            &detail,
            (token::BODY, false),
            DARK.text,
            (inner, 2),
        );
    }
}

/// The top of the first row under the cards, in points.
fn rows_top(tv: &Tv<'_>) -> f32 {
    list_top(tv) + tv.px(CARD_HEIGHT + token::GAP)
}

/// The top of the note under the rows, in points.
fn note_top(tv: &Tv<'_>) -> f32 {
    tv.hint_top() - tv.px(token::CAPTION * 1.4) * float(NOTE_ROWS)
}

/// How many cards and how many rows the screen shows.
pub(super) fn fit_lists(tv: &Tv<'_>) -> (usize, usize) {
    (
        fit(
            tv.safe.width() - tv.px(2. * token::GUTTER),
            tv.px(CARD_WIDTH),
            tv.px(token::GAP),
        ),
        fit(
            note_top(tv) - tv.px(token::GAP / 2.) - rows_top(tv),
            tv.px(token::TARGET),
            tv.px(ROW_GAP),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{BindingRow, Conflict, PortBindings};

    fn page(conflict: Option<Conflict>) -> ControlsPage {
        let port = |title: &str| PortBindings {
            title: title.into(),
            device: None,
            rows: vec![BindingRow::default(); 3],
        };
        ControlsPage {
            ports: vec![port("Port 1"), port("Port 2")],
            players: (0..2)
                .map(|port| PlayerCard {
                    port,
                    slot: None,
                    pad: None,
                    active: port == 0,
                })
                .collect(),
            conflict,
            ..ControlsPage::default()
        }
    }

    #[test]
    fn rows_lead_with_the_conflict_then_the_player_then_the_buttons() {
        assert_eq!(
            row_list(&page(None), 1),
            vec![
                Row::Assign,
                Row::SwapWith(0),
                Row::Guided,
                Row::Test,
                Row::Reset,
                Row::Binding(0),
                Row::Binding(1),
                Row::Binding(2),
            ]
        );
        let swap = Conflict {
            message: String::new(),
            can_swap: true,
        };
        assert_eq!(
            row_list(&page(Some(swap)), 0)[..3],
            [Row::Swap, Row::KeepBoth, Row::Assign]
        );
        let keep = Conflict {
            message: String::new(),
            can_swap: false,
        };
        assert_eq!(
            row_list(&page(Some(keep)), 0)[..2],
            [Row::KeepBoth, Row::Assign]
        );
    }
}
