// SPDX-License-Identifier: MPL-2.0
//! Who the interface is laid out for (UX-A1, #1032).
//!
//! `Player` is the default: menus offer playing, saving and settings. The
//! `Developer` view is a strict superset that adds the debugger, the
//! frame-stepping keys, the viewers and the developer tools. The shell reads
//! the one [`ShellModel::audience`](super::ShellModel::audience) gate; no
//! widget decides on its own whether it is a developer's.
//!
//! This is a host and interface preference only. Emulation never reads it.

/// The interface's audience. The host stores it with its presentation
/// preferences and hands it to the shell on every pass.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum Audience {
    /// Play games: no debugger, no frame stepping, quiet chrome.
    #[default]
    Player,
    /// Make or debug games: every command the shell has.
    Developer,
}

impl Audience {
    /// Both views, in the order the selectors list them.
    pub const ALL: [Self; 2] = [Self::Player, Self::Developer];

    /// A stable name for the config file.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Player => "player",
            Self::Developer => "developer",
        }
    }

    /// The view a config value names, if it names one.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|audience| audience.key() == key)
    }

    /// The view's name, as the settings footer lists it.
    #[must_use]
    pub fn label(self) -> String {
        top_i18n::t!(match self {
            Self::Player => "shell-audience-player",
            Self::Developer => "shell-audience-developer",
        })
    }

    /// The first-run screen's answer to "How will you use `TopEmu`?".
    #[must_use]
    pub fn first_run_label(self) -> String {
        top_i18n::t!(match self {
            Self::Player => "shell-audience-play-games",
            Self::Developer => "shell-audience-make-games",
        })
    }

    /// Whether the developer commands are shown and answer their keys.
    #[must_use]
    pub const fn is_developer(self) -> bool {
        matches!(self, Self::Developer)
    }

    /// Whether this view offers a command meant for `required`: the
    /// `Developer` view is a strict superset of the `Player` view. The
    /// command palette's catalogue (UX-A6) filters by this one rule.
    #[must_use]
    pub const fn allows(self, required: Self) -> bool {
        match required {
            Self::Player => true,
            Self::Developer => self.is_developer(),
        }
    }

    /// The other view, as the Help menu's check item toggles it.
    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Player => Self::Developer,
            Self::Developer => Self::Player,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Audience;

    #[test]
    fn keys_round_trip_and_player_is_the_default() {
        assert_eq!(Audience::default(), Audience::Player);
        for audience in Audience::ALL {
            assert_eq!(Audience::from_key(audience.key()), Some(audience));
            assert_eq!(audience.toggled().toggled(), audience);
        }
        assert_eq!(Audience::from_key("tester"), None);
        assert!(Audience::Developer.is_developer());
        assert!(!Audience::Player.is_developer());
        assert!(Audience::Player.allows(Audience::Player));
        assert!(!Audience::Player.allows(Audience::Developer));
        assert!(Audience::Developer.allows(Audience::Player));
        assert!(Audience::Developer.allows(Audience::Developer));
    }
}
