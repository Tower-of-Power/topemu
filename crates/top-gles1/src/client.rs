// SPDX-License-Identifier: MPL-2.0
//! Client state: the vertex arrays and buffer bindings (specification table 6.6 and the
//! buffer object state of OpenGL ES 1.1, exposed on this machine as an extension).
//!
//! A pointer is a guest address: the array data stays in guest memory, or in a buffer
//! object when the array's buffer binding is not zero (then the pointer is an offset).

use top_state::Pod;

use crate::consts::data_type;

/// One vertex array.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Array {
    #[id(1)]
    pub enabled: bool,
    /// Components per element. Fixed at 3 for normals and 1 for point sizes.
    #[id(2)]
    pub size: u8,
    /// Component type ([`crate::consts::data_type`]).
    #[id(3)]
    pub data_type: u32,
    /// Byte stride; 0 means tightly packed.
    #[id(4)]
    pub stride: u32,
    /// Guest address, or offset into the bound buffer object.
    #[id(5)]
    pub pointer: u32,
    /// Buffer object bound to the array when the pointer was set; 0 for none.
    #[id(6)]
    pub buffer: u32,
}

impl Array {
    /// Initial state of an array with `size` components: disabled, float, packed, null.
    #[must_use]
    pub const fn initial(size: u8) -> Self {
        Self {
            enabled: false,
            size,
            data_type: data_type::FLOAT,
            stride: 0,
            pointer: 0,
            buffer: 0,
        }
    }
}

/// The client state of one context.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Client {
    #[id(1)]
    pub vertex: Array,
    #[id(2)]
    pub normal: Array,
    #[id(3)]
    pub color: Array,
    #[id(4)]
    pub tex_coord: [Array; crate::limits::TEXTURE_UNITS],
    /// `OES_point_size_array`.
    #[id(5)]
    pub point_size: Array,
    /// Buffer bound to the array target.
    #[id(6)]
    pub array_buffer: u32,
    /// Buffer bound to the element array target.
    #[id(7)]
    pub element_array_buffer: u32,
}

impl Client {
    /// Initial state.
    #[must_use]
    pub const fn initial() -> Self {
        Self {
            vertex: Array::initial(4),
            normal: Array::initial(3),
            color: Array::initial(4),
            tex_coord: [Array::initial(4); crate::limits::TEXTURE_UNITS],
            point_size: Array::initial(1),
            array_buffer: 0,
            element_array_buffer: 0,
        }
    }
}
