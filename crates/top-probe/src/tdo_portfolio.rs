// SPDX-License-Identifier: MPL-2.0
//! Portfolio OS V24 passive memory ABI (3DO).
//!
//! The kernel publishes a low-memory handoff and a PC-relative SWI handler.
//! Both paths must agree when independently validated.
//!
//! | Address/offset | Meaning |
//! | --- | --- |
//! | 0x08, 0x28 | SWI vector, loaded AIF base |
//! | AIF + 0x100 | `KernelBase` pointer |
//! | Node + 0x08..0x24 | Type, size, name and item prefix |
//! | List + 0x14..0x20 | Head, forward sentinel, tail |
//! | `KernelBase` + 0x7C, 0xAC | Folio list and item table |
//!
//! 1. Reset shadow makes the low vectors ineligible for discovery.
//! 2. List links use overlapping sentinels. Item table entries carry a
//!    separate generation and require 16-byte aligned item pointers.
//! 3. SWIs index negative folio vectors after the user vector range.
//!
//! Known unknowns are U-1080 (early layouts), U-1081 (SWI slots) and
//! U-1082 (low-memory handoff availability).
//!
//! Reference: `docs/specs/3do-portfolio-os-debug.md:21` (discovery),
//! `:173` (guest ABI), `:652` (SWIs), and `:993` (passive bounds).

mod swi;
pub use swi::{DecodedSwi, decode_swi, resolve_swi, swi_name};

use alloc::{collections::BTreeSet, string::String, vec::Vec};

use top_core::tdo::debug::{ArmMemory, arm_branch_target};

pub const MAX_LIST_NODES: usize = 1024;
const MAX_STRING_BYTES: u32 = 128;
const ITEM_INDEX: u32 = 0xfff;
const KERNEL: u8 = 1;
pub const FOLIO: u8 = 4;
pub const TASK: u8 = 5;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Warning {
    Truncated(u32),
    CycleDetected(u32),
    InvalidPointer(u32),
    BrokenBacklink(u32),
    PreV24Fallback(u32),
    InvalidItem(u32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiscoveryPath {
    LowMem,
    SwiVector,
    Both,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LayoutConfidence {
    ExactV24,
    PreV24Partial,
    UnknownVersion,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KernelVersion {
    pub version: u8,
    pub revision: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KernelBase {
    pub address: u32,
    pub size: u32,
    pub version: KernelVersion,
    pub confidence: LayoutConfidence,
    pub path: DiscoveryPath,
    pub cpu_flags: u32,
    pub item_table: u32,
    pub item_slots: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Detection {
    NotDetected,
    Conflict { low_mem: u32, swi_vector: u32 },
    Detected(KernelBase),
}

/// A checked view of one sized DRAM node.
#[derive(Clone, Copy)]
pub struct Node<'a> {
    memory: ArmMemory<'a>,
    address: u32,
    size: u32,
}

impl Node<'_> {
    #[must_use]
    pub const fn address(self) -> u32 {
        self.address
    }

    #[must_use]
    pub const fn size(self) -> u32 {
        self.size
    }

    #[must_use]
    pub fn byte(self, offset: u32) -> Option<u8> {
        (offset < self.size).then(|| self.memory.byte(self.address + offset))
    }

    #[must_use]
    pub fn word(self, offset: u32) -> Option<u32> {
        (offset % 4 == 0 && offset <= self.size.saturating_sub(4))
            .then(|| self.memory.word(self.address + offset))
    }

    #[must_use]
    pub fn kind(self) -> (u8, u8) {
        (
            self.memory.byte(self.address + 8),
            self.memory.byte(self.address + 9),
        )
    }

    #[must_use]
    pub fn flags(self) -> u8 {
        self.memory.byte(self.address + 0xb)
    }

    #[must_use]
    pub fn is_kernel_type(self, kind: u8) -> bool {
        self.kind() == (KERNEL, kind)
    }

    /// # Errors
    /// The advertised name ran outside the permitted memory or exceeded the cap.
    pub fn name(self, item: bool) -> Result<Option<String>, Warning> {
        if self.flags() & 0x80 == 0 {
            return Ok(None);
        }
        let Some(address) = self.word(0x10) else {
            return Err(Warning::Truncated(self.address));
        };
        if address == 0 {
            return Ok(None);
        }
        let rom_backed = !item || self.byte(0x17).is_some_and(|flags| flags & 0x40 != 0);
        string(self.memory, address, rom_backed).map(Some)
    }
}

fn string(memory: ArmMemory<'_>, address: u32, rom: bool) -> Result<String, Warning> {
    let mut name = String::new();
    for at in address..address.saturating_add(MAX_STRING_BYTES) {
        if !(at >= 0x400 && memory.dram(at, 1) || rom && (0x0300_0000..0x0310_0000).contains(&at)) {
            return Err(Warning::InvalidPointer(at));
        }
        match memory.byte(at) {
            0 => return Ok(name),
            byte @ b' '..=b'~' => name.push(char::from(byte)),
            _ => name.push(char::REPLACEMENT_CHARACTER),
        }
    }
    Err(Warning::Truncated(address))
}

fn dram(memory: ArmMemory<'_>, address: u32, size: u32, align: u32) -> bool {
    address >= 0x400 && address & (align - 1) == 0 && memory.dram(address, size)
}

/// # Errors
/// The node header, advertised span, size or required alignment is invalid.
pub fn read_node(memory: ArmMemory<'_>, address: u32, item: bool) -> Result<Node<'_>, Warning> {
    let min_size = if item { 0x24 } else { 0x10 };
    if !dram(memory, address, min_size, if item { 16 } else { 4 }) {
        return Err(Warning::InvalidPointer(address));
    }
    let size = memory.word(address + 0xc);
    if size < min_size {
        return Err(Warning::Truncated(address));
    }
    if size & 3 != 0 || !memory.dram(address, size) {
        return Err(Warning::InvalidPointer(address));
    }
    let node = Node {
        memory,
        address,
        size,
    };
    if item && node.flags() & 0x10 == 0 {
        return Err(Warning::InvalidItem(address));
    }
    Ok(node)
}

#[derive(Clone, Copy)]
pub enum LinkRegion {
    Dram,
    ItemHook { offset: u32, kind: u8 },
    Pool { base: u32, top: u32 },
}

#[derive(Default)]
pub struct ListWalk {
    pub links: Vec<u32>,
    pub warnings: Vec<Warning>,
}

/// Walk an Exec-style list of links. Use the returned links to recover any
/// enclosing node. Both the walk budget and the link-address space are bounded.
#[must_use]
pub fn walk_list(memory: ArmMemory<'_>, address: u32, cap: usize, region: LinkRegion) -> ListWalk {
    let mut walk = ListWalk::default();
    if !list_anchor(memory, address) {
        walk.warnings.push(Warning::InvalidPointer(address));
        return walk;
    }
    let end = address + 0x18;
    let mut prev = address + 0x14;
    let mut link = memory.word(prev);
    let mut visited = BTreeSet::new();
    while link != end {
        if visited.contains(&link) {
            walk.warnings.push(Warning::CycleDetected(link));
            return walk;
        }
        if walk.links.len() >= cap.min(MAX_LIST_NODES) {
            walk.warnings.push(Warning::Truncated(link));
            return walk;
        }
        if let Err(warning) = validate_link(memory, link, region) {
            walk.warnings.push(warning);
            return walk;
        }
        visited.insert(link);
        if memory.word(link + 4) != prev {
            walk.warnings.push(Warning::BrokenBacklink(link));
        }
        walk.links.push(link);
        prev = link;
        link = memory.word(link);
    }
    if memory.word(address + 0x1c) != prev {
        walk.warnings.push(Warning::BrokenBacklink(address));
    }
    walk
}

fn validate_link(memory: ArmMemory<'_>, link: u32, region: LinkRegion) -> Result<(), Warning> {
    let valid = match region {
        LinkRegion::Dram => dram(memory, link, 8, 4),
        LinkRegion::ItemHook { offset, kind } => {
            let base = link
                .checked_sub(offset)
                .ok_or(Warning::InvalidPointer(link))?;
            let node = read_node(memory, base, true)?;
            if !node.is_kernel_type(kind) {
                return Err(Warning::InvalidItem(base));
            }
            if offset.checked_add(8).is_none_or(|end| end > node.size()) {
                return Err(Warning::Truncated(base));
            }
            link % 4 == 0
        }
        LinkRegion::Pool { base, top } => {
            link % 16 == 0
                && link >= base
                && link.checked_add(0x10).is_some_and(|end| end <= top)
                && (dram(memory, link, 0x10, 16) || memory.vram(link, 0x10))
        }
    };
    if valid {
        Ok(())
    } else {
        Err(Warning::InvalidPointer(link))
    }
}

fn list_anchor(memory: ArmMemory<'_>, address: u32) -> bool {
    dram(memory, address, 0x20, 4)
        && memory.byte(address + 8) == KERNEL
        && memory.byte(address + 9) == 2
        && memory.word(address + 0xc) == 0x20
        && memory.word(address + 0x18) == 0
}

fn validate(memory: ArmMemory<'_>, address: u32) -> Option<KernelBase> {
    if !dram(memory, address, 0x114, 16) {
        return None;
    }
    let node = read_node(memory, address, true).ok()?;
    if !node.is_kernel_type(FOLIO)
        || !(0xc0..=0x400).contains(&node.size())
        || node.word(0x18)? != 1
        || !node.name(true).ok()??.eq_ignore_ascii_case("kernel")
    {
        return None;
    }
    let swi = u32::from(node.byte(0x29)?);
    let user = u32::from(node.byte(0x2a)?);
    let folios = node.word(0x7c)?;
    let table = node.word(0xac)?;
    let slots = node.word(0xb0)?;
    let cpu_flags = node.word(0xb4)?;
    if swi < 20
        || user < 16
        || address < 4 * (swi + user)
        || cpu_flags & 8 == 0
        || !(128..=4096).contains(&slots)
        || slots % 128 != 0
        || !dram(memory, table, 4, 4)
    {
        return None;
    }
    let block = memory.word(table);
    if !dram(memory, block, 16, 4)
        || memory.word(block + 8) != address
        || memory.word(block + 12) != 1
        || !walk_list(memory, folios, 64, LinkRegion::Dram)
            .links
            .contains(&address)
    {
        return None;
    }
    let version = KernelVersion {
        version: node.byte(0x14)?,
        revision: node.byte(0x15)?,
    };
    let confidence = match (version.version, node.size()) {
        (24, 0x11c) => LayoutConfidence::ExactV24,
        (20..=23, _) => LayoutConfidence::PreV24Partial,
        _ => LayoutConfidence::UnknownVersion,
    };
    Some(KernelBase {
        address,
        size: node.size(),
        version,
        confidence,
        path: DiscoveryPath::LowMem,
        cpu_flags,
        item_table: table,
        item_slots: slots,
    })
}

fn literal(memory: ArmMemory<'_>, pc: u32, instruction: u32) -> Option<u32> {
    let base = pc.checked_add(8)?;
    let displacement = instruction & 0xfff;
    let address = if instruction & (1 << 23) == 0 {
        base.checked_sub(displacement)?
    } else {
        base.checked_add(displacement)?
    };
    (address % 4 == 0 && memory.dram(address, 4)).then(|| memory.word(address))
}

fn vector_candidate(memory: ArmMemory<'_>) -> Option<KernelBase> {
    if !memory.dram(8, 4) {
        return None;
    }
    let vector = memory.word(8);
    let target = match vector {
        word if word & 0xff00_0000 == 0xea00_0000 => arm_branch_target(8, word),
        word if word & 0xff7f_f000 == 0xe51f_f000 => literal(memory, 8, word)?,
        _ => return None,
    };
    for displacement in (0..128).step_by(4) {
        let pc = target.checked_add(displacement)?;
        if !dram(memory, pc, 4, 4) {
            break;
        }
        let word = memory.word(pc);
        if word & 0xff7f_f000 == 0xe51f_8000 {
            if let Some(kernel) = literal(memory, pc, word).and_then(|addr| validate(memory, addr))
            {
                return Some(kernel);
            }
        }
    }
    None
}

#[must_use]
pub fn discover(memory: ArmMemory<'_>) -> Detection {
    if memory.overlay_active() || !memory.dram(0x28, 4) {
        return Detection::NotDetected;
    }
    let sherry = memory.word(0x28);
    let primary = dram(memory, sherry, 0x104, 4)
        .then(|| memory.word(sherry + 0x100))
        .and_then(|address| validate(memory, address));
    let secondary = vector_candidate(memory);
    let (mut kernel, path) = match (primary, secondary) {
        (Some(a), Some(b)) if a.address != b.address => {
            return Detection::Conflict {
                low_mem: a.address,
                swi_vector: b.address,
            };
        }
        (Some(a), Some(_)) => (a, DiscoveryPath::Both),
        (Some(a), None) => (a, DiscoveryPath::LowMem),
        (None, Some(b)) => (b, DiscoveryPath::SwiVector),
        (None, None) => return Detection::NotDetected,
    };
    kernel.path = path;
    Detection::Detected(kernel)
}

impl KernelBase {
    #[must_use]
    pub fn node(self, memory: ArmMemory<'_>) -> Option<Node<'_>> {
        read_node(memory, self.address, true).ok()
    }

    /// Read a live slot and verify the full handle (including its generation).
    ///
    /// # Errors
    /// The slot points outside fitted DRAM, or the item identity is inconsistent.
    pub fn item_at(self, memory: ArmMemory<'_>, index: u32) -> Result<Option<Node<'_>>, Warning> {
        if index >= self.item_slots.min(4096) {
            return Ok(None);
        }
        let table_ptr = self
            .item_table
            .checked_add((index >> 7) * 4)
            .filter(|&address| dram(memory, address, 4, 4))
            .ok_or(Warning::InvalidPointer(self.item_table))?;
        let block = memory.word(table_ptr);
        if !dram(memory, block, 128 * 8, 4) {
            return Err(Warning::InvalidPointer(block));
        }
        let slot = block + (index & 0x7f) * 8;
        let address = memory.word(slot);
        if address == 0 {
            return Ok(None);
        }
        let item = memory.word(slot + 4);
        let node = read_node(memory, address, true)?;
        if item & 0x8000_0fff != index || node.word(0x18) != Some(item) {
            return Err(Warning::InvalidItem(address));
        }
        Ok(Some(node))
    }
}

/// Read the live (and potentially patched) handler pointer.
///
/// # Errors
/// The folio advertises a vector table outside fitted DRAM.
pub fn handler(memory: ArmMemory<'_>, folio: Node<'_>, index: u8) -> Result<Option<u32>, Warning> {
    let Some(user) = folio.byte(0x2a) else {
        return Err(Warning::Truncated(folio.address));
    };
    if folio.byte(0x29).is_none_or(|count| index >= count) {
        return Ok(None);
    }
    vector_target(memory, folio, u32::from(user) + 1 + u32::from(index))
}

/// Resolve the user vector at negative slot `-number`. The caller supplies
/// its one-based magnitude, so zero never reads into the folio header.
///
/// # Errors
/// The folio advertises a vector table outside fitted DRAM.
pub fn user_handler(
    memory: ArmMemory<'_>,
    folio: Node<'_>,
    number: u8,
) -> Result<Option<u32>, Warning> {
    let Some(max) = folio.byte(0x2a) else {
        return Err(Warning::Truncated(folio.address));
    };
    if number == 0 || number > max {
        return Ok(None);
    }
    vector_target(memory, folio, u32::from(number))
}

fn vector_target(
    memory: ArmMemory<'_>,
    folio: Node<'_>,
    slot: u32,
) -> Result<Option<u32>, Warning> {
    let slot = folio
        .address
        .checked_sub(4 * slot)
        .filter(|&address| dram(memory, address, 4, 4))
        .ok_or(Warning::InvalidPointer(folio.address))?;
    let target = memory.word(slot);
    Ok((target != 0).then_some(target))
}

#[must_use]
pub const fn item_index(item: u32) -> u32 {
    item & ITEM_INDEX
}
