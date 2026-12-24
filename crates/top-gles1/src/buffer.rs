// SPDX-License-Identifier: MPL-2.0
//! Buffer objects (§2.9): names, contents, and reading arrays and indices from them.
//!
//! The bindings are client state ([`Client`]); the objects are here. Saving them is part of the
//! machine's savestate, which does not exist yet.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use crate::array::{Fault, Memory};
use crate::client::Client;
use crate::consts::{buffer, error};
use crate::limits::BUFFER_BYTES;
use crate::state::Context;

/// One buffer object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Buffer {
    /// `GL_BUFFER_USAGE`. A hint: nothing depends on it.
    pub usage: u32,
    pub data: Vec<u8>,
}

/// All buffer objects of a context.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Buffers {
    /// Names in use. A name that was generated but never bound has no object yet.
    names: BTreeMap<u32, Option<Buffer>>,
}

impl Buffers {
    /// The object called `name`.
    #[must_use]
    pub fn get(&self, name: u32) -> Option<&Buffer> {
        self.names.get(&name)?.as_ref()
    }

    /// `glGenBuffers`: fill `names` with unused names and mark them as used.
    pub fn generate(&mut self, names: &mut [u32]) {
        let mut next = 1;
        for name in names {
            while self.names.contains_key(&next) {
                next += 1;
            }
            self.names.insert(next, None);
            *name = next;
        }
    }

    /// `glIsBuffer`.
    #[must_use]
    pub fn is_buffer(&self, name: u32) -> bool {
        self.get(name).is_some()
    }

    /// `glDeleteBuffers`. Unknown names and zero are ignored. Every binding of a deleted object
    /// goes back to zero, those of the arrays included.
    pub fn delete(&mut self, client: &mut Client, names: &[u32]) {
        for name in names {
            if self.names.remove(name).is_none() {
                continue;
            }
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
        *binding = name;
        if name != 0 {
            self.names.entry(name).or_default().get_or_insert(Buffer {
                usage: buffer::STATIC_DRAW,
                data: Vec::new(),
            });
        }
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
        if usage != buffer::STATIC_DRAW && usage != buffer::DYNAMIC_DRAW {
            return Err(error::INVALID_ENUM);
        }
        let size = usize::try_from(size).map_err(|_| error::INVALID_VALUE)?;
        let held: usize = self.names.values().flatten().map(|b| b.data.len()).sum();
        let bound = self.bound(client, target)?;
        if held - bound.data.len() + size > BUFFER_BYTES {
            return Err(error::OUT_OF_MEMORY);
        }
        bound.usage = usage;
        bound.data.clear();
        if let Some(data) = data {
            bound.data.extend(data.iter().take(size));
        }
        bound.data.resize(size, 0);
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
        let outcome = self.bound(client, target).and_then(|bound| {
            let start = usize::try_from(offset).map_err(|_| error::INVALID_VALUE)?;
            let range = bound
                .data
                .get_mut(start..)
                .and_then(|d| d.get_mut(..data.len()));
            range.ok_or(error::INVALID_VALUE)?.copy_from_slice(data);
            Ok(())
        });
        if let Err(code) = outcome {
            context.record_error(code);
        }
    }

    /// The object bound to `target`. Without one the command is not legal (§2.9).
    fn bound(&mut self, client: &mut Client, target: u32) -> Result<&mut Buffer, u32> {
        let name = *binding(client, target).ok_or(error::INVALID_ENUM)?;
        let object = self.names.get_mut(&name).and_then(Option::as_mut);
        object.ok_or(error::INVALID_OPERATION)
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
    pub buffers: &'a Buffers,
    /// Called with buffer 0 only.
    pub guest: &'a mut M,
}

impl<M: Memory> Memory for WithBuffers<'_, M> {
    fn read(&mut self, buffer: u32, address: u32, out: &mut [u8]) -> Result<(), Fault> {
        if buffer == 0 {
            return self.guest.read(0, address, out);
        }
        let data = &self.buffers.get(buffer).ok_or(Fault)?.data;
        let rest = data.get(address as usize..).ok_or(Fault)?;
        out.copy_from_slice(rest.get(..out.len()).ok_or(Fault)?);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
