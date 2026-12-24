// SPDX-License-Identifier: MPL-2.0
//! The memory of the graphics driver: one arena of fixed size for textures, buffer objects and
//! the surface (ADR-0062, section "One arena for the driver's memory").
//!
//! It has two blocks in a saved state (ADR-0071 §2.1): the memory, as long as the machine's
//! configuration says, and a small one with a table of [`SLOTS`] records that divide it up.
//! Everything the allocator knows is in the table, and each request reads it again, so equal
//! contents always give equal places. Both start at zero under every power-on profile. The
//! rules:
//!
//! 1. A record has a kind, the name of its object, a place and a length. A slot that is not in
//!    use is all zeros. A new record takes the lowest slot that is free.
//! 2. An allocation begins at a multiple of [`UNIT`] bytes and takes the lowest gap it fits in
//!    (first fit). One of zero bytes is at place 0 and takes nothing.
//! 3. What an allocation replaces counts as free, but it stays as it is when there is no
//!    room for the new one.
//! 4. Memory is set to zero before the call that releases it returns.
//!
//! There is no list of the free memory: the gaps between the records are that list, so the two
//! cannot disagree. [`Table::check`] refuses a table that breaks one of the rules. The memory
//! needs no check: whatever its bytes are, they are texels, pixels or data.
//!
//! How the console's driver divided its memory is not documented (U-5433).

use alloc::vec::Vec;

use top_state::{MemBlock, MemClass, MemId, StateError};

/// Records of the table. The console's limit is not documented (U-5433).
pub const SLOTS: usize = 16384;
/// Bytes of a record.
pub const RECORD: usize = 48;
/// Bytes of the table.
pub const TABLE: usize = SLOTS * RECORD;
/// The alignment of an allocation in bytes.
pub const UNIT: u32 = 32;

/// What a record stands for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Free,
    /// A texture name without an object.
    TextureName,
    /// A texture object; the parameters are in the record.
    Texture,
    /// One level of the texture of this name.
    Image,
    /// A buffer name without an object.
    BufferName,
    Buffer,
    Surface,
}

impl Kind {
    const ALL: [Self; 7] = [
        Self::Free,
        Self::TextureName,
        Self::Texture,
        Self::Image,
        Self::BufferName,
        Self::Buffer,
        Self::Surface,
    ];
}

/// One entry of the table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Record {
    pub kind: Kind,
    /// The level of an image, 0 for the other kinds.
    pub level: u16,
    pub name: u32,
    /// Place in the memory after the table.
    pub at: u32,
    pub len: u32,
    /// What the owner of the kind keeps with it.
    pub info: [u32; 8],
}

impl Record {
    fn encode(&self) -> [u8; RECORD] {
        let kind = Kind::ALL.iter().position(|kind| *kind == self.kind);
        let kind = u32::try_from(kind.unwrap_or(0)).unwrap_or(0);
        let head = [
            kind + (u32::from(self.level) << 16),
            self.name,
            self.at,
            self.len,
        ];
        let mut bytes = [0; RECORD];
        let words = head.iter().chain(&self.info);
        for (slot, word) in bytes.chunks_exact_mut(4).zip(words) {
            slot.copy_from_slice(&word.to_le_bytes());
        }
        bytes
    }

    /// `None` for a kind that does not exist.
    fn decode(bytes: &[u8]) -> Option<Self> {
        let mut words = [0; RECORD / 4];
        for (word, bytes) in words.iter_mut().zip(bytes.chunks_exact(4)) {
            *word = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        }
        let [head, name, at, len, info @ ..] = words;
        Some(Self {
            kind: *Kind::ALL.get((head & 0xFFFF) as usize)?,
            level: (head >> 16) as u16,
            name,
            at,
            len,
            info,
        })
    }

    /// Where the allocation ends, its fill included.
    fn end(&self) -> u64 {
        (u64::from(self.at) + u64::from(self.len)).next_multiple_of(UNIT.into())
    }
}

/// The bytes of a table, in the machine or in a saved state.
#[derive(Clone, Copy)]
pub struct Table<'a>(&'a [u8]);

/// The part of a table that ends with its last record in use, or a little after it. The rest is
/// zero, and comparing it is far quicker than decoding it.
fn in_use(table: &[u8]) -> &[u8] {
    const PART: usize = 64 * RECORD;
    let parts = table.rchunks_exact(PART);
    let empty = parts.take_while(|part| **part == [0; PART]).count();
    &table[..table.len() - empty * PART]
}

impl<'a> Table<'a> {
    /// `None` when `bytes` has another length than a table.
    #[must_use]
    pub fn new(bytes: &'a [u8]) -> Option<Self> {
        (bytes.len() == TABLE).then_some(Self(bytes))
    }

    /// The records in use, with their slots, in the order of the slots.
    pub fn records(self) -> impl Iterator<Item = (usize, Record)> + 'a {
        let records = in_use(self.0).chunks_exact(RECORD).enumerate();
        records.filter_map(|(slot, bytes)| {
            let record = Record::decode(bytes)?;
            (record.kind != Kind::Free).then_some((slot, record))
        })
    }

    /// The first record of a kind.
    #[must_use]
    pub fn find(self, kind: Kind) -> Option<(usize, Record)> {
        self.records().find(|(_, record)| record.kind == kind)
    }

    /// Check the rules of the arena for a memory of `capacity` bytes, those of its kinds
    /// excluded.
    ///
    /// # Errors
    /// `InvalidScalar` when a record breaks a rule.
    pub fn check(self, capacity: usize) -> Result<(), StateError> {
        let require = |good: bool| good.then_some(()).ok_or(StateError::InvalidScalar);
        let mut taken = Vec::new();
        for bytes in in_use(self.0).chunks_exact(RECORD) {
            let record = Record::decode(bytes).ok_or(StateError::InvalidScalar)?;
            if record.kind == Kind::Free {
                require(record == Record::default())?;
            } else if record.len == 0 {
                require(record.at == 0)?;
            } else {
                require(record.at % UNIT == 0)?;
                require(u64::from(record.at) + u64::from(record.len) <= capacity as u64)?;
                taken.push((u64::from(record.at), record.end()));
            }
        }
        taken.sort_unstable();
        require(taken.windows(2).all(|pair| pair[0].1 <= pair[1].0))
    }
}

/// There is no room, or no free record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Full;

/// The arena of a machine.
pub struct Heap {
    memory: MemBlock,
    table: MemBlock,
}

impl Heap {
    /// An empty arena that divides up `capacity` bytes. Its blocks are at `path`, the memory
    /// with key 1 and the table with key 2.
    #[must_use]
    pub fn new(path: [u8; 4], capacity: usize) -> Self {
        let block = |key, len| MemBlock::new(MemId { path, key }, MemClass::Volatile, len);
        Self {
            memory: block(1, capacity),
            table: block(2, TABLE),
        }
    }

    /// The blocks of a saved state, in their order.
    #[must_use]
    pub const fn blocks(&self) -> [&MemBlock; 2] {
        [&self.memory, &self.table]
    }

    /// The same blocks, to load a saved state. What was derived from them has to be made again
    /// ([`crate::objects::Objects::reload`]).
    pub const fn blocks_mut(&mut self) -> [&mut MemBlock; 2] {
        [&mut self.memory, &mut self.table]
    }

    /// The table as it is now.
    #[must_use]
    pub fn table(&self) -> Table<'_> {
        Table(self.table.bytes())
    }

    /// The memory of a record; empty when it reaches outside.
    #[must_use]
    pub fn data(&self, record: &Record) -> &[u8] {
        let rest = self.memory.bytes().get(record.at as usize..);
        rest.and_then(|rest| rest.get(..record.len as usize))
            .unwrap_or(&[])
    }

    /// The record in a slot.
    #[must_use]
    pub fn record(&self, slot: usize) -> Record {
        let bytes = self.table.bytes().get(slot * RECORD..(slot + 1) * RECORD);
        bytes.and_then(Record::decode).unwrap_or_default()
    }

    fn set_record(&mut self, slot: usize, record: &Record) {
        let inside = self.table.write(slot * RECORD, &record.encode());
        debug_assert!(inside, "a record outside the table");
    }

    /// Change a record. Its place and its length have to stay.
    pub(crate) fn edit(&mut self, slot: usize, change: impl FnOnce(&mut Record)) {
        let mut record = self.record(slot);
        change(&mut record);
        self.set_record(slot, &record);
    }

    /// Write into the memory of a record, from its byte `offset` on.
    pub fn store(&mut self, slot: usize, offset: usize, bytes: &[u8]) {
        let record = self.record(slot);
        debug_assert!(offset + bytes.len() <= record.len as usize);
        let inside = self.memory.write(record.at as usize + offset, bytes);
        debug_assert!(inside, "a write outside the arena");
    }

    /// Release a record and its memory.
    pub fn free(&mut self, slot: usize) {
        let record = self.record(slot);
        let (at, len) = (record.at as usize, record.len as usize);
        let inside = self.memory.fill(at, len, 0);
        debug_assert!(inside, "a record outside the arena");
        self.set_record(slot, &Record::default());
    }

    /// Put `new` in the place of the records in the slots `old`, their places to be chosen
    /// here, and return the slots. The new memory is zero.
    ///
    /// # Errors
    /// [`Full`] when there is no room for all of them; then nothing has changed.
    pub fn replace(&mut self, old: &[usize], new: &[Record]) -> Result<Vec<usize>, Full> {
        let mut slots = Vec::with_capacity(new.len());
        let mut taken = Vec::new();
        let used = in_use(self.table.bytes());
        for (slot, bytes) in used.chunks_exact(RECORD).enumerate() {
            let record = Record::decode(bytes).unwrap_or_default();
            if record.kind == Kind::Free || old.contains(&slot) {
                if slots.len() < new.len() {
                    slots.push(slot);
                }
            } else if record.len > 0 {
                taken.push((u64::from(record.at), record.end()));
            }
        }
        let after = used.len() / RECORD..SLOTS;
        slots.extend(after.take(new.len() - slots.len()));
        if slots.len() < new.len() {
            return Err(Full);
        }
        taken.sort_unstable();
        let mut placed = Vec::with_capacity(new.len());
        for record in new {
            let mut record = Record { at: 0, ..*record };
            if record.len > 0 {
                let mut index = 0;
                for &(start, end) in &taken {
                    if u64::from(record.at) + u64::from(record.len) <= start {
                        break;
                    }
                    record.at = u32::try_from(end).map_err(|_| Full)?;
                    index += 1;
                }
                let end = u64::from(record.at) + u64::from(record.len);
                if end > self.memory.len() as u64 {
                    return Err(Full);
                }
                taken.insert(index, (record.at.into(), record.end()));
            }
            placed.push(record);
        }
        for &slot in old {
            self.free(slot);
        }
        for (&slot, record) in slots.iter().zip(&placed) {
            self.set_record(slot, record);
        }
        Ok(slots)
    }

    /// One new record.
    ///
    /// # Errors
    /// [`Full`], as for [`Heap::replace`].
    pub fn insert(&mut self, record: Record) -> Result<usize, Full> {
        let slots = self.replace(&[], &[record])?;
        slots.first().copied().ok_or(Full)
    }
}

#[cfg(test)]
mod tests;
