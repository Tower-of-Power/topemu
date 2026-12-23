// SPDX-License-Identifier: MPL-2.0
use top_i18n::t;

use super::System;

/// Collection presentation. The configuration stores language-independent keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewMode {
    #[default]
    Table,
    Grid,
    List,
}

impl ViewMode {
    pub(super) const ALL: [Self; 3] = [Self::Table, Self::Grid, Self::List];

    pub(super) const fn step(self, forward: bool) -> Self {
        match (self, forward) {
            (Self::Table, true) | (Self::List, false) => Self::Grid,
            (Self::Grid | Self::Table, false) => Self::Table,
            (Self::Grid | Self::List, true) => Self::List,
        }
    }

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Table => "table",
            Self::Grid => "grid",
            Self::List => "list",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Self {
        match key {
            "grid" => Self::Grid,
            "list" => Self::List,
            _ => Self::Table,
        }
    }
}

/// Grid tile size, remembered separately from the active view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TileSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl TileSize {
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Large => "large",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Self {
        match key {
            "small" => Self::Small,
            "large" => Self::Large,
            _ => Self::Medium,
        }
    }

    pub(super) const fn step(self, larger: bool) -> Self {
        match (self, larger) {
            (Self::Small, true) | (Self::Large, false) => Self::Medium,
            (Self::Small | Self::Medium, false) => Self::Small,
            (Self::Medium | Self::Large, true) => Self::Large,
        }
    }
}

/// Column order on screen. The keys are stable config identifiers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Column {
    System,
    Title,
    HeaderName,
    Size,
    Region,
    Compatibility,
    LastPlayed,
}
impl Column {
    pub const ALL: [Self; 7] = [
        Self::System,
        Self::Title,
        Self::HeaderName,
        Self::Size,
        Self::Region,
        Self::Compatibility,
        Self::LastPlayed,
    ];

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Title => "title",
            Self::HeaderName => "header_name",
            Self::Size => "size",
            Self::Region => "region",
            Self::Compatibility => "compatibility",
            Self::LastPlayed => "last_played",
        }
    }

    /// The column's name in the interface language: its header, the Sort
    /// menu and the column picker.
    pub(super) fn label(self) -> String {
        let id = match self {
            Self::System => "library-column-system",
            Self::Title => "library-column-title",
            Self::HeaderName => "library-column-header-name",
            Self::Size => "library-column-size",
            Self::Region => "library-column-region",
            Self::Compatibility => "library-column-compatibility",
            Self::LastPlayed => "library-column-last-played",
        };
        t!(id)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sort {
    pub column: Column,
    pub descending: bool,
}

impl Sort {
    pub(super) const fn new(column: Column) -> Self {
        Self {
            column,
            descending: matches!(column, Column::LastPlayed),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColumnStyle {
    pub width: u16,
    pub visible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // Each visibility preference is independent.
pub struct LibraryView {
    pub mode: ViewMode,
    pub tile: TileSize,
    /// The toolbar in the library, over a paused game and in the Developer
    /// view.
    pub toolbar: bool,
    /// The toolbar while a game runs in the Player view: off until the
    /// player asks for it there (#2120).
    pub toolbar_in_play: bool,
    pub systems_open: bool,
    pub details_open: bool,
    pub details_width: u16,
    pub system: System,
    pub performance: bool,
    pub cheats: bool,
    pub all_sort: Sort,
    pub recent_sort: Sort,
    pub columns: [ColumnStyle; Column::ALL.len()],
}

impl Default for LibraryView {
    fn default() -> Self {
        let widths = [98, 340, 235, 86, 108, 120, 110];
        Self {
            mode: ViewMode::Table,
            tile: TileSize::Medium,
            toolbar: true,
            toolbar_in_play: false,
            systems_open: true,
            details_open: true,
            details_width: 360,
            system: System::All,
            performance: false,
            cheats: false,
            all_sort: Sort::new(Column::Title),
            recent_sort: Sort::new(Column::LastPlayed),
            columns: Column::ALL.map(|column| ColumnStyle {
                visible: !matches!(column, Column::HeaderName | Column::LastPlayed),
                width: widths[column as usize],
            }),
        }
    }
}

impl LibraryView {
    /// The view a fresh library starts with for this audience (UX-A5).
    /// Player: covers in the Grid, and the Size column off should the
    /// Table be chosen. Developer: the Table, with the Header name column
    /// shown beside Size; the hashes stay in the details' Technical
    /// section. A choice the player saves overrides these.
    #[must_use]
    pub fn for_audience(audience: crate::shell::Audience) -> Self {
        let mut view = Self::default();
        if audience.is_developer() {
            view.mode = ViewMode::Table;
            view.columns[Column::HeaderName as usize].visible = true;
        } else {
            view.mode = ViewMode::Grid;
            view.columns[Column::Size as usize].visible = false;
        }
        view
    }

    pub const WIDTH_RANGE: std::ops::RangeInclusive<u16> = 42..=1200;
    pub const DETAILS_WIDTH_RANGE: std::ops::RangeInclusive<u16> = 320..=420;

    pub fn toggle(&mut self, column: Column) {
        let visible = self.columns.iter().filter(|c| c.visible).count();
        let style = &mut self.columns[column as usize];
        if !style.visible || visible > 1 {
            style.visible = !style.visible;
        }
    }

    pub(super) fn visible(&self) -> impl Iterator<Item = (Column, f32)> + '_ {
        Column::ALL.into_iter().filter_map(|column| {
            let style = self.columns[column as usize];
            style.visible.then_some((column, f32::from(style.width)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::Audience;

    /// UX-A5: players start on covers without the Size column; developers
    /// start on the table with Header name beside Size.
    #[test]
    fn library_defaults_differ_by_audience() {
        let player = LibraryView::for_audience(Audience::Player);
        assert_eq!(player.mode, ViewMode::Grid);
        assert!(!player.columns[Column::Size as usize].visible);
        assert!(player.columns[Column::Title as usize].visible);
        let developer = LibraryView::for_audience(Audience::Developer);
        assert_eq!(developer.mode, ViewMode::Table);
        assert!(developer.columns[Column::Size as usize].visible);
        assert!(developer.columns[Column::HeaderName as usize].visible);
        assert!(developer.columns[Column::System as usize].visible);
    }
}
