// SPDX-License-Identifier: MPL-2.0
//! Vertex arrays: the pointer commands, the checks of the two draw commands, and reading one
//! vertex (§2.8).
//!
//! Array data lives in the guest, so it is read through [`Memory`]. Values are little-endian,
//! the byte order of the console.

use crate::client::{Array, Client};
use crate::consts::{TEXTURE0, client_state, data_type, error, primitive};
use crate::limits::TEXTURE_UNITS;
use crate::parameter::fixed;
use crate::real::{from_int, ratio};
use crate::state::{Context, F, F_ONE, F_ZERO};

/// A read outside the memory or the buffer object it names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fault;

/// Where array and index data comes from.
pub trait Memory {
    /// Fill `out` from `address`: a guest address when `buffer` is 0, otherwise an offset into
    /// that buffer object ([`crate::buffer::WithBuffers`] serves both).
    ///
    /// # Errors
    ///
    /// [`Fault`] when any byte of the range does not exist.
    fn read(&mut self, buffer: u32, address: u32, out: &mut [u8]) -> Result<(), Fault>;
}

/// The attributes of one vertex, before any transformation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vertex {
    pub position: [F; 4],
    pub normal: [F; 3],
    pub color: [F; 4],
    pub tex_coord: [[F; 4]; TEXTURE_UNITS],
    pub point_size: F,
}

/// Which elements a draw takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Elements {
    /// Consecutive elements from this one.
    From(u32),
    /// Elements named by an index list: its address and the width of an index.
    Listed { indices: u32, wide: bool },
}

/// A draw command that passed its checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Draw {
    /// One of [`crate::consts::primitive`].
    pub mode: u32,
    pub count: u32,
    pub elements: Elements,
}

impl Draw {
    /// The array element that vertex `n` of this draw takes.
    ///
    /// # Errors
    ///
    /// [`Fault`] when the index cannot be read.
    pub fn element(&self, n: u32, client: &Client, memory: &mut impl Memory) -> Result<u32, Fault> {
        match self.elements {
            Elements::From(first) => Ok(first.wrapping_add(n)),
            Elements::Listed { indices, wide } => {
                let width = if wide { 2 } else { 1 };
                let mut index = [0; 2];
                let address = indices.wrapping_add(n.wrapping_mul(width));
                let buffer = client.element_array_buffer;
                memory.read(buffer, address, &mut index[..width as usize])?;
                Ok(u16::from_le_bytes(index).into())
            }
        }
    }
}

/// Bytes of one component; 0 for a type no array takes.
const fn component_size(kind: u32) -> u32 {
    match kind {
        data_type::BYTE | data_type::UNSIGNED_BYTE => 1,
        data_type::SHORT => 2,
        data_type::FIXED | data_type::FLOAT => 4,
        _ => 0,
    }
}

/// One component from its bytes. `unit` asks for the conversion of table 2.7, which maps the
/// integer types to a range of 1; without it they keep their value.
fn component(kind: u32, bytes: &[u8], unit: bool) -> F {
    let word = |i: usize| bytes.get(i).copied().unwrap_or(0);
    let word32 = [word(0), word(1), word(2), word(3)];
    let short = i32::from(i16::from_le_bytes([word(0), word(1)]));
    let byte = i32::from(i8::from_le_bytes([word(0)]));
    match (kind, unit) {
        (data_type::UNSIGNED_BYTE, true) => ratio(word(0).into(), 255),
        (data_type::UNSIGNED_BYTE, false) => from_int(word(0).into()),
        (data_type::BYTE, true) => ratio(2 * byte + 1, 255),
        (data_type::BYTE, false) => from_int(byte),
        (data_type::SHORT, true) => ratio(2 * short + 1, 0xFFFF),
        (data_type::SHORT, false) => from_int(short),
        (data_type::FIXED, _) => fixed(i32::from_le_bytes(word32)),
        _ => F::from_le_bytes(word32),
    }
}

impl Array {
    /// Element `index`. Components the array does not have come from `rest`.
    fn element<const N: usize>(
        &self,
        index: u32,
        unit: bool,
        rest: [F; N],
        memory: &mut impl Memory,
    ) -> Result<[F; N], Fault> {
        let width = component_size(self.data_type);
        let length = width * u32::from(self.size);
        let stride = if self.stride == 0 {
            length
        } else {
            self.stride
        };
        let address = self.pointer.wrapping_add(index.wrapping_mul(stride));
        let mut bytes = [0; 16];
        let bytes = &mut bytes[..length as usize];
        memory.read(self.buffer, address, bytes)?;
        let mut value = rest;
        for (out, bytes) in value.iter_mut().zip(bytes.chunks(width as usize)) {
            *out = component(self.data_type, bytes, unit);
        }
        Ok(value)
    }
}

impl Context {
    /// Set `array` after the checks all pointer commands share. `sizes` and `kinds` are the row
    /// of table 2.4.
    #[allow(
        clippy::too_many_arguments,
        reason = "the four arguments of the command and its row of the table"
    )]
    fn set_pointer(
        &mut self,
        array: &mut Array,
        buffer: u32,
        (sizes, kinds): (core::ops::RangeInclusive<i32>, &[u32]),
        size: i32,
        kind: u32,
        stride: i32,
        pointer: u32,
    ) {
        if !kinds.contains(&kind) {
            return self.record_error(error::INVALID_ENUM);
        }
        match (
            sizes.contains(&size),
            u8::try_from(size),
            u32::try_from(stride),
        ) {
            (true, Ok(size), Ok(stride)) => {
                *array = Array {
                    enabled: array.enabled,
                    size,
                    data_type: kind,
                    stride,
                    pointer,
                    buffer,
                }
            }
            _ => self.record_error(error::INVALID_VALUE),
        }
    }

    /// The texture unit that `glClientActiveTexture` chose.
    fn client_unit(&self) -> usize {
        // The setter admits only existing units.
        (self.misc.client_active_texture - TEXTURE0) as usize
    }

    /// `glVertexPointer`.
    pub fn vertex_pointer(&mut self, c: &mut Client, size: i32, kind: u32, stride: i32, at: u32) {
        self.set_pointer(
            &mut c.vertex,
            c.array_buffer,
            (2..=4, &SIGNED),
            size,
            kind,
            stride,
            at,
        );
    }

    /// `glNormalPointer`.
    pub fn normal_pointer(&mut self, c: &mut Client, kind: u32, stride: i32, at: u32) {
        self.set_pointer(
            &mut c.normal,
            c.array_buffer,
            (3..=3, &SIGNED),
            3,
            kind,
            stride,
            at,
        );
    }

    /// `glColorPointer`.
    pub fn color_pointer(&mut self, c: &mut Client, size: i32, kind: u32, stride: i32, at: u32) {
        self.set_pointer(
            &mut c.color,
            c.array_buffer,
            (4..=4, &COLOR),
            size,
            kind,
            stride,
            at,
        );
    }

    /// `glPointSizePointerOES`.
    pub fn point_size_pointer(&mut self, c: &mut Client, kind: u32, stride: i32, at: u32) {
        let row = (1..=1, &COLOR[1..]);
        self.set_pointer(&mut c.point_size, c.array_buffer, row, 1, kind, stride, at);
    }

    /// `glTexCoordPointer`, for the client's active unit.
    pub fn tex_coord_pointer(
        &mut self,
        c: &mut Client,
        size: i32,
        kind: u32,
        stride: i32,
        at: u32,
    ) {
        let array = &mut c.tex_coord[self.client_unit()];
        self.set_pointer(
            array,
            c.array_buffer,
            (2..=4, &SIGNED),
            size,
            kind,
            stride,
            at,
        );
    }

    /// `glEnableClientState` and `glDisableClientState`.
    pub fn set_client_state(&mut self, client: &mut Client, array: u32, on: bool) {
        let array = match array {
            client_state::VERTEX_ARRAY => &mut client.vertex,
            client_state::NORMAL_ARRAY => &mut client.normal,
            client_state::COLOR_ARRAY => &mut client.color,
            client_state::POINT_SIZE_ARRAY_OES => &mut client.point_size,
            client_state::TEXTURE_COORD_ARRAY => &mut client.tex_coord[self.client_unit()],
            _ => return self.record_error(error::INVALID_ENUM),
        };
        array.enabled = on;
    }

    /// The checks of `glDrawArrays`. `None` means that the error is recorded and nothing is
    /// drawn.
    pub fn draw_arrays(&mut self, mode: u32, first: i32, count: i32) -> Option<Draw> {
        let first = u32::try_from(first).map(Elements::From);
        self.check_draw(mode, count, first.map_err(|_| error::INVALID_VALUE))
    }

    /// The checks of `glDrawElements`; `indices` is an address, or an offset when an element
    /// buffer is bound.
    pub fn draw_elements(
        &mut self,
        mode: u32,
        count: i32,
        kind: u32,
        indices: u32,
    ) -> Option<Draw> {
        let wide = match kind {
            data_type::UNSIGNED_BYTE => Ok(false),
            data_type::UNSIGNED_SHORT => Ok(true),
            _ => Err(error::INVALID_ENUM),
        };
        self.check_draw(
            mode,
            count,
            wide.map(|wide| Elements::Listed { indices, wide }),
        )
    }

    fn check_draw(
        &mut self,
        mode: u32,
        count: i32,
        elements: Result<Elements, u32>,
    ) -> Option<Draw> {
        let checked = if mode > primitive::TRIANGLE_FAN {
            Err(error::INVALID_ENUM)
        } else {
            u32::try_from(count).map_err(|_| error::INVALID_VALUE)
        };
        match (checked, elements) {
            (Ok(count), Ok(elements)) => Some(Draw {
                mode,
                count,
                elements,
            }),
            (Err(code), _) | (_, Err(code)) => {
                self.record_error(code);
                None
            }
        }
    }

    /// Read array element `index` of every enabled array. Attributes without one keep their
    /// current value. The caller must not draw when the vertex array itself is disabled; the
    /// position is then the origin.
    ///
    /// # Errors
    ///
    /// [`Fault`] when an enabled array reaches outside its memory.
    pub fn vertex(
        &self,
        client: &Client,
        index: u32,
        memory: &mut impl Memory,
    ) -> Result<Vertex, Fault> {
        /// What a missing coordinate is.
        const REST: [F; 4] = [F_ZERO, F_ZERO, F_ZERO, F_ONE];
        let mut vertex = Vertex {
            position: REST,
            normal: self.current.normal,
            color: self.current.color,
            tex_coord: self.current.tex_coord,
            point_size: self.raster.point_size,
        };
        if client.vertex.enabled {
            vertex.position = client.vertex.element(index, false, REST, memory)?;
        }
        if client.normal.enabled {
            vertex.normal = client.normal.element(index, true, vertex.normal, memory)?;
        }
        if client.color.enabled {
            vertex.color = client.color.element(index, true, vertex.color, memory)?;
        }
        for (coord, array) in vertex.tex_coord.iter_mut().zip(&client.tex_coord) {
            if array.enabled {
                *coord = array.element(index, false, REST, memory)?;
            }
        }
        if client.point_size.enabled {
            [vertex.point_size] = client.point_size.element(index, false, [F_ZERO], memory)?;
        }
        Ok(vertex)
    }
}

/// Types of the coordinate and normal arrays (table 2.4).
const SIGNED: [u32; 4] = [
    data_type::BYTE,
    data_type::SHORT,
    data_type::FIXED,
    data_type::FLOAT,
];
/// Types of the colour array; without the first, those of the point size array.
const COLOR: [u32; 3] = [data_type::UNSIGNED_BYTE, data_type::FIXED, data_type::FLOAT];

#[cfg(test)]
mod tests;
