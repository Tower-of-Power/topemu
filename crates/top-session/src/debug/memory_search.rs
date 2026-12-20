// SPDX-License-Identifier: MPL-2.0
//! On-demand search over native MD debugger storage.

use alloc::{boxed::Box, vec::Vec};
use top_core::{Md, System};
use top_host_api::{
    AddressSpace, DebugError, MAX_MEMORY_SEARCH_BYTES, MAX_MEMORY_SEARCH_PAGE,
    MemorySearchComparison, MemorySearchEndian, MemorySearchFormat, MemorySearchInitial,
    MemorySearchPage, MemorySearchRefinement, MemorySearchRequest, MemorySearchRevision,
    MemorySearchRow, MemorySearchSignedness, MemorySearchSummary, Time,
};

use super::{CRAM, DebugSession, SRAM, VRAM, VSRAM, WORK_RAM, Z80_RAM, physical_storage};

pub(crate) struct Candidate {
    pub(crate) offset: u32,
    pub(crate) bits: u32,
}

/// Family-agnostic bounded memory search state over any physical storage slice.
pub struct Search {
    pub(crate) request: MemorySearchRequest,
    pub(crate) revision: MemorySearchRevision,
    pub(crate) cut: Time,
    pub(crate) candidates: Vec<Candidate>,
}

impl Search {
    /// Start a bounded search over `storage` for `request` at `cut`.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] when the requested range or exact operand
    /// is outside the search bounds or storage length.
    pub fn start(
        request: MemorySearchRequest,
        cut: Time,
        storage: &[u8],
    ) -> Result<Self, DebugError> {
        let width = request.format.width.bytes();
        if !(width..=MAX_MEMORY_SEARCH_BYTES).contains(&request.len) {
            return Err(DebugError::InvalidTarget);
        }
        if let MemorySearchInitial::Exact(operand) = request.initial {
            validate_value(request.format, operand)?;
        }
        let bytes = region(storage, request)?;
        let mut candidates = Vec::new();
        for (offset, window) in (0_u32..).zip(bytes.windows(width)) {
            let bits = read_bits(request.format.endian, window);
            match request.initial {
                MemorySearchInitial::Exact(operand) if value(request.format, bits) != operand => {}
                _ => candidates.push(Candidate { offset, bits }),
            }
        }
        Ok(Self {
            request,
            revision: MemorySearchRevision::fresh(),
            cut,
            candidates,
        })
    }

    /// Physical space currently being searched.
    #[must_use]
    pub const fn space(&self) -> AddressSpace {
        self.request.space
    }

    /// Summary of the latest retained sample.
    #[must_use]
    pub fn summary(&self) -> MemorySearchSummary {
        MemorySearchSummary {
            revision: self.revision.clone(),
            cut: self.cut,
            space: self.request.space,
            format: self.request.format,
            total: self.candidates.len(),
        }
    }

    /// Refine retained candidates against `storage` at `cut`, issuing a fresh revision.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] when an exact value filter is outside the
    /// search format's representable range or the storage slice no longer covers the range.
    pub fn refine(
        &mut self,
        refinement: MemorySearchRefinement,
        cut: Time,
        storage: &[u8],
    ) -> Result<MemorySearchSummary, DebugError> {
        let request = self.request;
        if let MemorySearchRefinement::Value(_, operand) = refinement {
            validate_value(request.format, operand)?;
        }
        let bytes = region(storage, request)?;
        let width = request.format.width.bytes();
        self.candidates.retain_mut(|candidate| {
            let start = candidate.offset as usize;
            let bits = read_bits(request.format.endian, &bytes[start..start + width]);
            let current = value(request.format, bits);
            let previous = value(request.format, candidate.bits);
            candidate.bits = bits;
            matches(refinement, current, previous)
        });
        self.revision = MemorySearchRevision::fresh();
        self.cut = cut;
        Ok(self.summary())
    }

    /// Read up to `limit` rows starting at zero-based index `offset`.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for an out-of-range offset or invalid limit.
    pub fn page(&self, offset: usize, limit: usize) -> Result<MemorySearchPage, DebugError> {
        if !(1..=MAX_MEMORY_SEARCH_PAGE).contains(&limit) || offset > self.candidates.len() {
            return Err(DebugError::InvalidTarget);
        }
        let rows = self.candidates[offset..]
            .iter()
            .take(limit)
            .map(|candidate| MemorySearchRow {
                address: self.request.address + u64::from(candidate.offset),
                value: value(self.request.format, candidate.bits),
            })
            .collect();
        Ok(MemorySearchPage {
            summary: self.summary(),
            rows,
        })
    }

    /// Verify that `revision`, `cut`, `address`, and live bytes in `storage` still match
    /// the retained sample, returning the freeze length in bytes on success.
    ///
    /// # Errors
    /// Returns [`DebugError::Unavailable`] when the sample is stale or live bytes drifted,
    /// or [`DebugError::InvalidTarget`] when `address` is not in the retained sample.
    pub fn verify_freeze(
        &self,
        revision: &MemorySearchRevision,
        cut: Time,
        address: u64,
        storage: &[u8],
    ) -> Result<u64, DebugError> {
        if *revision != self.revision || self.cut != cut {
            return Err(DebugError::Unavailable);
        }
        let request = self.request;
        let offset = address
            .checked_sub(request.address)
            .and_then(|offset| u32::try_from(offset).ok())
            .ok_or(DebugError::InvalidTarget)?;
        let index = self
            .candidates
            .binary_search_by_key(&offset, |candidate| candidate.offset)
            .map_err(|_| DebugError::InvalidTarget)?;
        let bytes = region(storage, request)?;
        let start = offset as usize;
        let width = request.format.width.bytes();
        let live = read_bits(request.format.endian, &bytes[start..start + width]);
        if live != self.candidates[index].bits {
            return Err(DebugError::Unavailable);
        }
        Ok(width as u64)
    }
}

pub(crate) fn read_bits(endian: MemorySearchEndian, bytes: &[u8]) -> u32 {
    let mut padded = [0; 4];
    match endian {
        MemorySearchEndian::Big => {
            padded[4 - bytes.len()..].copy_from_slice(bytes);
            u32::from_be_bytes(padded)
        }
        MemorySearchEndian::Little => {
            padded[..bytes.len()].copy_from_slice(bytes);
            u32::from_le_bytes(padded)
        }
    }
}

pub(crate) fn value(format: MemorySearchFormat, bits: u32) -> i64 {
    let unsigned = i64::from(bits);
    let modulus = 1_i64 << (format.width.bytes() * 8);
    if format.signedness == MemorySearchSignedness::Signed && unsigned >= modulus / 2 {
        unsigned - modulus
    } else {
        unsigned
    }
}

pub(crate) fn validate_value(format: MemorySearchFormat, operand: i64) -> Result<(), DebugError> {
    let modulus = 1_i64 << (format.width.bytes() * 8);
    let bounds = match format.signedness {
        MemorySearchSignedness::Unsigned => 0..modulus,
        MemorySearchSignedness::Signed => -modulus / 2..modulus / 2,
    };
    if bounds.contains(&operand) {
        Ok(())
    } else {
        Err(DebugError::InvalidTarget)
    }
}

pub(crate) fn matches(refinement: MemorySearchRefinement, current: i64, previous: i64) -> bool {
    use MemorySearchComparison as Compare;
    use MemorySearchRefinement as Refine;
    match refinement {
        Refine::Changed => current != previous,
        Refine::Unchanged => current == previous,
        Refine::Increased => current > previous,
        Refine::Decreased => current < previous,
        Refine::Value(comparison, operand) => match comparison {
            Compare::Equal => current == operand,
            Compare::NotEqual => current != operand,
            Compare::Less => current < operand,
            Compare::LessOrEqual => current <= operand,
            Compare::Greater => current > operand,
            Compare::GreaterOrEqual => current >= operand,
        },
    }
}

pub(crate) fn region(storage: &[u8], request: MemorySearchRequest) -> Result<&[u8], DebugError> {
    let start = usize::try_from(request.address).map_err(|_| DebugError::InvalidTarget)?;
    let end = start
        .checked_add(request.len)
        .ok_or(DebugError::InvalidTarget)?;
    storage.get(start..end).ok_or(DebugError::InvalidTarget)
}

fn search_storage(system: &System<Md>, space: AddressSpace) -> Result<&[u8], DebugError> {
    match space {
        WORK_RAM | Z80_RAM | VRAM | CRAM | VSRAM | SRAM => physical_storage(system, space),
        _ => Err(DebugError::InvalidTarget),
    }
}

impl DebugSession {
    fn admit_memory_search(&self) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        Ok(())
    }

    pub(super) fn memory_search_start_inner(
        &mut self,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_memory_search()?;
        let storage = search_storage(&self.system, request.space)?;
        let search = Search::start(request, self.cut(), storage)?;
        let summary = search.summary();
        self.staging.debug.memory_search = Some(Box::new(search));
        Ok(summary)
    }

    pub(super) fn memory_search_refine_inner(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_memory_search()?;
        let cut = self.cut();
        let search = self
            .staging
            .debug
            .memory_search
            .as_mut()
            .ok_or(DebugError::Unavailable)?;
        let storage = search_storage(&self.system, search.space())?;
        search.refine(refinement, cut, storage)
    }

    pub(super) fn memory_search_page_inner(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.admit_memory_search()?;
        let search = self
            .staging
            .debug
            .memory_search
            .as_ref()
            .ok_or(DebugError::Unavailable)?;
        search.page(offset, limit)
    }

    pub(super) fn memory_search_clear_inner(&mut self) -> Result<(), DebugError> {
        self.admit_memory_search()?;
        self.staging.debug.clear_memory_search();
        Ok(())
    }

    pub(super) fn freeze_memory_search_result_inner(
        &mut self,
        revision: &MemorySearchRevision,
        address: u64,
    ) -> Result<u64, DebugError> {
        self.admit_memory_search()?;
        let cut = self.cut();
        let (space, width) = {
            let search = self
                .staging
                .debug
                .memory_search
                .as_ref()
                .ok_or(DebugError::Unavailable)?;
            let storage = search_storage(&self.system, search.space())?;
            let width = search.verify_freeze(revision, cut, address, storage)?;
            (search.space(), width)
        };
        self.add_freeze_inner(space, address, width)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use top_host_api::MemorySearchWidth;

    #[test]
    fn physical_memory_search_handles_custom_space_and_big_endian_longs() {
        const SYNTH_DRAM: AddressSpace = AddressSpace(40);
        let mut dram = vec![0u8; 256];
        dram[0x20..0x24].copy_from_slice(&0x1234_5678_u32.to_be_bytes());
        dram[0x40..0x44].copy_from_slice(&0x1234_5678_u32.to_be_bytes());

        let request = MemorySearchRequest {
            space: SYNTH_DRAM,
            address: 0,
            len: dram.len(),
            format: MemorySearchFormat {
                width: MemorySearchWidth::Long,
                endian: MemorySearchEndian::Big,
                signedness: MemorySearchSignedness::Unsigned,
            },
            initial: MemorySearchInitial::Exact(0x1234_5678),
        };
        let mut search = Search::start(request, Time::md(10), &dram).unwrap();
        assert_eq!(search.space(), SYNTH_DRAM);
        assert_eq!(search.summary().total, 2);

        dram[0x40..0x44].copy_from_slice(&0x1234_5680_u32.to_be_bytes());
        let summary = search
            .refine(MemorySearchRefinement::Increased, Time::md(20), &dram)
            .unwrap();
        assert_eq!(summary.total, 1);
        let page = search.page(0, 16).unwrap();
        assert_eq!(page.rows.len(), 1);
        assert_eq!(page.rows[0].address, 0x40);
        assert_eq!(page.rows[0].value, 0x1234_5680);

        let width = search
            .verify_freeze(&summary.revision, Time::md(20), 0x40, &dram)
            .unwrap();
        assert_eq!(width, 4);

        // Stale cut and modified bytes are refused.
        assert_eq!(
            search.verify_freeze(&summary.revision, Time::md(21), 0x40, &dram),
            Err(DebugError::Unavailable)
        );
        dram[0x43] = 0x99;
        assert_eq!(
            search.verify_freeze(&summary.revision, Time::md(20), 0x40, &dram),
            Err(DebugError::Unavailable)
        );
    }
}
