// SPDX-License-Identifier: MPL-2.0
//! The bus transaction queue (header section 5): a ring of 16,384 entries kept in one
//! [`MemBlock`], so that it belongs to the savestate without a new chunk. The head index and the
//! length live in the cartridge scalars.

use top_state::MemBlock;

/// Entries the queue holds (header section 5, note 1).
pub const CAPACITY: usize = 16_384;
/// Bytes of one stored entry.
pub(super) const ENTRY_LEN: usize = 24;
/// Bytes of the queue block.
pub(super) const BLOCK_LEN: usize = CAPACITY * ENTRY_LEN;
/// The mask of an ordinary transaction: every one of the 13 address bits matters.
pub(super) const FULL_MASK: u16 = 0x1fff;

/// A push into a full queue (header section 5, note 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overflow;

/// One queued transaction (header section 5, note 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// 13-bit address that triggers it.
    pub address: u16,
    /// Mask applied to the cycle address before the compare; only bits 0..12 matter.
    pub mask: u16,
    /// The byte a drive puts on the bus.
    pub value: u8,
    /// A release stops the drive instead.
    pub release: bool,
    /// Arm time, in exact units, at which the program produced it.
    pub stamp: i128,
}

impl Entry {
    fn encode(&self) -> [u8; ENTRY_LEN] {
        let mut raw = [0; ENTRY_LEN];
        raw[0..2].copy_from_slice(&self.address.to_le_bytes());
        raw[2..4].copy_from_slice(&self.mask.to_le_bytes());
        raw[4] = self.value;
        raw[5] = u8::from(self.release);
        raw[8..24].copy_from_slice(&self.stamp.to_le_bytes());
        raw
    }

    fn decode(raw: &[u8]) -> Self {
        let mut stamp = [0; 16];
        stamp.copy_from_slice(&raw[8..24]);
        Self {
            address: u16::from_le_bytes([raw[0], raw[1]]) & 0x1fff,
            mask: u16::from_le_bytes([raw[2], raw[3]]) & FULL_MASK,
            value: raw[4],
            release: raw[5] != 0,
            stamp: i128::from_le_bytes(stamp),
        }
    }
}

/// The ring and its two indices.
pub struct Queue {
    pub(super) block: MemBlock,
    pub(super) head: u32,
    pub(super) len: u32,
}

impl Queue {
    pub(super) fn new(block: MemBlock) -> Self {
        Self {
            block,
            head: 0,
            len: 0,
        }
    }

    /// Number of queued entries.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Whether the queue is empty.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn slot(&self, index: usize) -> usize {
        ((self.head as usize + index) % CAPACITY) * ENTRY_LEN
    }

    /// The entry `index` places behind the head.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<Entry> {
        (index < self.len()).then(|| {
            let at = self.slot(index);
            Entry::decode(&self.block.bytes()[at..at + ENTRY_LEN])
        })
    }

    /// The oldest entry.
    #[must_use]
    pub fn front(&self) -> Option<Entry> {
        self.get(0)
    }

    /// Queues a transaction. One whose address equals the address of the last entry replaces
    /// it (header section 5, note 2).
    ///
    /// # Errors
    /// [`Overflow`] when the queue is full.
    ///
    /// # Panics
    /// Never: the ring block holds `CAPACITY` entries.
    pub fn push(&mut self, entry: Entry) -> Result<(), Overflow> {
        let n = self.len();
        if n > 0
            && self
                .get(n - 1)
                .is_some_and(|last| last.address == entry.address)
        {
            let at = self.slot(n - 1);
            assert!(self.block.write(at, &entry.encode()));
            return Ok(());
        }
        if n == CAPACITY {
            return Err(Overflow);
        }
        let at = self.slot(n);
        assert!(self.block.write(at, &entry.encode()));
        self.len += 1;
        Ok(())
    }

    /// Overwrites the entry `index` places behind the head.
    pub(super) fn set(&mut self, index: usize, entry: Entry) {
        if index < self.len() {
            let at = self.slot(index);
            assert!(self.block.write(at, &entry.encode()));
        }
    }

    /// Removes the oldest entry.
    pub fn pop_front(&mut self) -> Option<Entry> {
        let entry = self.front()?;
        self.head = (self.head + 1) % CAPACITY as u32;
        self.len -= 1;
        Some(entry)
    }

    /// Empties the queue.
    pub fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }
}
