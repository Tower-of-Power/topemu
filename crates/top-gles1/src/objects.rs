// SPDX-License-Identifier: MPL-2.0
//! The texture and buffer objects of a context together with the memory they are in.
//!
//! The memory ([`Heap`]) is the state. [`Textures`] and [`Buffers`] hold the same once more in
//! the form that drawing reads: names in order and texels decoded. Every command changes both,
//! and [`Objects::reload`] makes the second from the first after a saved state was loaded.

use alloc::vec::Vec;

use top_state::{MemBlock, StateError};

use crate::buffer::{self, Buffers};
use crate::framebuffer::Framebuffer;
use crate::heap::{Heap, Kind, Table};
use crate::texture::{self, Textures};

/// What a context has in the memory of the graphics driver.
pub struct Objects {
    pub(crate) heap: Heap,
    textures: Textures,
    buffers: Buffers,
}

impl Objects {
    /// No objects but the texture called zero, in an empty memory of `capacity` bytes. `path` is
    /// that of the blocks ([`Heap::new`]).
    #[must_use]
    pub fn new(path: [u8; 4], capacity: usize) -> Self {
        let mut heap = Heap::new(path, capacity);
        let textures = Textures::new(&mut heap);
        Self {
            heap,
            textures,
            buffers: Buffers::default(),
        }
    }

    #[must_use]
    pub const fn textures(&self) -> &Textures {
        &self.textures
    }

    /// The commands that change textures.
    pub const fn edit_textures(&mut self) -> texture::Commands<'_> {
        texture::Commands {
            heap: &mut self.heap,
            textures: &mut self.textures,
        }
    }

    #[must_use]
    pub const fn buffers(&self) -> &Buffers {
        &self.buffers
    }

    /// The commands that change buffer objects.
    pub const fn edit_buffers(&mut self) -> buffer::Commands<'_> {
        buffer::Commands {
            heap: &mut self.heap,
            buffers: &mut self.buffers,
        }
    }

    /// The contents of the buffer object called `name`.
    #[must_use]
    pub fn buffer_data(&self, name: u32) -> Option<&[u8]> {
        let slot = self.buffers.slot(name)?;
        let record = self.heap.record(slot);
        Some(self.heap.data(&record))
    }

    /// Release everything that belongs to the context. The surface stays.
    pub fn clear(&mut self) {
        let records = self.heap.table().records();
        let owned = records.filter(|(_, record)| record.kind != Kind::Surface);
        let slots: Vec<usize> = owned.map(|(slot, _)| slot).collect();
        for slot in slots {
            self.heap.free(slot);
        }
        self.textures = Textures::new(&mut self.heap);
        self.buffers = Buffers::default();
    }

    /// The memory and its table, for a saved state. The surface is in them as
    /// [`Framebuffer::settle`] left it.
    #[must_use]
    pub const fn blocks(&self) -> [&MemBlock; 2] {
        self.heap.blocks()
    }

    /// The same blocks, to load a saved state whose table [`Objects::check`] accepts;
    /// [`Objects::reload`] has to follow.
    pub const fn blocks_mut(&mut self) -> [&mut MemBlock; 2] {
        self.heap.blocks_mut()
    }

    /// Whether the bytes of a table are those of objects that commands can make in a memory of
    /// `capacity` bytes. The memory itself needs no check.
    ///
    /// # Errors
    /// `InvalidScalar` when they are not, `Layout` when there are too few or too many.
    pub fn check(table: &[u8], capacity: usize) -> Result<(), StateError> {
        let table = Table::new(table).ok_or(StateError::Layout)?;
        table.check(capacity)?;
        Framebuffer::check(table)?;
        Textures::load(table)?;
        Buffers::load(table)?;
        Ok(())
    }

    /// Make the decoded objects again from the memory.
    ///
    /// # Errors
    /// `InvalidScalar` when the table is not a good one; the objects stay as they were.
    pub fn reload(&mut self) -> Result<(), StateError> {
        let table = self.heap.table();
        let mut textures = Textures::load(table)?;
        self.buffers = Buffers::load(table)?;
        textures.decode(&self.heap);
        self.textures = textures;
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests;
