// SPDX-License-Identifier: MPL-2.0
//! The living room's Home menu (ADR-0024 §5.3 and §10, UX-D5): what Start
//! opens over any living-room screen.
//!
//! Answers, in order: Return to game (only while a game runs in the
//! background), Switch to desktop, Settings and Quit `TopEmu`. Each answer
//! closes the menu. Settings then opens the living room's own Settings
//! screen (UX-D4); the others leave as a [`ShellCommand`] the desktop can
//! express too (`ReturnToGame`, `SwitchToDesktop`, `Quit`), so the host
//! acts on them on its usual command path. Back or Start again closes the
//! menu and returns to the tile that opened it (`focus` rule 6).
//!
//! Layout: one column of 10-foot buttons centred between the top bar and
//! the hint bar, inside the safe area at every scale the player may choose.
use egui::{Id, Rect, pos2, vec2};
use top_i18n::t;

use super::{
    ItemKey, Screen, Shelf, ShelfKey, Target, TvFocus,
    paint::{Tv, float, token},
};
use crate::{design::DARK, pad::PadControl, shell::ShellCommand};

/// A button's width, in reference pixels.
const BUTTON_WIDTH: f32 = 720.;

/// The smallest gap between two answers, in reference pixels.
const MIN_GAP: f32 = 8.;

/// An answer of the Home menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuItem {
    /// Bring the game running in the background back in front.
    ReturnToGame,
    /// Leave the living room for the desktop, keeping the selection and
    /// the running session.
    SwitchToDesktop,
    /// Open the living room's Settings screen.
    Settings,
    /// Quit the application.
    Quit,
}

impl MenuItem {
    /// The answer's words in the interface language.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::ReturnToGame => t!("living-room-menu-return"),
            Self::Settings => t!("living-room-menu-settings"),
            Self::SwitchToDesktop => t!("living-room-menu-desktop"),
            Self::Quit => t!("living-room-menu-quit"),
        }
    }

    /// The command the answer sends: none for Settings, which the living
    /// room opens itself.
    #[must_use]
    pub const fn command(self) -> Option<ShellCommand> {
        match self {
            Self::ReturnToGame => Some(ShellCommand::ReturnToGame),
            Self::Settings => None,
            Self::SwitchToDesktop => Some(ShellCommand::SwitchToDesktop),
            Self::Quit => Some(ShellCommand::Quit),
        }
    }

    /// The menu's answers: Return to game first while a game runs.
    #[must_use]
    pub fn all(running: bool) -> Vec<Self> {
        let mut items = Vec::with_capacity(4);
        if running {
            items.push(Self::ReturnToGame);
        }
        items.extend([Self::SwitchToDesktop, Self::Settings, Self::Quit]);
        items
    }
}

/// The menu's one shelf: a list read top to bottom, all of it on screen.
pub(super) fn shelf(count: usize) -> Shelf {
    Shelf {
        key: ShelfKey::Choices,
        items: (0..count).map(ItemKey::Choice).collect(),
        vertical: true,
        visible: count.max(1),
    }
}

/// Draws the menu. Returns the answer the pointer clicked.
pub(super) fn draw(tv: &mut Tv<'_>, focus: &TvFocus, items: &[MenuItem]) -> Option<Target> {
    tv.painter.rect_filled(tv.screen, 0, DARK.sunken);
    tv.top_bar(&t!("living-room-menu"));
    let width = tv
        .px(BUTTON_WIDTH)
        .min(tv.safe.width() - tv.px(2. * token::GUTTER));
    let height = tv.px(token::TARGET);
    let top = tv.safe.top() + tv.px(token::TARGET + token::GAP);
    // The gaps close up, down to `MIN_GAP`, before the answers would reach
    // the hint bar at a large interface scale.
    let gaps = float(items.len().saturating_sub(1));
    let spare = tv.hint_top() - top - float(items.len()) * height;
    let gap = if gaps > 0. {
        (spare / gaps).clamp(tv.px(MIN_GAP), tv.px(token::GAP))
    } else {
        tv.px(token::GAP)
    };
    let total = float(items.len()) * height + gaps * gap;
    let middle = f32::midpoint(top, tv.hint_top());
    let mut y = (middle - total / 2.).max(top);
    let x = tv.safe.center().x - width / 2.;
    let focused = focus.target();
    let mut clicked = None;
    for (index, item) in items.iter().enumerate() {
        let target = Target {
            shelf: ShelfKey::Choices,
            item: ItemKey::Choice(index),
        };
        let is_focused = focused == Some(target);
        let drawn = tv.button(
            Id::unique(("living room", Screen::Menu, target)),
            &item.label(),
            Rect::from_min_size(pos2(x, y), vec2(width, height)),
            false,
            is_focused,
        );
        if drawn.clicked {
            clicked = Some(target);
        }
        y += height + gap;
    }
    tv.hint_bar(&[
        (PadControl::South, t!("living-room-hint-select")),
        (PadControl::East, t!("living-room-hint-back")),
    ]);
    clicked
}
