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

pub(crate) struct Search {
    pub(crate) request: MemorySearchRequest,
    pub(crate) revision: MemorySearchRevision,
    pub(crate) cut: Time,
    pub(crate) candidates: Vec<Candidate>,
}

impl Search {
    pub(crate) fn summary(&self) -> MemorySearchSummary {
        MemorySearchSummary {
            revision: self.revision.clone(),
            cut: self.cut,
            space: self.request.space,
            format: self.request.format,
            total: self.candidates.len(),
        }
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
        let width = request.format.width.bytes();
        if !(width..=MAX_MEMORY_SEARCH_BYTES).contains(&request.len) {
            return Err(DebugError::InvalidTarget);
        }
        if let MemorySearchInitial::Exact(operand) = request.initial {
            validate_value(request.format, operand)?;
        }
        let bytes = region(search_storage(&self.system, request.space)?, request)?;
        let mut candidates = Vec::new();
        for (offset, window) in (0_u32..).zip(bytes.windows(width)) {
            let bits = read_bits(request.format.endian, window);
            match request.initial {
                MemorySearchInitial::Exact(operand) if value(request.format, bits) != operand => {}
                _ => candidates.push(Candidate { offset, bits }),
            }
        }
        let search = Search {
            request,
            revision: MemorySearchRevision::fresh(),
            cut: self.cut(),
            candidates,
        };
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
        let request = search.request;
        if let MemorySearchRefinement::Value(_, operand) = refinement {
            validate_value(request.format, operand)?;
        }
        let bytes = region(search_storage(&self.system, request.space)?, request)?;
        let width = request.format.width.bytes();
        search.candidates.retain_mut(|candidate| {
            let start = candidate.offset as usize;
            let bits = read_bits(request.format.endian, &bytes[start..start + width]);
            let current = value(request.format, bits);
            let previous = value(request.format, candidate.bits);
            candidate.bits = bits;
            matches(refinement, current, previous)
        });
        search.revision = MemorySearchRevision::fresh();
        search.cut = cut;
        Ok(search.summary())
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
        if !(1..=MAX_MEMORY_SEARCH_PAGE).contains(&limit) || offset > search.candidates.len() {
            return Err(DebugError::InvalidTarget);
        }
        let rows = search.candidates[offset..]
            .iter()
            .take(limit)
            .map(|candidate| MemorySearchRow {
                address: search.request.address + u64::from(candidate.offset),
                value: value(search.request.format, candidate.bits),
            })
            .collect();
        Ok(MemorySearchPage {
            summary: search.summary(),
            rows,
        })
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
        let search = self
            .staging
            .debug
            .memory_search
            .as_ref()
            .ok_or(DebugError::Unavailable)?;
        if *revision != search.revision || search.cut != self.cut() {
            return Err(DebugError::Unavailable);
        }
        let request = search.request;
        let offset = address
            .checked_sub(request.address)
            .and_then(|offset| u32::try_from(offset).ok())
            .ok_or(DebugError::InvalidTarget)?;
        let index = search
            .candidates
            .binary_search_by_key(&offset, |candidate| candidate.offset)
            .map_err(|_| DebugError::InvalidTarget)?;
        let bytes = region(search_storage(&self.system, request.space)?, request)?;
        let start = offset as usize;
        let width = request.format.width.bytes();
        let live = read_bits(request.format.endian, &bytes[start..start + width]);
        if live != search.candidates[index].bits {
            return Err(DebugError::Unavailable);
        }
        self.add_freeze_inner(request.space, address, width as u64)
    }
}
