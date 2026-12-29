// SPDX-License-Identifier: MPL-2.0
//! # Internal wave RAM / register DMA
//!
//! ## Overview
//!
//! Common registers `2880..=288C` configure an internal DMA engine that moves
//! 32-bit words between wave RAM (`DMEA`) and the 32 KiB AICA register block
//! (`DRGA`) in either direction (`DDIR`), or clears the destination with zeros
//! (`DGATE`). Official \[5] §8.4.5.
//!
//! ## Register layout
//!
//! | Offset | Bits | Field |
//! |---|---|---|
//! | `2880` | 15..9 | `DMEA` bits 22..16 (7 bits, covering up to 8 MiB) |
//! | `2884` | 15..2 | `DMEA` bits 15..2 (4-byte aligned) |
//! | `2888` | 15, 14..2 | `DGATE` (clear instead of copy), `DRGA` (4-byte aligned register offset) |
//! | `288C` | 15, 14..2, 0 | `DDIR` (1 = registers to wave RAM, 0 = wave RAM to registers), `DLG` (byte length), `DEXE` |
//!
//! Official \[5] §8.4.5; 23-bit `DMEA` across 8 MiB wave RAM on NAOMI is
//! single-source \[7]\[8].
//!
//! ## Behaviour and quirks
//!
//! 1. **Wave RAM wrapping.** `DMEA` carries all 23 address bits
//!    (`0000_0000..=007F_FFFC`). Each 4-byte transfer step wraps modulo
//!    [`WaveRamGeometry::bytes`]: 2 MiB on Dreamcast (`001F_FFFF`) and 8 MiB
//!    on NAOMI (`007F_FFFF`).
//! 2. **Register wrapping.** Each register step wraps within the 32 KiB
//!    register block (`0000..=7FFC`). Registers occupy the low 16 bits of each
//!    4-byte slot; memory-to-register transfers take the low halfword and
//!    register-to-memory transfers zero-extend the read halfword to 32 bits.
//!    Official \[5] §8.4.5.
//! 3. **Completion and timing.** [`execute`] completes the transfer immediately
//!    and raises [`crate::Interrupt::DmaEnd`] via [`CommonRegs::dma_done`]. A
//!    zero length transfers nothing and still completes. Hardware duration
//!    remains open (U-5259).
//!
//! ## Known unknowns
//!
//! U-5259 (internal DMA transfer duration and bus contention).
//!
//! References are those of the crate header.

use crate::arm_bus::Side;
use crate::chip::Chip;
use crate::common::CommonRegs;
use crate::dsp::SoundMemory;
use crate::geometry::WaveRamGeometry;

/// Bit 15 of `2888` (`DGATE`): clear destination with zeros instead of copying.
pub const DMA_CLEAR: u16 = 0x8000;
/// Bit 15 of `288C` (`DDIR`): copy from registers to wave RAM.
pub const DMA_TO_MEMORY: u16 = 0x8000;
/// Valid 4-byte-aligned register offset bits (`DRGA`).
const REGISTER_OFFSET_MASK: u32 = 0x7FFC;
/// Valid 4-byte-aligned transfer length bits (`DLG`).
const LENGTH_MASK: u16 = 0x7FFC;

/// Decoded parameters of an AICA internal DMA transfer (`2880..=288C`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DmaRequest {
    /// Raw 23-bit byte address in wave RAM (`DMEA`, 4-byte aligned).
    pub memory_address: u32,
    /// Starting byte offset in the 32 KiB register block (`DRGA`, 4-byte aligned).
    pub register_offset: u32,
    /// Transfer length in bytes (`DLG`, 4-byte aligned).
    pub length: u32,
    /// `true` transfers from registers to wave RAM (`DDIR = 1`); `false`
    /// transfers from wave RAM to registers (`DDIR = 0`).
    pub to_memory: bool,
    /// `true` writes zeros to the destination (`DGATE = 1`).
    pub clear: bool,
}

impl DmaRequest {
    /// Decodes the current DMA descriptor from the common registers.
    #[must_use]
    pub const fn from_common(common: &CommonRegs) -> Self {
        let [high, low, register, length] = common.dma;
        let memory_address = (((high >> 9) as u32) << 16) | ((low & 0xFFFC) as u32);
        Self {
            memory_address,
            register_offset: (register & 0x7FFC) as u32,
            length: (length & LENGTH_MASK) as u32,
            to_memory: length & DMA_TO_MEMORY != 0,
            clear: register & DMA_CLEAR != 0,
        }
    }

    /// First physical wave RAM byte offset reached under `geometry`.
    #[must_use]
    pub const fn start_address(self, geometry: WaveRamGeometry) -> u32 {
        geometry.wrap(self.memory_address)
    }

    /// Physical wave RAM byte offset at byte `step` under `geometry`.
    #[must_use]
    pub const fn address_at(self, step: u32, geometry: WaveRamGeometry) -> u32 {
        geometry.wrap(self.memory_address.wrapping_add(step))
    }

    /// Register block byte offset at byte `step`, wrapped to 32 KiB.
    #[must_use]
    pub const fn register_at(self, step: u32) -> u32 {
        self.register_offset.wrapping_add(step) & REGISTER_OFFSET_MASK
    }

    /// Whether the un-wrapped range `[memory_address, memory_address + length)`
    /// lies completely within the populated wave RAM of `geometry`.
    #[must_use]
    pub const fn reachable_without_wrap(self, geometry: WaveRamGeometry) -> bool {
        let limit = geometry.bytes();
        match self.memory_address.checked_add(self.length) {
            Some(end) => self.memory_address < limit && end <= limit,
            None => false,
        }
    }
}

/// Executes the internal DMA described by `chip.common.dma` immediately under
/// `geometry`, then signals completion via [`CommonRegs::dma_done`].
pub fn execute<M: SoundMemory + ?Sized>(
    chip: &mut Chip,
    geometry: WaveRamGeometry,
    memory: &mut M,
) {
    let request = DmaRequest::from_common(&chip.common);
    for step in (0..request.length).step_by(4) {
        let at = request.address_at(step, geometry);
        let offset = request.register_at(step);
        if request.to_memory {
            let value = if request.clear {
                0
            } else {
                chip.read(Side::Main, offset)
            };
            memory.store(at as usize, &u32::from(value).to_le_bytes());
        } else {
            let word = if request.clear {
                0
            } else {
                load_word_low16(memory.bytes(), at)
            };
            chip.write_with(Side::Main, offset, word, geometry, memory.bytes());
        }
    }
    chip.common.dma_done();
}

/// Reads the low 16 bits of a 4-byte-aligned word from wave RAM.
fn load_word_low16(memory: &[u8], at: u32) -> u16 {
    let at = at as usize;
    match memory.get(at..at + 2) {
        Some(&[low, high]) => u16::from_le_bytes([low, high]),
        _ => 0,
    }
}
