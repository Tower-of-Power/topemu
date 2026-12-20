// SPDX-License-Identifier: MPL-2.0
//! PPU memory spaces: 64 KiB VRAM, 512 B CGRAM and 544 B OAM.

use top_state::{MemBlock, MemClass, MemId};

/// 64 KiB word-addressed VRAM (`32,768` 16-bit words).
pub const VRAM_LEN: usize = 0x1_0000;
/// 512-byte CGRAM (`256` 15-bit BGR555 words).
pub const CGRAM_LEN: usize = 512;
/// 544-byte OAM (`512` B low table + `32` B packed high table).
pub const OAM_LEN: usize = 544;

/// Backing `MemBlock` storage for S-PPU VRAM, CGRAM and OAM.
pub struct PpuRam {
    vram: MemBlock,
    cgram: MemBlock,
    oam: MemBlock,
}

impl Default for PpuRam {
    fn default() -> Self {
        Self::new(
            MemId {
                path: [0; 4],
                key: 4,
            },
            MemId {
                path: [0; 4],
                key: 5,
            },
            MemId {
                path: [0; 4],
                key: 6,
            },
        )
    }
}

impl PpuRam {
    /// Allocate zero-filled VRAM, CGRAM and OAM blocks with the given savestate IDs.
    #[must_use]
    pub fn new(vram_id: MemId, cgram_id: MemId, oam_id: MemId) -> Self {
        Self {
            vram: MemBlock::new(vram_id, MemClass::Volatile, VRAM_LEN),
            cgram: MemBlock::new(cgram_id, MemClass::Volatile, CGRAM_LEN),
            oam: MemBlock::new(oam_id, MemClass::Volatile, OAM_LEN),
        }
    }

    #[must_use]
    pub const fn vram_block(&self) -> &MemBlock {
        &self.vram
    }

    #[must_use]
    pub const fn vram_block_mut(&mut self) -> &mut MemBlock {
        &mut self.vram
    }

    #[must_use]
    pub const fn cgram_block(&self) -> &MemBlock {
        &self.cgram
    }

    #[must_use]
    pub const fn cgram_block_mut(&mut self) -> &mut MemBlock {
        &mut self.cgram
    }

    #[must_use]
    pub const fn oam_block(&self) -> &MemBlock {
        &self.oam
    }

    #[must_use]
    pub const fn oam_block_mut(&mut self) -> &mut MemBlock {
        &mut self.oam
    }

    #[must_use]
    pub fn vram(&self) -> &[u8] {
        self.vram.bytes()
    }

    #[must_use]
    pub fn cgram(&self) -> &[u8] {
        self.cgram.bytes()
    }

    #[must_use]
    pub fn oam(&self) -> &[u8] {
        self.oam.bytes()
    }

    /// Read one 16-bit little-endian word from VRAM at 15-bit `word_addr`.
    #[must_use]
    pub fn read_vram_word(&self, word_addr: u16) -> u16 {
        let base = usize::from(word_addr & 0x7fff) * 2;
        let bytes = self.vram.bytes();
        let lo = bytes.get(base).copied().unwrap_or(0);
        let hi = bytes.get(base + 1).copied().unwrap_or(0);
        u16::from_le_bytes([lo, hi])
    }

    /// Write the low byte of VRAM word `word_addr`.
    pub fn write_vram_low(&mut self, word_addr: u16, value: u8) {
        let base = usize::from(word_addr & 0x7fff) * 2;
        let _ = self.vram.set(base, value);
    }

    /// Write the high byte of VRAM word `word_addr`.
    pub fn write_vram_high(&mut self, word_addr: u16, value: u8) {
        let base = usize::from(word_addr & 0x7fff) * 2 + 1;
        let _ = self.vram.set(base, value);
    }

    /// Read one 15-bit BGR555 word from CGRAM entry `index`.
    #[must_use]
    pub fn read_cgram_word(&self, index: u8) -> u16 {
        let base = usize::from(index) * 2;
        let bytes = self.cgram.bytes();
        let lo = bytes.get(base).copied().unwrap_or(0);
        let hi = bytes.get(base + 1).copied().unwrap_or(0);
        u16::from_le_bytes([lo, hi & 0x7f])
    }

    /// Read one raw byte from CGRAM (`0..512`).
    #[must_use]
    pub fn read_cgram_byte(&self, byte_addr: usize) -> u8 {
        self.cgram
            .bytes()
            .get(byte_addr & 0x1ff)
            .copied()
            .unwrap_or(0)
    }

    /// Commit one 15-bit BGR555 word to CGRAM entry `index`.
    pub fn write_cgram_word(&mut self, index: u8, word: u16) {
        let base = usize::from(index) * 2;
        let [lo, hi] = (word & 0x7fff).to_le_bytes();
        let _ = self.cgram.write(base, &[lo, hi]);
    }

    /// Read one raw byte from OAM (`0..544`).
    #[must_use]
    pub fn read_oam_byte(&self, addr: usize) -> u8 {
        self.oam.bytes().get(addr).copied().unwrap_or(0)
    }

    /// Write one raw byte to OAM (`0..544`).
    pub fn write_oam_byte(&mut self, addr: usize, value: u8) {
        if addr < OAM_LEN {
            let _ = self.oam.set(addr, value);
        }
    }

    /// Write a pair of bytes to an even low-table OAM address (`0..512`).
    pub fn write_oam_pair(&mut self, even_addr: usize, lo: u8, hi: u8) {
        let base = even_addr & 0x1fe;
        let _ = self.oam.write(base, &[lo, hi]);
    }
}
