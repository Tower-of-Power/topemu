// SPDX-License-Identifier: MPL-2.0
//! The living room's recovery screens (ADR-0024 §7): what a player on the
//! sofa sees when something stands between them and a game, each a list of
//! answers a pad can give. The folder browser draws with the same list.
use egui::{Align2, Id, pos2, vec2};
use top_i18n::{LanguageSetting, LocaleId, installed, t};

use super::{
    FolderPurpose, ItemKey, Shelf, ShelfKey, Target, TvFocus,
    paint::{Tv, token},
};
use crate::{design::DARK, game_list::GameId, pad::PadControl};

/// The first-run screens, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FirstRunStep {
    Language,
    Folders,
    Pads,
}

/// A recovery screen and what it needs to say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recovery {
    FirstRun(FirstRunStep),
    /// A game needs a BIOS file the host could not find.
    MissingBios {
        /// The console, as the player knows it.
        system: String,
        /// The host's words naming the file it looks for and its hash.
        detail: String,
    },
    /// The host found several media to start and asks which one.
    MediaChoice {
        /// What is being chosen, in the host's words.
        title: String,
        options: Vec<String>,
    },
    /// A game failed to start. `game` is set when trying again makes sense.
    LaunchError {
        game: Option<GameId>,
        message: String,
        /// The game's paired disc is gone and the host can search for it.
        find_disc: bool,
        /// The host can start the game without the file that is wrong.
        start_without: bool,
    },
    /// The host is searching for a moved disc. It updates the message with
    /// [`super::LivingRoom::set_working`]; leaving the screen cancels.
    Working {
        title: String,
        message: String,
    },
    /// Continue started the game but its save state could not be loaded.
    ContinueFailed {
        game: GameId,
        message: String,
    },
}

/// What an answer does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    Language(LanguageSetting),
    Step(FirstRunStep),
    Folder(FolderPurpose),
    File,
    Done,
    Media(usize),
    Launch(GameId),
    FindDisc,
    StartWithout,
    Back,
}

/// The answers a recovery screen offers, with their labels.
pub(super) fn choices(recovery: &Recovery) -> Vec<(String, Choice)> {
    let back = (t!("living-room-back"), Choice::Back);
    match recovery {
        Recovery::FirstRun(FirstRunStep::Language) => {
            let auto = top_i18n::active().auto_locale();
            std::iter::once(LanguageSetting::Auto)
                .chain(
                    installed()
                        .iter()
                        .filter_map(|locale| LocaleId::from_tag(locale.tag))
                        .map(LanguageSetting::Locale),
                )
                .map(|language| {
                    (
                        crate::i18n::choice_name(language, auto),
                        Choice::Language(language),
                    )
                })
                .collect()
        }
        Recovery::FirstRun(FirstRunStep::Folders) => vec![
            (
                t!("living-room-first-run-choose-folder"),
                Choice::Folder(FolderPurpose::LibraryFolder),
            ),
            (
                t!("living-room-first-run-skip"),
                Choice::Step(FirstRunStep::Pads),
            ),
        ],
        Recovery::FirstRun(FirstRunStep::Pads) => {
            vec![(t!("living-room-first-run-done"), Choice::Done)]
        }
        Recovery::MissingBios { .. } => vec![
            (
                t!("living-room-bios-choose"),
                Choice::Folder(FolderPurpose::BiosFolder),
            ),
            back,
        ],
        Recovery::MediaChoice { options, .. } => options
            .iter()
            .enumerate()
            .map(|(index, option)| (option.clone(), Choice::Media(index)))
            .chain(std::iter::once(back))
            .collect(),
        Recovery::LaunchError {
            game,
            find_disc,
            start_without,
            ..
        } => find_disc
            .then(|| (t!("md-find-disc"), Choice::FindDisc))
            .into_iter()
            .chain(game.map(|game| (t!("living-room-retry"), Choice::Launch(game))))
            .chain(start_without.then(|| (t!("error-action-start-without"), Choice::StartWithout)))
            .chain([(t!("living-room-choose-file"), Choice::File), back])
            .collect(),
        Recovery::Working { .. } => vec![(t!("dialog-cancel"), Choice::Back)],
        Recovery::ContinueFailed { game, .. } => vec![
            (t!("living-room-play-from-start"), Choice::Launch(*game)),
            back,
        ],
    }
}

/// The screen's title and message.
pub(super) fn words(recovery: &Recovery) -> (String, String) {
    match recovery {
        Recovery::FirstRun(FirstRunStep::Language) => (
            t!("living-room-first-run-language-title"),
            t!("living-room-first-run-language-message"),
        ),
        Recovery::FirstRun(FirstRunStep::Folders) => (
            t!("living-room-first-run-folders-title"),
            t!("living-room-first-run-folders-message"),
        ),
        Recovery::FirstRun(FirstRunStep::Pads) => (
            t!("living-room-first-run-pads-title"),
            t!("living-room-first-run-pads-message"),
        ),
        Recovery::MissingBios { system, detail } => (
            t!("living-room-bios-title"),
            t!(
                "living-room-bios-message",
                system = system.as_str(),
                detail = detail.as_str()
            ),
        ),
        Recovery::MediaChoice { title, .. } => (t!("living-room-media-title"), title.clone()),
        Recovery::LaunchError { message, .. } => {
            (t!("living-room-launch-error-title"), message.clone())
        }
        Recovery::Working { title, message } => (title.clone(), message.clone()),
        Recovery::ContinueFailed { message, .. } => {
            (t!("living-room-continue-failed-title"), message.clone())
        }
    }
}

/// The gap between two rows of a list, in reference pixels.
pub(super) const ROW_GAP: f32 = 16.;
/// The widest a list row grows, in reference pixels.
const ROW_WIDTH: f32 = 960.;
/// The message's lines.
const MESSAGE_ROWS: usize = 4;

/// The top of a list's first row, in points.
pub(super) fn list_top(tv: &Tv<'_>) -> f32 {
    let line = tv.px(token::BODY) * 1.4;
    tv.safe.top()
        + tv.px(token::TARGET + token::GAP + token::TITLE * 1.5 + token::GAP)
        + line * super::paint::float(MESSAGE_ROWS)
}

/// A list screen's one shelf.
pub(super) fn shelf(count: usize, rows: usize) -> Shelf {
    Shelf {
        key: ShelfKey::Choices,
        items: (0..count).map(ItemKey::Choice).collect(),
        vertical: true,
        visible: rows,
    }
}

/// What a list screen shows.
pub(super) struct List<'a> {
    pub title: &'a str,
    pub message: &'a str,
    pub labels: &'a [String],
    /// What a screen reader adds to each row, if anything.
    pub descriptions: &'a [String],
}

/// Draws a list screen. Returns the row the pointer clicked.
pub(super) fn draw(
    tv: &mut Tv<'_>,
    focus: &TvFocus,
    shelves: &[Shelf],
    list: &List<'_>,
) -> Option<Target> {
    tv.painter.rect_filled(tv.screen, 0, DARK.sunken);
    tv.top_bar("");
    let left = tv.safe.left() + tv.px(token::GUTTER);
    let width = (tv.safe.width() - tv.px(2. * token::GUTTER)).min(tv.px(ROW_WIDTH * 1.5));
    let heading = tv.text(
        pos2(left, tv.safe.top() + tv.px(token::TARGET + token::GAP)),
        Align2::LEFT_TOP,
        list.title,
        (token::TITLE, true),
        DARK.strong,
        width,
    );
    tv.lines(
        pos2(left, heading.bottom() + tv.px(token::GAP)),
        Align2::LEFT_TOP,
        list.message,
        (token::BODY, false),
        DARK.text,
        (width, MESSAGE_ROWS),
    );
    let screen = focus.screen();
    let focused = focus.target();
    let start = focus.start(ShelfKey::Choices);
    let mut clicked = None;
    if let Some(shelf) = shelves.first() {
        let row = vec2(tv.px(ROW_WIDTH).min(width), tv.px(token::TARGET));
        let mut y = list_top(tv);
        for item in shelf.items.iter().skip(start).take(shelf.visible.max(1)) {
            let ItemKey::Choice(index) = *item else {
                continue;
            };
            let target = Target {
                shelf: ShelfKey::Choices,
                item: *item,
            };
            let label = list.labels.get(index).map_or("", String::as_str);
            let description = list
                .descriptions
                .get(index)
                .map(String::as_str)
                .filter(|words| !words.is_empty());
            let rect = egui::Rect::from_min_size(pos2(left, y), row);
            let is_focused = focused == Some(target);
            let drawn = tv.target(
                Id::unique(("living room", screen, target)),
                label,
                description,
                rect,
                is_focused,
            );
            let fill = if is_focused { DARK.hover } else { DARK.raised };
            tv.painter.rect(
                drawn.rect,
                token::RADIUS,
                fill,
                egui::Stroke::new(tv.px(2.), DARK.border),
                egui::StrokeKind::Inside,
            );
            tv.text(
                drawn.rect.left_center() + vec2(tv.px(token::GUTTER), 0.),
                Align2::LEFT_CENTER,
                label,
                (token::BODY, is_focused),
                if is_focused { DARK.strong } else { DARK.text },
                drawn.rect.width() - tv.px(2. * token::GUTTER),
            );
            if is_focused {
                tv.ring(drawn.rect);
            }
            if drawn.clicked {
                clicked = Some(target);
            }
            y += row.y + tv.px(ROW_GAP);
        }
    }
    tv.hint_bar(&[
        (PadControl::South, t!("living-room-hint-select")),
        (PadControl::East, t!("living-room-hint-back")),
    ]);
    clicked
}
