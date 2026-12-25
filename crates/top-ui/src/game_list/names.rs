// SPDX-License-Identifier: MPL-2.0
//! The names one game has in different regions (ADR-0066 §2.14).
//!
//! They only decide what a row shows. No identity, key or state has them.

/// A region a release can have a name of its own in. The words are those of
/// the `names` list in the published game database.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum NameRegion {
    Usa,
    Europe,
    France,
    Brazil,
    Japan,
    Korea,
    Asia,
    World,
}

impl NameRegion {
    pub const ALL: [Self; 8] = [
        Self::Usa,
        Self::Europe,
        Self::France,
        Self::Brazil,
        Self::Japan,
        Self::Korea,
        Self::Asia,
        Self::World,
    ];

    /// The region's word in the database.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Usa => "usa",
            Self::Europe => "europe",
            Self::France => "france",
            Self::Brazil => "brazil",
            Self::Japan => "japan",
            Self::Korea => "korea",
            Self::Asia => "asia",
            Self::World => "world",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|region| region.key() == key)
    }

    /// The region in the player's language.
    pub(crate) fn label(self) -> String {
        top_i18n::t!("library-name-region", region = self.key())
    }
}

/// The name a game was released under in one region.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RegionName {
    pub region: NameRegion,
    pub name: String,
}

/// The name for the first region of `order` that has one.
pub(super) fn first<'a>(names: &'a [RegionName], order: &[NameRegion]) -> Option<&'a RegionName> {
    order
        .iter()
        .find_map(|region| names.iter().find(|name| name.region == *region))
}
