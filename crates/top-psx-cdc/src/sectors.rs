// SPDX-License-Identifier: MPL-2.0
//! The sector memory of the controller: 32 KiB, used here in fixed slots
//! (crate note 17).

use top_disc::mode2::SECTOR_BYTES;
use top_state::{MemBlock, MemClass, MemId};

/// Bytes of the memory.
pub const SECTOR_MEMORY_LEN: usize = 0x8000;
const SLOT: usize = 0x1000;

/// Raw sectors on their way from the disc to the host.
pub(crate) const PIPE: usize = 0;
/// Slots of [`PIPE`].
pub(crate) const PIPE_LEN: usize = 2;
/// The two slots the host reads from in turn.
const DATA: usize = 2;
/// The two slots of the disc audio that is playing.
const AUDIO: usize = 4;

/// The sector memory.
pub struct SectorMemory(MemBlock);

impl SectorMemory {
    /// A memory of zeros. `id` names it in the saved state.
    #[must_use]
    pub fn new(id: MemId) -> Self {
        Self(MemBlock::new(id, MemClass::Volatile, SECTOR_MEMORY_LEN))
    }

    /// The contents as the state codec sees them.
    #[must_use]
    pub const fn block(&self) -> &MemBlock {
        &self.0
    }

    #[must_use]
    pub const fn block_mut(&mut self) -> &mut MemBlock {
        &mut self.0
    }

    fn put(&mut self, slot: usize, bytes: &[u8]) {
        assert!(self.0.write(slot * SLOT, bytes), "a slot holds any sector");
    }

    pub(crate) fn put_raw(&mut self, slot: usize, raw: &[u8; SECTOR_BYTES]) {
        self.put(PIPE + slot % PIPE_LEN, raw);
    }

    pub(crate) fn peek_raw(&self, slot: usize) -> Option<&[u8; SECTOR_BYTES]> {
        let start = (PIPE + slot % PIPE_LEN) * SLOT;
        self.0
            .bytes()
            .get(start..start + SECTOR_BYTES)?
            .try_into()
            .ok()
    }

    pub(crate) fn raw(&self, slot: usize) -> [u8; SECTOR_BYTES] {
        let start = (PIPE + slot % PIPE_LEN) * SLOT;
        let mut raw = [0; SECTOR_BYTES];
        raw.copy_from_slice(&self.0.bytes()[start..start + SECTOR_BYTES]);
        raw
    }

    pub(crate) fn put_data(&mut self, slot: u8, bytes: &[u8]) {
        self.put(DATA + usize::from(slot & 1), bytes);
    }

    pub(crate) fn data(&self, slot: u8, at: u16) -> u8 {
        self.0.bytes()[(DATA + usize::from(slot & 1)) * SLOT + usize::from(at) % SLOT]
    }

    /// Stores part of the sound that plays next.
    pub(crate) fn put_sound(&mut self, at: usize, bytes: &[u8]) {
        assert!(at + bytes.len() <= 2 * SLOT, "two slots hold any sector");
        let fits = self.0.write(AUDIO * SLOT + at, bytes);
        debug_assert!(fits);
    }

    /// One sample of the playing sector.
    pub(crate) fn sample(&self, index: usize) -> i16 {
        let at = AUDIO * SLOT + index * 2;
        i16::from_le_bytes([self.0.bytes()[at], self.0.bytes()[at + 1]])
    }

    /// One stereo pair of the playing sector.
    pub(crate) fn pair(&self, index: usize) -> [i16; 2] {
        [self.sample(index * 2), self.sample(index * 2 + 1)]
    }
}
