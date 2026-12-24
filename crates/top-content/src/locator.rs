// SPDX-License-Identifier: MPL-2.0
//! Where to get a title (ADR-0066 §2.2).
//!
//! A locator is what a library row, a recent, favourite or date record and a
//! start request hold. It is never hashed into a content identity, a state or a
//! movie (rule L1), and two locators may have the same content identity (rule
//! L4): they are two rows that share settings, saves and states.

use std::fmt;

use crate::Source;

/// Where to get a title.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Locator {
    /// A file, or a member of an archive.
    File(Source),
    /// A title that is in the build and has no file.
    BuiltIn(BuiltInId),
}

impl Locator {
    /// The file behind the title, for a command that needs one.
    #[must_use]
    pub const fn file(&self) -> Option<&Source> {
        match self {
            Self::File(source) => Some(source),
            Self::BuiltIn(_) => None,
        }
    }
}

impl From<Source> for Locator {
    fn from(source: Source) -> Self {
        Self::File(source)
    }
}

impl From<&Source> for Locator {
    fn from(source: &Source) -> Self {
        Self::File(source.clone())
    }
}

impl From<&Self> for Locator {
    fn from(locator: &Self) -> Self {
        locator.clone()
    }
}

impl From<BuiltInId> for Locator {
    fn from(id: BuiltInId) -> Self {
        Self::BuiltIn(id)
    }
}

/// For a log line: the path of the file, or the id. It is never stored or read
/// back, and it does not name the member of an archive.
impl fmt::Display for Locator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(source) => source.path.display().fmt(f),
            Self::BuiltIn(id) => f.write_str(id.as_str()),
        }
    }
}

/// The name of a title that is in the build: a family slug and an entry, such
/// as `odyssey/card-1`. The player's marks are stored under this text, so it is
/// permanent once released: an entry can be retired, and its id is never used again (rule L3).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct BuiltInId(&'static str);

impl BuiltInId {
    /// # Panics
    ///
    /// When `text` is not `<family>/<entry>`, each part made of `a` to `z`,
    /// `0` to `9` and `-`. In a constant this stops the build.
    #[must_use]
    pub const fn new(text: &'static str) -> Self {
        let bytes = text.as_bytes();
        let mut slash = None;
        let mut at = 0;
        while at < bytes.len() {
            match bytes[at] {
                b'a'..=b'z' | b'0'..=b'9' | b'-' => {}
                b'/' if slash.is_none() => slash = Some(at),
                _ => panic!("a built-in id is <family>/<entry> in lower case"),
            }
            at += 1;
        }
        match slash {
            Some(slash) if slash > 0 && slash + 1 < bytes.len() => Self(text),
            _ => panic!("a built-in id is <family>/<entry>"),
        }
    }

    /// The stored text.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_built_in_id_is_a_family_and_an_entry() {
        const CARD: BuiltInId = BuiltInId::new("odyssey/card-1");
        assert_eq!(CARD.as_str(), "odyssey/card-1");
        assert_eq!(Locator::from(CARD).file(), None);
        assert_eq!(Locator::from(CARD).to_string(), CARD.as_str());
        for wrong in ["", "odyssey", "/card", "odyssey/", "a/b/c", "Odyssey/card"] {
            assert!(
                std::panic::catch_unwind(|| BuiltInId::new(wrong)).is_err(),
                "{wrong:?}"
            );
        }
    }
}
