// SPDX-License-Identifier: MPL-2.0
//! How well a game runs, as the games repository states it
//! (`compat/<system>.json`, `state`), and the badge that shows it.
use egui::{Align2, Color32, Painter, Pos2, Rect};
use top_i18n::t;

use crate::design::{DARK, Meter, space, text};

/// The seven states, best first.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum Compat {
    Perfect,
    Playable,
    Ingame,
    Intro,
    Loads,
    Nothing,
    #[default]
    Untested,
}

impl Compat {
    pub const ALL: [Self; 7] = [
        Self::Perfect,
        Self::Playable,
        Self::Ingame,
        Self::Intro,
        Self::Loads,
        Self::Nothing,
        Self::Untested,
    ];

    /// The snapshot's `state` value.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.key() == key)
    }

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Perfect => "perfect",
            Self::Playable => "playable",
            Self::Ingame => "ingame",
            Self::Intro => "intro",
            Self::Loads => "loads",
            Self::Nothing => "nothing",
            Self::Untested => "untested",
        }
    }

    /// The state's name in the source language (`en-US`), for mock-ups
    /// and logs. The interface shows [`Self::name`].
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Perfect => "Perfect",
            Self::Playable => "Playable",
            Self::Ingame => "In-game",
            Self::Intro => "Intro",
            Self::Loads => "Loads",
            Self::Nothing => "Nothing",
            Self::Untested => "Untested",
        }
    }

    /// The state's name on screen, in the interface language (UX-B2).
    #[must_use]
    pub fn name(self) -> String {
        let id = match self {
            Self::Perfect => "library-compat-perfect",
            Self::Playable => "library-compat-playable",
            Self::Ingame => "library-compat-ingame",
            Self::Intro => "library-compat-intro",
            Self::Loads => "library-compat-loads",
            Self::Nothing => "library-compat-nothing",
            Self::Untested => "library-compat-untested",
        };
        t!(id)
    }

    /// What the state means, in a player's words, in the interface
    /// language (UX-B2).
    #[must_use]
    pub fn meaning(self) -> String {
        let id = match self {
            Self::Perfect => "library-compat-perfect-says",
            Self::Playable => "library-compat-playable-says",
            Self::Ingame => "library-compat-ingame-says",
            Self::Intro => "library-compat-intro-says",
            Self::Loads => "library-compat-loads-says",
            Self::Nothing => "library-compat-nothing-says",
            Self::Untested => "library-compat-untested-says",
        };
        t!(id)
    }

    /// What the state means, in the source language (`en-US`), for
    /// mock-ups. The interface shows [`Self::meaning`].
    #[must_use]
    pub const fn says(self) -> &'static str {
        match self {
            Self::Perfect => "Plays from start to finish with nothing wrong.",
            Self::Playable => "Can be finished. Small problems.",
            Self::Ingame => "Reaches gameplay, with problems that can stop you.",
            Self::Intro => "Shows its intro or menus, then stops.",
            Self::Loads => "Starts and shows a picture. Not checked further.",
            Self::Nothing => "Does not start.",
            Self::Untested => "Nobody has tested this yet.",
        }
    }

    /// Filled bars of the meter's five; `None` draws it hollow.
    #[must_use]
    pub const fn level(self) -> Option<u8> {
        match self {
            Self::Perfect => Some(5),
            Self::Playable => Some(4),
            Self::Ingame => Some(3),
            Self::Intro => Some(2),
            Self::Loads => Some(1),
            Self::Nothing => Some(0),
            Self::Untested => None,
        }
    }

    #[must_use]
    pub const fn color(self) -> Color32 {
        match self {
            Self::Perfect => DARK.compat[0],
            Self::Playable => DARK.compat[1],
            Self::Ingame => DARK.compat[2],
            Self::Intro => DARK.compat[3],
            Self::Loads => DARK.compat[4],
            Self::Nothing => DARK.compat[5],
            Self::Untested => DARK.muted,
        }
    }

    pub const fn meter(self) -> Meter {
        Meter::new(self.level(), self.color())
    }

    /// Paints the meter, and the state's name after it when `named`, with
    /// the left edge's middle at `at`. Returns the rectangle covered. It
    /// adds no widget: the row or the tile that draws it says the state.
    #[allow(clippy::must_use_candidate)] // Only a caller placing something after it needs it.
    pub fn paint(self, painter: &Painter, at: Pos2, named: bool) -> Rect {
        let meter = self.meter().paint(painter, at);
        if !named {
            return meter;
        }
        let label = crate::i18n::paint_text(
            painter,
            meter.right_center() + egui::vec2(space::SM, 0.),
            Align2::LEFT_CENTER,
            self.name(),
            text::regular(text::SM),
            self.color(),
        );

        meter.union(label)
    }
}

#[cfg(test)]
mod tests {
    use super::Compat;
    use crate::{design::DARK, theme::contrast};

    /// The bars alone tell the states apart, and order them.
    #[test]
    fn every_state_has_its_own_meter() {
        let levels: Vec<_> = Compat::ALL.map(Compat::level).into();
        assert_eq!(
            levels,
            [Some(5), Some(4), Some(3), Some(2), Some(1), Some(0), None]
        );
        for state in Compat::ALL {
            assert_eq!(Compat::from_key(state.key()), Some(state));
        }
    }

    /// A badge's name is text: 4.5:1 on every surface a row, a tile or the
    /// sidebar draws it on.
    #[test]
    fn every_state_colour_meets_aa() {
        for state in Compat::ALL {
            for fill in [
                DARK.panel,
                DARK.stripe,
                DARK.surface,
                DARK.raised,
                DARK.hover,
                DARK.accent_subtle,
            ] {
                let ratio = contrast(state.color(), fill);
                assert!(ratio >= 4.5, "{state:?} on {fill:?}: {ratio:.2}");
            }
        }
    }
}
