// SPDX-License-Identifier: MPL-2.0
//! Where to get a title (ADR-0066 §2.2).
//!
//! A locator is what a library row, a recent, favourite or date record and a
//! start request hold. It is never hashed into a content identity, a state or a
//! movie (rule L1), and two locators may have the same content identity (rule
//! L4): they are two rows that share settings, saves and states.

use crate::Source;

/// Where to get a title.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Locator {
    /// A file, or a member of an archive.
    File(Source),
}

impl Locator {
    /// The file behind the title, for a command that needs one.
    #[must_use]
    pub const fn file(&self) -> Option<&Source> {
        match self {
            Self::File(source) => Some(source),
        }
    }
}

impl From<Source> for Locator {
    fn from(source: Source) -> Self {
        Self::File(source)
    }
}
