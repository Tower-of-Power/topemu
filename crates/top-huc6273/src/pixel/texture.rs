// SPDX-License-Identifier: MPL-2.0

use top_state::{MemBlock, MemClass, MemId};

use super::{WORDS, memory_word};

const TEXTURE_ID: MemId = MemId {
    path: *b"AURA",
    key: 1,
};

/// Shared texture RAM (quirk 5). Addresses are absolute texel indices, with
/// 65,536 texels per bank. A packed CPU or macro word consumes two texels.
pub struct TextureMemory {
    data: MemBlock,
    address_mask: u32,
    texel_mask: u16,
}

impl TextureMemory {
    /// Allocates the strapped number of banks (8, 16, or 32) and 9- or 12-bit
    /// texels. Unsupported inputs select eight banks and nine-bit texels.
    #[must_use]
    pub fn new(banks: u8, texel_bits: u8) -> Self {
        let banks: u32 = match banks {
            16 => 16,
            32 => 32,
            _ => 8,
        };
        Self {
            data: MemBlock::new(TEXTURE_ID, MemClass::Volatile, banks as usize * WORDS * 2),
            address_mask: (banks << 16) - 1,
            texel_mask: if texel_bits == 12 { 0x0fff } else { 0x01ff },
        }
    }

    /// Reads one texel through the board's address and data masks.
    #[must_use]
    pub fn read(&self, texel: u32) -> u16 {
        memory_word(&self.data, (texel & self.address_mask) as usize) & self.texel_mask
    }

    /// Writes one texel through the board's address and data masks.
    pub fn write(&mut self, texel: u32, value: u16) {
        let _ = self.data.set16w(
            (texel & self.address_mask) as usize,
            value & self.texel_mask,
        );
    }

    /// Combines the two low octets in little-endian order, crossing banks.
    #[must_use]
    pub fn read_packed(&self, texel: u32) -> u16 {
        (self.read(texel) & 0xff) | (self.read(texel.wrapping_add(1)) << 8)
    }

    /// Splits a word across two texels, clearing their upper bits.
    pub fn write_packed(&mut self, texel: u32, value: u16) {
        let [low, high] = value.to_le_bytes();
        self.write(texel, u16::from(low));
        self.write(texel.wrapping_add(1), u16::from(high));
    }

    /// Fixed-size texture block for serialization.
    #[must_use]
    pub const fn memory(&self) -> &MemBlock {
        &self.data
    }

    /// Mutable texture block for the state visitor.
    #[must_use]
    pub const fn memory_mut(&mut self) -> &mut MemBlock {
        &mut self.data
    }
}

impl Default for TextureMemory {
    fn default() -> Self {
        Self::new(8, 9)
    }
}
