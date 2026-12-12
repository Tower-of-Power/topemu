// SPDX-License-Identifier: MPL-2.0
//! H §8. The data RAM survives full purge. A fill cursor can be saved
//! between longwords, including before the requested longword arrives.
use top_bus::Size;
use top_state::{MemBlock, MemClass, MemId, pod_struct};
#[derive(Clone, Copy, Debug)]
pub struct CacheControl {
    pub ccr: u8,
    pub tags: [[u32; 64]; 4],
    pub lru: [u8; 64],
}
pod_struct!(CacheControl {
    1 => ccr: u8,
    2 => tags: [[u32; 64]; 4],
    3 => lru: [u8; 64],
});
impl CacheControl {
    pub const POWER: Self = Self {
        ccr: 0,
        tags: [[0; 64]; 4],
        lru: [0; 64],
    };
    pub fn configure(&mut self, value: u8) {
        if value & 0x10 != 0 {
            for way in &mut self.tags {
                for tag in way {
                    *tag &= !4;
                }
            }
            self.lru.fill(0);
        }
        self.ccr = value & 0xcf;
    }
    pub(crate) fn set(addr: u32) -> usize {
        (addr as usize >> 4) & 63
    }
    fn tag(addr: u32) -> u32 {
        addr & 0x1fff_fc00
    }
    #[must_use]
    pub fn lookup(&self, addr: u32) -> Option<usize> {
        self.tags
            .iter()
            .position(|tags| tags[Self::set(addr)] == Self::tag(addr) | 4)
    }
    pub fn touch(&mut self, addr: u32, way: usize) {
        let lru = &mut self.lru[Self::set(addr)];
        let (clear, set) = [(0x38, 0), (0x06, 0x20), (0x01, 0x14), (0, 0x0b)][way & 3];
        *lru = (*lru & !clear) | set;
    }
    /// Unprescribed software-written LRU can describe a cyclic relation.
    /// SPEC-QUESTION: H table 8.4 has no victim for such a relation.
    pub fn allocate(&mut self, addr: u32) -> Option<usize> {
        let set = Self::set(addr);
        let lru = self.lru[set];
        let way = if self.ccr & 8 != 0 {
            if lru & 1 == 0 { 3 } else { 2 }
        } else {
            [(0x38, 0x38), (0x26, 0x06), (0x15, 0x01), (0x0b, 0)]
                .iter()
                .position(|&(mask, value)| lru & mask == value)?
        };
        self.tags[way][set] = Self::tag(addr) | 4;
        self.touch(addr, way);
        Some(way)
    }
    pub fn purge(&mut self, addr: u32, reset_lru: bool) {
        let set = Self::set(addr);
        for way in &mut self.tags {
            if way[set] == Self::tag(addr) | 4 {
                way[set] &= !4;
                if reset_lru {
                    self.lru[set] = 0;
                }
            }
        }
    }
    #[must_use]
    pub fn address_array(&self, addr: u32) -> u32 {
        let set = Self::set(addr);
        self.tags[usize::from(self.ccr >> 6)][set] | (u32::from(self.lru[set]) << 4)
    }
    pub fn set_address_array(&mut self, addr: u32, data: u32) {
        let set = Self::set(addr);
        self.tags[usize::from(self.ccr >> 6)][set] = Self::tag(addr) | (addr & 4);
        self.lru[set] = ((data >> 4) & 63) as u8;
    }
}
/// Set-major view for instruction fetch. The serialized controller remains
/// way-major. `recent` is valid only while the last touch still owns the LRU.
#[derive(Clone, Copy)]
pub(crate) struct FetchSet {
    tags: [u32; 4],
    recent: u32,
}
impl FetchSet {
    pub const EMPTY: Self = Self {
        tags: [0; 4],
        recent: 0,
    };
    pub fn sync(&mut self, ctrl: &CacheControl, set: usize) {
        self.tags = core::array::from_fn(|way| ctrl.tags[way][set]);
        self.forget_touch();
    }
    pub fn forget_touch(&mut self) {
        self.recent = 0;
    }
    #[inline]
    pub fn recent_way(&self, addr: u32) -> Option<usize> {
        (self.recent & !3 == CacheControl::tag(addr) | 4).then_some((self.recent & 3) as usize)
    }
    pub fn touch(&mut self, ctrl: &mut CacheControl, addr: u32) -> Option<usize> {
        let tag = CacheControl::tag(addr) | 4;
        let way = self.tags.iter().position(|&entry| entry == tag)?;
        ctrl.touch(addr, way);
        self.recent = tag | u32::from(way.to_le_bytes()[0]);
        Some(way)
    }
}
#[must_use]
pub const fn fill_address(addr: u32, beat: u8) -> u32 {
    (addr & !15) | ((addr.wrapping_add(4 * (beat as u32 + 1))) & 0x0c)
}
pub(crate) fn ram(path: [u8; 4]) -> MemBlock {
    MemBlock::new(MemId { path, key: 1 }, MemClass::Volatile, 4096)
}
pub(crate) fn index(way: usize, addr: u32) -> usize {
    ((way & 3) << 10) | (addr as usize & 1023)
}
pub(crate) fn get(data: &MemBlock, index: usize, size: Size) -> u32 {
    let bytes = data.bytes();
    let index = index & 4095;
    // An aligned access never wraps: read it as one big-endian value.
    if let Some(&[a, b, c, d]) = bytes.get(index..index + 4) {
        return match size {
            Size::Byte => u32::from(a),
            Size::Word => u32::from(u16::from_be_bytes([a, b])),
            Size::Long => u32::from_be_bytes([a, b, c, d]),
        };
    }
    let mut v = 0;
    for offset in 0..size as usize {
        v = (v << 8) | u32::from(bytes[(index + offset) & 4095]);
    }
    v
}
pub(crate) fn fetch_pair(data: &MemBlock, index: usize) -> u32 {
    u32::from_be_bytes(
        data.bytes()[index..][..4]
            .try_into()
            .expect("cache longword"),
    )
}
pub(crate) fn put(
    dirty: &mut [bool; 256],
    data: &mut MemBlock,
    index: usize,
    size: Size,
    value: u32,
) {
    let bytes = value.to_be_bytes();
    // Every caller passes a masked index of an aligned access: it is in range.
    let _ = data.write(index, &bytes[4 - size as usize..]);
    dirty[index / 16] = true;
}

// Play follows the pinned interpreter's address-array representation. Keep
// the shared physical tags in Tower's format (valid at bit 2).
impl CacheControl {
    pub(crate) fn play_configure(&mut self, value: u8) {
        self.ccr = value & 0xcf;
        let ways = if value & 16 != 0 {
            4
        } else if value & 8 != 0 {
            2
        } else {
            return;
        };
        for way in &mut self.tags[..ways] {
            for tag in way {
                *tag &= !4;
            }
        }
        self.lru.fill(0);
    }

    #[inline]
    pub(crate) fn play_hit(&mut self, addr: u32) -> Option<usize> {
        let set = Self::set(addr);
        let tag = Self::tag(addr) | 4;
        let way = self.tags.iter().rposition(|tags| tags[set] == tag)?;
        self.touch(addr, way);
        Some(way)
    }

    pub(crate) fn play_victim(&self, addr: u32) -> usize {
        let lru = self.lru[Self::set(addr)];
        let way = [(0x38, 0x38), (0x26, 0x06), (0x15, 0x01)]
            .iter()
            .position(|&(mask, value)| lru & mask == value)
            .unwrap_or(3);
        if self.ccr & 8 != 0 { way | 2 } else { way }
    }

    pub(crate) fn play_fill(&mut self, addr: u32, way: usize) {
        self.tags[way][Self::set(addr)] = Self::tag(addr) | 4;
        self.touch(addr, way);
    }

    pub(crate) fn play_array(&mut self, addr: u32, write: Option<u32>) -> u32 {
        let set = Self::set(addr);
        let tag = &mut self.tags[usize::from(self.ccr >> 6)][set];
        if let Some(value) = write {
            *tag = Self::tag(addr) | (addr & 4);
            self.lru[set] = ((value >> 6) & 63).to_le_bytes()[0];
        }
        let status = if *tag & 4 == 0 { 1 << 19 } else { 2 };
        Self::tag(*tag >> 10) | (u32::from(self.lru[set]) << 4) | status
    }
}
