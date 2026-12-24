// SPDX-License-Identifier: MPL-2.0
//! Buffer objects (§2.9): names, contents, and reading arrays and indices from them.
//!
//! The bindings are client state ([`Client`]); the objects are here. Their contents are in the
//! memory of the driver ([`crate::heap`]).

use alloc::collections::btree_map::Entry as Place;

use top_state::StateError;

use crate::array::{Fault, Memory};
use crate::client::Client;
use crate::consts::{buffer, error};
use crate::heap::{Full, Heap, Kind, Record, Table};
use crate::names::{self, Entry, Names};
use crate::objects::Objects;
use crate::state::Context;

/// One buffer object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Buffer {
    /// `GL_BUFFER_USAGE`. A hint: nothing depends on it.
    pub usage: u32,
}

/// All buffer objects of a context.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Buffers {
    names: Names<Buffer>,
}

impl Buffers {
    /// The object called `name`.
    #[must_use]
    pub fn get(&self, name: u32) -> Option<&Buffer> {
        self.names.get(&name)?.object.as_ref()
    }

    /// `glIsBuffer`.
    #[must_use]
    pub fn is_buffer(&self, name: u32) -> bool {
        self.get(name).is_some()
    }

    /// Where the object called `name` is in the memory of the driver.
    pub(crate) fn slot(&self, name: u32) -> Option<usize> {
        let entry = self.names.get(&name)?;
        entry.object.as_ref().map(|_| entry.slot)
    }

    /// The objects that a table describes.
    pub(crate) fn load(table: Table) -> Result<Self, StateError> {
        let mut names = Names::new();
        for (slot, record) in table.records() {
            let object = match record.kind {
                Kind::BufferName => None,
                Kind::Buffer => Some(Buffer {
                    usage: record.info[0],
                }),
                _ => continue,
            };
            let good = match &object {
                Some(buffer) => {
                    is_usage(buffer.usage)
                        && record == buffer_record(record.name, record.at, record.len, buffer.usage)
                }
                None => record == name_record(record.name),
            };
            if !good
                || record.name == 0
                || names.insert(record.name, Entry { slot, object }).is_some()
            {
                return Err(StateError::InvalidScalar);
            }
        }
        Ok(Self { names })
    }
}

fn is_usage(usage: u32) -> bool {
    usage == buffer::STATIC_DRAW || usage == buffer::DYNAMIC_DRAW
}

fn name_record(name: u32) -> Record {
    Record {
        kind: Kind::BufferName,
        name,
        ..Record::default()
    }
}

fn buffer_record(name: u32, at: u32, len: u32, usage: u32) -> Record {
    Record {
        kind: Kind::Buffer,
        level: 0,
        name,
        at,
        len,
        info: [usage, 0, 0, 0, 0, 0, 0, 0],
    }
}

/// The commands that change buffer objects ([`Objects::edit_buffers`]).
pub struct Commands<'a> {
    pub(crate) heap: &'a mut Heap,
    pub(crate) buffers: &'a mut Buffers,
}

impl Commands<'_> {
    /// `glGenBuffers`: fill `names` with unused names and mark them as used.
    pub fn generate(&mut self, context: &mut Context, names: &mut [u32]) {
        let known = &mut self.buffers.names;
        if names::generate(self.heap, known, Kind::BufferName, names) == Err(Full) {
            context.record_error(error::OUT_OF_MEMORY);
        }
    }

    /// `glDeleteBuffers`. Unknown names and zero are ignored. Every binding of a deleted object
    /// goes back to zero, those of the arrays included.
    pub fn delete(&mut self, client: &mut Client, names: &[u32]) {
        for name in names {
            let Some(entry) = self.buffers.names.remove(name) else {
                continue;
            };
            self.heap.free(entry.slot);
            let arrays = [
                &mut client.vertex,
                &mut client.normal,
                &mut client.color,
                &mut client.point_size,
            ];
            let bindings = arrays
                .into_iter()
                .chain(&mut client.tex_coord)
                .map(|array| &mut array.buffer)
                .chain([&mut client.array_buffer, &mut client.element_array_buffer]);
            for binding in bindings {
                if binding == name {
                    *binding = 0;
                }
            }
        }
    }

    /// `glBindBuffer`. Binding an unused name creates its object.
    pub fn bind(&mut self, context: &mut Context, client: &mut Client, target: u32, name: u32) {
        let Some(binding) = binding(client, target) else {
            return context.record_error(error::INVALID_ENUM);
        };
        if name != 0 && self.create(name) == Err(Full) {
            return context.record_error(error::OUT_OF_MEMORY);
        }
        *binding = name;
    }

    /// Make sure that `name` has an object.
    fn create(&mut self, name: u32) -> Result<(), Full> {
        let usage = buffer::STATIC_DRAW;
        let entry = match self.buffers.names.entry(name) {
            Place::Occupied(place) => place.into_mut(),
            Place::Vacant(place) => place.insert(Entry {
                slot: self.heap.insert(name_record(name))?,
                object: None,
            }),
        };
        if entry.object.is_none() {
            let record = buffer_record(name, 0, 0, usage);
            self.heap.edit(entry.slot, |held| *held = record);
            entry.object = Some(Buffer { usage });
        }
        Ok(())
    }

    /// `glBufferData`. `data` gives the contents, `None` for a null pointer.
    pub fn data(
        &mut self,
        context: &mut Context,
        client: &mut Client,
        target: u32,
        size: i32,
        data: Option<&[u8]>,
        usage: u32,
    ) {
        if let Err(code) = self.set_data(client, target, size, data, usage) {
            context.record_error(code);
        }
    }

    fn set_data(
        &mut self,
        client: &mut Client,
        target: u32,
        size: i32,
        data: Option<&[u8]>,
        usage: u32,
    ) -> Result<(), u32> {
        if !is_usage(usage) {
            return Err(error::INVALID_ENUM);
        }
        let size = u32::try_from(size).map_err(|_| error::INVALID_VALUE)?;
        let (name, slot) = self.bound(client, target)?;
        let record = buffer_record(name, 0, size, usage);
        let slots = self
            .heap
            .replace(&[slot], &[record])
            .map_err(|Full| error::OUT_OF_MEMORY)?;
        let slot = slots.first().copied().unwrap_or(slot);
        let data = data.unwrap_or(&[]);
        self.heap
            .store(slot, 0, &data[..data.len().min(size as usize)]);
        let object = Some(Buffer { usage });
        self.buffers.names.insert(name, Entry { slot, object });
        Ok(())
    }

    /// `glBufferSubData`: replace the bytes from `offset` by `data`. A negative size is an error
    /// the caller reports, because it has no slice for it.
    pub fn sub_data(
        &mut self,
        context: &mut Context,
        client: &mut Client,
        target: u32,
        offset: i32,
        data: &[u8],
    ) {
        let outcome = self.bound(client, target).and_then(|(_, slot)| {
            let start = usize::try_from(offset).map_err(|_| error::INVALID_VALUE)?;
            let len = self.heap.record(slot).len as usize;
            if len.checked_sub(start).is_none_or(|room| data.len() > room) {
                return Err(error::INVALID_VALUE);
            }
            self.heap.store(slot, start, data);
            Ok(())
        });
        if let Err(code) = outcome {
            context.record_error(code);
        }
    }

    /// Name and slot of the object bound to `target`. Without one the command is not legal
    /// (§2.9).
    fn bound(&self, client: &mut Client, target: u32) -> Result<(u32, usize), u32> {
        let name = *binding(client, target).ok_or(error::INVALID_ENUM)?;
        let slot = self.buffers.slot(name).ok_or(error::INVALID_OPERATION)?;
        Ok((name, slot))
    }
}

fn binding(client: &mut Client, target: u32) -> Option<&mut u32> {
    match target {
        buffer::ARRAY_BUFFER => Some(&mut client.array_buffer),
        buffer::ELEMENT_ARRAY_BUFFER => Some(&mut client.element_array_buffer),
        _ => None,
    }
}

/// Guest memory together with the buffer objects, as the arrays read them.
pub struct WithBuffers<'a, M> {
    pub objects: &'a Objects,
    /// Called with buffer 0 only.
    pub guest: &'a mut M,
}

impl<M: Memory> Memory for WithBuffers<'_, M> {
    fn read(&mut self, buffer: u32, address: u32, out: &mut [u8]) -> Result<(), Fault> {
        if buffer == 0 {
            return self.guest.read(0, address, out);
        }
        let data = self.objects.buffer_data(buffer).ok_or(Fault)?;
        let rest = data.get(address as usize..).ok_or(Fault)?;
        out.copy_from_slice(rest.get(..out.len()).ok_or(Fault)?);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
