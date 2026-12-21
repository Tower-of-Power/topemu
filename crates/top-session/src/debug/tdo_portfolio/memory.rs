// SPDX-License-Identifier: MPL-2.0
//! Portfolio memory inspection and `AvailMem` accounting (spec §2.8).

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec::Vec,
};

use top_host_api::{
    TdoPortfolioBlock, TdoPortfolioMemHeader, TdoPortfolioMemList, TdoPortfolioSection,
    TdoPortfolioTask,
};
use top_probe::tdo_portfolio::{LinkRegion, MAX_LIST_NODES, Node, Warning};

use super::{Inspector, check_length, name, warn};

const MAX_HEADERS: usize = 16;
const MAX_LISTS_PER_OWNER: usize = 16;
const MAX_BITMAP_WORDS: u32 = 16;
const MAX_PAGES: u32 = MAX_BITMAP_WORDS * 32;

impl Inspector<'_> {
    pub(super) fn memory(
        &mut self,
        tasks: &TdoPortfolioSection<TdoPortfolioTask>,
        headers: &mut TdoPortfolioSection<TdoPortfolioMemHeader>,
        lists: &mut TdoPortfolioSection<TdoPortfolioMemList>,
    ) {
        for address in self.list(self.node.word(0x78), MAX_HEADERS, LinkRegion::Dram, headers) {
            if let Some(header) = self.mem_header(address, headers) {
                headers.rows.push(header);
            }
        }
        let mut owners = BTreeMap::new();
        let sys = self.node.word(0x74).unwrap_or_default();
        if sys != 0 {
            owners.insert(sys, 0);
        }
        for task in &tasks.rows {
            if let Some(list) = task.memory_list.filter(|&list| list != 0) {
                let owner = owners.entry(list).or_insert(task.item.item);
                if task.parent_task == Some(0) && *owner != 0 {
                    *owner = task.item.item;
                }
            }
        }
        let mut visited = BTreeSet::new();
        for (address, owner) in owners {
            for link in self.list(Some(address), MAX_LISTS_PER_OWNER, LinkRegion::Dram, lists) {
                if visited.insert(link) {
                    if let Some(list) = self.mem_list(link, owner, &headers.rows, lists) {
                        lists.rows.push(list);
                    }
                }
            }
        }
    }

    fn mem_header(
        &self,
        address: u32,
        section: &mut TdoPortfolioSection<TdoPortfolioMemHeader>,
    ) -> Option<TdoPortfolioMemHeader> {
        let node = self.typed(address, 3, false, section)?;
        check_length(node, 0x38, section);
        let types = node.word(0x14)?;
        let base = node.word(0x2c)?;
        let top = node.word(0x30)?;
        let bytes = top.saturating_sub(base);
        let page_size = node.word(0x18)?;
        if !page_size.is_power_of_two()
            || bytes == 0
            || bytes % page_size != 0
            || !(self.memory.dram(base, bytes) || self.memory.vram(base, bytes))
        {
            warn(section, Warning::InvalidPointer(address));
            return None;
        }
        let free_pages = self.bitmap(
            node.word(0x28)?,
            node.byte(0x34)?,
            bytes / page_size,
            section,
        );
        let (count, longest) = page_runs(&free_pages, bytes / page_size);
        Some(TdoPortfolioMemHeader {
            address,
            name: name(node, false, section),
            types,
            base,
            top,
            page_size,
            free_pages,
            system_free: count * page_size,
            system_largest: longest * page_size,
        })
    }

    fn bitmap<T>(
        &self,
        address: u32,
        count: u8,
        pages: u32,
        section: &mut TdoPortfolioSection<T>,
    ) -> Vec<u32> {
        let count = u32::from(count);
        let expected = pages.div_ceil(32);
        if count < expected || count > MAX_BITMAP_WORDS || expected > MAX_BITMAP_WORDS {
            warn(section, Warning::Truncated(address));
        }
        let count = count.min(MAX_BITMAP_WORDS);
        if count == 0 {
            return Vec::new();
        }
        if address < 0x400 || address & 3 != 0 || !self.memory.dram(address, count * 4) {
            warn(section, Warning::InvalidPointer(address));
            return Vec::new();
        }
        (0..count)
            .map(|index| self.memory.word(address + 4 * index))
            .collect()
    }

    fn mem_list(
        &mut self,
        address: u32,
        owner: u32,
        headers: &[TdoPortfolioMemHeader],
        section: &mut TdoPortfolioSection<TdoPortfolioMemList>,
    ) -> Option<TdoPortfolioMemList> {
        let node = self.typed(address, 11, false, section)?;
        check_length(node, 0x30, section);
        let header = node.word(0x20)?;
        let Some(pool) = headers.iter().find(|row| row.address == header) else {
            warn(section, Warning::InvalidPointer(header));
            return None;
        };
        let pages = (pool.top - pool.base) / pool.page_size;
        let words = node.byte(0x2c)?;
        let owned_bits = self.bitmap(node.word(0x18)?, words, pages, section);
        let write_bits = node
            .word(0x1c)
            .filter(|&ptr| ptr != 0)
            .map_or_else(Vec::new, |ptr| self.bitmap(ptr, words, pages, section));
        let free_chunks = self.free_chunks(node, pool, section);
        let aligned_allocations = node
            .word(0x30)
            .map(|list| self.allocations(list, pool, section));
        if node.size() == 0x30 {
            warn(section, Warning::PreV24Fallback(address));
        }
        let owned_bytes = page_runs(&owned_bits, pages).0 * pool.page_size;
        let free = free_chunks.iter().map(|chunk| chunk.size).sum();
        let largest_chunk = free_chunks
            .iter()
            .map(|chunk| chunk.size)
            .max()
            .unwrap_or_default();
        Some(TdoPortfolioMemList {
            address,
            owner,
            header,
            owned_bits,
            write_bits,
            free_chunks,
            aligned_allocations,
            owned: owned_bytes,
            free,
            largest_chunk,
            allocated: owned_bytes.saturating_sub(free),
        })
    }

    fn free_chunks(
        &mut self,
        node: Node<'_>,
        pool: &TdoPortfolioMemHeader,
        section: &mut TdoPortfolioSection<TdoPortfolioMemList>,
    ) -> Vec<TdoPortfolioBlock> {
        let mut end = pool.base;
        let mut chunks = Vec::new();
        let region = LinkRegion::Pool {
            base: pool.base,
            top: pool.top,
        };
        for address in self.list(node.word(0x24), MAX_LIST_NODES, region, section) {
            let size = self.memory.word(address + 0xc);
            if self.memory.byte(address + 8) != 1
                || self.memory.byte(address + 9) != 1
                || address < end
                || size < 16
                || size & 15 != 0
                || address.checked_add(size).is_none_or(|top| top > pool.top)
            {
                warn(section, Warning::InvalidPointer(address));
                continue;
            }
            end = address + size;
            chunks.push(TdoPortfolioBlock { address, size });
        }
        chunks
    }

    fn allocations(
        &mut self,
        list: u32,
        pool: &TdoPortfolioMemHeader,
        section: &mut TdoPortfolioSection<TdoPortfolioMemList>,
    ) -> Vec<TdoPortfolioBlock> {
        let mut allocations = Vec::new();
        for link in self.list(Some(list), MAX_LIST_NODES, LinkRegion::Dram, section) {
            if !self.memory.dram(link, 0x10) {
                warn(section, Warning::InvalidPointer(link));
                continue;
            }
            let address = self.memory.word(link + 8);
            let size = self.memory.word(link + 0xc);
            if address & 15 != 0
                || address < pool.base
                || size == 0
                || address.checked_add(size).is_none_or(|top| top > pool.top)
            {
                warn(section, Warning::InvalidPointer(address));
                continue;
            }
            allocations.push(TdoPortfolioBlock { address, size });
        }
        allocations
    }
}

fn page_runs(words: &[u32], pages: u32) -> (u32, u32) {
    let (mut count, mut run, mut longest) = (0, 0, 0);
    for page in 0..pages.min(MAX_PAGES) {
        let word_index = usize::try_from(page / 32).unwrap_or(usize::MAX);
        let Some(word) = words.get(word_index) else {
            break;
        };
        if (word >> (page % 32)) & 1 == 1 {
            count += 1;
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    (count, longest)
}
