// SPDX-License-Identifier: MPL-2.0
//! # Stored parameters
//!
//! ## Overview
//!
//! An object entry points at a parameter block: a header and the vertices.
//! [`Snapshot::primitives`] reads the triangles and quads of one entry. (official
//! \[1] §3.7.9, confidence high)
//!
//! ## Layout of a block
//!
//! | Words | Content |
//! |---|---|
//! | 1 | ISP/TSP instruction word |
//! | 2 | TSP instruction word, texture control word |
//! | 2 | the same for area 1, with two sets of parameters |
//! | per vertex: 3 | X, Y, and 1/Z or 1/W, as floating-point numbers |
//! | per vertex: skip | U and V (two words, or one with 16-bit U and V), base colour, offset colour |
//! | per vertex: skip | the same for area 1, with two sets of parameters |
//!
//! ## Behaviour and quirks
//!
//! 1. Two sets are present when the entry has the shadow bit and
//!    `FPU_SHAD_SCALE` selects the parameter selection volume mode. Without them
//!    this module returns the first set for both areas. (official \[1] §3.7.8,
//!    confidence high)
//! 2. The skip field of the entry gives the distance between vertices. The
//!    texture, offset and 16-bit bits of the ISP/TSP word tell what is in
//!    between. U, V and the offset colour are absent without a texture.
//!    (official \[1] §3.7.8, confidence high) Values that the skip field leaves
//!    no room for are zero here. The tile accelerator never writes such an
//!    entry.
//! 3. 16-bit U and V are the upper halves of floating-point numbers, U in bits
//!    31:16. (official \[1] §3.7.9, confidence high)
//! 4. Triangle `n` of a strip has the vertices `n`, `n + 1` and `n + 2`. Every
//!    second one turns the other way; [`Primitive::odd`] tells. (follows from
//!    the strip, confidence high)
//! 5. The third vertex has the colours of a flat polygon. (official \[1]
//!    §3.7.9.1, confidence high)
//! 6. Of the fourth corner of a quad only X and Y count. The chip makes the
//!    rest from the other three. (official \[1] §3.7.9, confidence high)
//! 7. The blocks of an array follow one another. (official \[1] §3.7.8,
//!    confidence high)
//! 8. Modifier volumes use the same block with the skip value 0. The two words
//!    after the first have no meaning. (from the output of the tile accelerator,
//!    `ta_bin.rs` of `top-holly`, confidence high)
//! 9. The background is one triangle of a strip that `ISP_BACKGND_T` names.
//!    (official \[1] §8.4.2, confidence high)
//!
//! ## References
//!
//! See the crate root.

use top_pvr2_format::param::{IspTspWord, TextureControl, TspWord};
use top_pvr2_format::region::{ObjectEntry, vertex_words};
use top_pvr2_format::{bit, bits};

use crate::number::Real;
use crate::scene::Snapshot;

/// What a vertex has for each of the two areas of a modifier volume.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Attributes {
    pub uv: [Real; 2],
    /// Packed colour: alpha, red, green, blue from the top.
    pub base: u32,
    /// Packed colour, or the parameters of a bump map.
    pub offset: u32,
}

/// One stored vertex.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    /// X and Y in pixels, then 1/Z or 1/W.
    pub position: [Real; 3],
    /// For area 0 and area 1.
    pub areas: [Attributes; 2],
}

/// Header of a parameter block.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Material {
    pub isp: IspTspWord,
    /// For area 0 and area 1.
    pub tsp: [TspWord; 2],
    /// For area 0 and area 1.
    pub texture: [TextureControl; 2],
}

/// Names a stored primitive, in the layout of `ISP_BACKGND_T`: bits 2:0 number
/// of the triangle in its strip, 23:3 address of the block in words from
/// `PARAM_BASE`, 26:24 skip, 27 shadow. The chip keeps such a tag for every
/// pixel. (official \[1] §8.4.2, confidence high for the background)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tag(pub u32);

/// A triangle or a quad.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Primitive {
    /// Gives this triangle, or the first three corners of this quad, to
    /// [`Snapshot::tagged`].
    pub tag: Tag,
    pub material: Material,
    /// The fourth one belongs to a quad (quirk 6) and is zero in a triangle.
    pub vertices: [Vertex; 4],
    pub quad: bool,
    /// A triangle of a strip that turns the other way (quirk 4).
    pub odd: bool,
    /// The modifier volumes apply.
    pub shadow: bool,
}

/// Where the block of an object is and how it is built.
#[derive(Clone, Copy, Debug)]
struct Block {
    /// `PARAM_BASE`.
    base: u32,
    address: u32,
    skip: u32,
    shadow: bool,
    two_volumes: bool,
}

impl Block {
    const fn header_words(self) -> u32 {
        if self.two_volumes { 5 } else { 3 }
    }

    const fn tag(self, index: u32) -> Tag {
        let words = self.address.wrapping_sub(self.base) >> 2 & 0x001F_FFFF;
        Tag((self.shadow as u32) << 27 | self.skip << 24 | words << 3 | index)
    }

    const fn vertex(self, index: u32) -> u32 {
        let words = self.header_words() + index * vertex_words(self.skip, self.two_volumes);
        self.address.wrapping_add(4 * words)
    }
}

impl<'a> Snapshot<'a> {
    /// The triangles or quads of `object`, in drawing order.
    #[must_use]
    pub const fn primitives(self, object: ObjectEntry) -> Primitives<'a> {
        let (kind, shadow, skip, offset) = match object {
            ObjectEntry::TriangleStrip {
                mask,
                shadow,
                skip,
                param_offset,
            } => (Kind::Strip { mask }, shadow, skip, param_offset),
            ObjectEntry::TriangleArray {
                count,
                shadow,
                skip,
                param_offset,
            } => (Kind::Triangles { count }, shadow, skip, param_offset),
            ObjectEntry::QuadArray {
                count,
                shadow,
                skip,
                param_offset,
            } => (Kind::Quads { count }, shadow, skip, param_offset),
            ObjectEntry::Link { .. } | ObjectEntry::Undocumented(_) => {
                (Kind::Strip { mask: 0 }, false, 0, 0)
            }
        };
        Primitives {
            snapshot: self,
            block: self.block(offset, skip, shadow),
            kind,
        }
    }

    /// The triangle of the background plane (quirk 9). Its depth is in
    /// `ISP_BACKGND_D`, not in the vertices.
    #[must_use]
    pub fn background(self) -> Primitive {
        self.tagged(Tag(self.registers.background_tag))
    }

    /// The triangle that `tag` names.
    #[must_use]
    pub fn tagged(self, tag: Tag) -> Primitive {
        let tag = tag.0;
        let block = self.block(bits(tag, 3, 21), bits(tag, 24, 3), bit(tag, 27));
        self.triangle(block, bits(tag, 0, 3))
    }

    const fn block(&self, offset: u32, skip: u32, shadow: bool) -> Block {
        let base = self.registers.param_base & 0x00F0_0000;
        Block {
            base,
            address: base.wrapping_add(4 * offset),
            skip,
            shadow,
            two_volumes: shadow && self.registers.two_volumes(),
        }
    }

    fn material(self, block: Block) -> Material {
        let word = |index: u32| self.word(block.address.wrapping_add(4 * index));
        let second = if block.two_volumes { 3 } else { 1 };
        Material {
            isp: IspTspWord(word(0)),
            tsp: [TspWord(word(1)), TspWord(word(second))],
            texture: [TextureControl(word(2)), TextureControl(word(second + 1))],
        }
    }

    fn vertex(self, block: Block, isp: IspTspWord, index: u32) -> Vertex {
        let address = block.vertex(index);
        let word = |at: u32| self.word(address.wrapping_add(4 * at));
        let area = |first: u32| {
            // Absent values are zero (quirk 2).
            let get = |at: u32| if at < block.skip { word(first + at) } else { 0 };
            if !isp.texture() {
                return Attributes {
                    base: get(0),
                    ..Attributes::default()
                };
            }
            let (uv, colours) = if isp.uv16() {
                ([get(0) & 0xFFFF_0000, get(0) << 16], 1)
            } else {
                ([get(0), get(1)], 2)
            };
            Attributes {
                uv: uv.map(Real::from_bits),
                base: get(colours),
                offset: if isp.offset() { get(colours + 1) } else { 0 },
            }
        };
        let first = area(3);
        let second = if block.two_volumes {
            area(3 + block.skip)
        } else {
            first
        };
        Vertex {
            position: [word(0), word(1), word(2)].map(Real::from_bits),
            areas: [first, second],
        }
    }

    /// Triangle `index` of the strip in `block`.
    fn triangle(self, block: Block, index: u32) -> Primitive {
        let material = self.material(block);
        let vertex = |n: u32| self.vertex(block, material.isp, index + n);
        Primitive {
            tag: block.tag(index),
            material,
            vertices: [vertex(0), vertex(1), vertex(2), Vertex::default()],
            quad: false,
            odd: index & 1 != 0,
            shadow: block.shadow,
        }
    }

    fn quad(self, block: Block) -> Primitive {
        let mut quad = self.triangle(block, 0);
        quad.quad = true;
        quad.vertices[3] = self.vertex(block, quad.material.isp, 3);
        quad
    }
}

/// What is left of an object.
#[derive(Clone, Copy, Debug)]
enum Kind {
    /// Bit 5 is triangle 0.
    Strip {
        mask: u32,
    },
    Triangles {
        count: u32,
    },
    Quads {
        count: u32,
    },
}

/// See [`Snapshot::primitives`].
#[derive(Clone, Debug)]
pub struct Primitives<'a> {
    snapshot: Snapshot<'a>,
    block: Block,
    kind: Kind,
}

impl Primitives<'_> {
    /// Find a stored polygon in other tiles without fetching its vertices.
    /// Shape is part of the key because a quad and a triangle can share a tag.
    pub fn keys(mut self) -> impl Iterator<Item = (Tag, bool)> {
        core::iter::from_fn(move || {
            let (block, index, quad) = self.next_block()?;
            Some((block.tag(index), quad))
        })
    }

    fn next_block(&mut self) -> Option<(Block, u32, bool)> {
        let block = self.block;
        match &mut self.kind {
            Kind::Strip { mask } => {
                let index = (0..6u32).find(|n| bit(*mask, 5 - n))?;
                *mask &= !(1 << (5 - index));
                Some((block, index, false))
            }
            Kind::Triangles { count } => {
                *count = count.checked_sub(1)?;
                self.block.address = block.vertex(3);
                Some((block, 0, false))
            }
            Kind::Quads { count } => {
                *count = count.checked_sub(1)?;
                self.block.address = block.vertex(4);
                Some((block, 0, true))
            }
        }
    }
}

impl Iterator for Primitives<'_> {
    type Item = Primitive;

    fn next(&mut self) -> Option<Primitive> {
        let (block, index, quad) = self.next_block()?;
        Some(if quad {
            self.snapshot.quad(block)
        } else {
            self.snapshot.triangle(block, index)
        })
    }
}
