// SPDX-License-Identifier: MPL-2.0
//! The override table: library functions answered by native code (plan decision D3).
//!
//! An override is identified by the third UID of the library that exports the function and
//! by the ordinal, the same pair an import table carries. The table is meant to stay small:
//! it exists for libraries whose server protocol is unknown or larger than their interface.
//! Every override in use is listed in the integrity report (plan decision D8). The table is
//! empty: no function has a sourced specification yet.

use crate::exec::Handler;

/// The identity of one exported function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct OverrideKey {
    /// Third UID of the exporting library.
    pub uid3: u32,
    /// Ordinal of the function, counted from 1.
    pub ordinal: u32,
}

/// One overridden function.
pub struct OverrideEntry<K: 'static> {
    pub key: OverrideKey,
    /// A name for traces and for the integrity report, in our own words.
    pub name: &'static str,
    /// Called in place of the function. It follows the procedure call standard of the
    /// compiled code, which the handler must know: nothing is assumed here.
    pub handler: Handler<K>,
}

/// The overrides of one personality version, sorted by key.
pub struct OverrideTable<K: 'static> {
    entries: &'static [OverrideEntry<K>],
}

impl<K: 'static> OverrideTable<K> {
    /// Wrap a table. `entries` must be sorted by key, without duplicates.
    #[must_use]
    pub const fn new(entries: &'static [OverrideEntry<K>]) -> Self {
        Self { entries }
    }

    /// Number of overrides in the table.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The override of `key`, when there is one. The loader calls this for every import it
    /// resolves.
    #[must_use]
    pub fn lookup(&self, key: OverrideKey) -> Option<&'static OverrideEntry<K>> {
        let index = self
            .entries
            .binary_search_by_key(&key, |entry| entry.key)
            .ok()?;
        self.entries.get(index)
    }

    /// Every override, for the integrity report.
    #[must_use]
    pub const fn entries(&self) -> &'static [OverrideEntry<K>] {
        self.entries
    }
}

/// The overrides of the current personality version: none.
#[must_use]
pub const fn current<K: 'static>() -> OverrideTable<K> {
    OverrideTable::new(&[])
}
