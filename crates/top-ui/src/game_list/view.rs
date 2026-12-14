// SPDX-License-Identifier: MPL-2.0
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
    Code,
    Title,
    HeaderName,
    Publisher,
    Year,
    Size,
    Region,
    Compatibility,
    LastPlayed,
}
impl Column {
    pub const ALL: [Self; 10] = [
        Self::System,
        Self::Code,
        Self::Title,
        Self::HeaderName,
        Self::Publisher,
        Self::Year,
        Self::Size,
        Self::Region,
        Self::Compatibility,
        Self::LastPlayed,
    ];

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Code => "code",
            Self::Title => "title",
            Self::HeaderName => "header_name",
            Self::Publisher => "publisher",
            Self::Year => "year",
            Self::Size => "size",
            Self::Region => "region",
            Self::Compatibility => "compatibility",
            Self::LastPlayed => "last_played",
        }
    }

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Code => "Code",
            Self::Title => "Title",
            Self::HeaderName => "Header name",
            Self::Publisher => "Publisher",
            Self::Year => "Year",
            Self::Size => "Size",
            Self::Region => "Region",
            Self::Compatibility => "Compatibility",
            Self::LastPlayed => "Last played",
        }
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
    pub toolbar: bool,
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
        let widths = [98, 100, 235, 235, 116, 64, 86, 108, 120, 110];
        Self {
            mode: ViewMode::Table,
            tile: TileSize::Medium,
            toolbar: true,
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
