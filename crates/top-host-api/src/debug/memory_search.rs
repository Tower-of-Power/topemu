// SPDX-License-Identifier: MPL-2.0
//! Bounded physical memory search commands and results.

use alloc::{sync::Arc, vec::Vec};

use crate::{AddressSpace, Time};

/// Maximum bytes in a single search range. Larger storage can be searched
/// by starting separate searches over smaller ranges.
pub const MAX_MEMORY_SEARCH_BYTES: usize = 256 * 1024;
/// Maximum rows in a result page.
pub const MAX_MEMORY_SEARCH_PAGE: usize = 256;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemorySearchWidth {
    Byte,
    Word,
    Long,
}

impl MemorySearchWidth {
    #[must_use]
    pub const fn bytes(self) -> usize {
        match self {
            Self::Byte => 1,
            Self::Word => 2,
            Self::Long => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemorySearchEndian {
    Big,
    Little,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemorySearchSignedness {
    Unsigned,
    Signed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemorySearchFormat {
    pub width: MemorySearchWidth,
    pub endian: MemorySearchEndian,
    pub signedness: MemorySearchSignedness,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemorySearchInitial {
    Unknown,
    Exact(i64),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemorySearchRequest {
    pub space: AddressSpace,
    /// Starting physical byte offset. Every complete value inside the range
    /// is considered, including unaligned and overlapping values.
    pub address: u64,
    pub len: usize,
    pub format: MemorySearchFormat,
    pub initial: MemorySearchInitial,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemorySearchComparison {
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemorySearchRefinement {
    Changed,
    Unchanged,
    Increased,
    Decreased,
    Value(MemorySearchComparison, i64),
}

/// Identifies one sample in one search. Old revisions remain distinct
/// across refinements, clears, loads, and session replacement.
#[derive(Clone, Debug)]
pub struct MemorySearchRevision(Arc<()>);

impl MemorySearchRevision {
    /// Issue a distinct revision for a new sample.
    #[must_use]
    pub fn fresh() -> Self {
        Self(Arc::new(()))
    }
}

impl PartialEq for MemorySearchRevision {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for MemorySearchRevision {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemorySearchSummary {
    pub revision: MemorySearchRevision,
    pub cut: Time,
    pub space: AddressSpace,
    pub format: MemorySearchFormat,
    pub total: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemorySearchRow {
    pub address: u64,
    /// Value at the sample cut, interpreted using the search format.
    pub value: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemorySearchPage {
    pub summary: MemorySearchSummary,
    pub rows: Vec<MemorySearchRow>,
}
