// SPDX-License-Identifier: MPL-2.0
//! From the words of a drawing command to vertices and pixel rules (crate
//! header, "Drawing", notes 12 to 14). Nothing here touches video memory, so
//! another renderer can start from a [`Primitive`] too.

use crate::gpu::{Environment, Packet, signed11};
use crate::vram::WIDTH;

/// The longest distance between two corners of a triangle or a line, in
/// columns and lines (note 12), and the largest free rectangle (note 14),
/// whose fields it masks. It does not follow the size of the memory (note 29).
pub(crate) const REACH: (i32, i32) = (1023, 511);

/// A corner of a shape.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Vertex {
    /// Column, with the drawing offset added.
    pub x: i32,
    /// Line, with the drawing offset added.
    pub y: i32,
    /// Red, green and blue.
    pub colour: [u8; 3],
    /// Texture coordinates u and v, before the texture window.
    pub texel: [u8; 2],
}

impl Vertex {
    /// Red, green, blue, u and v.
    pub(crate) fn parts(&self) -> [i32; 5] {
        let ([red, green, blue], [column, row]) = (self.colour, self.texel);
        [red, green, blue, column, row].map(i32::from)
    }
}

/// How the pixels of a texture are stored.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Depth {
    /// Four bits, an index into a palette of 16.
    Four,
    /// Eight bits, an index into a palette of 256.
    Eight,
    /// The pixel itself.
    Direct,
}

/// Where a texture lies in video memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Texture {
    /// Storage format.
    pub depth: Depth,
    /// First column and line of the texture page.
    pub page: (u32, u32),
    /// First column and line of the palette.
    pub palette: (u32, u32),
    /// The texel is multiplied by the colour of the shape.
    pub modulated: bool,
}

impl Texture {
    /// Whether a memory of `ROWS` lines has the page and the palette. Only
    /// the first bank has a chip on retail boards (note 18).
    pub(crate) fn mapped<const ROWS: usize>(&self) -> bool {
        self.page.1 < ROWS as u32 && (self.depth == Depth::Direct || self.palette.1 < ROWS as u32)
    }

    /// Whether its page has any of the `count` pixels of one line from
    /// index `at` on.
    pub(crate) fn overlaps<const ROWS: usize>(&self, at: usize, count: usize) -> bool {
        let (left, top) = (self.page.0 as usize, self.page.1 as usize);
        let width = match self.depth {
            Depth::Four => 64,
            Depth::Eight => 128,
            Depth::Direct => 256,
        };
        // Distances to the right and down, since a page wraps at the edges.
        let right = (at % WIDTH + WIDTH - left) % WIDTH;
        let down = (at / WIDTH + ROWS - top) % ROWS;
        down < 256 && (right < width || right + count > WIDTH)
    }
}

/// How a pixel mixes with the one below it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Blend {
    /// Half of each.
    Average,
    /// The sum.
    Add,
    /// The old pixel less the new one.
    Subtract,
    /// The old pixel and a quarter of the new one.
    AddQuarter,
}

/// The rules every pixel of a primitive shares.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Paint {
    /// The texture, if there is one.
    pub texture: Option<Texture>,
    /// The mixing rule, if the primitive is semi-transparent.
    pub blend: Option<Blend>,
    /// The dither pattern is added.
    pub dither: bool,
}

/// One shape.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Shape {
    /// Three corners, in command order.
    Triangle([Vertex; 3]),
    /// Two ends, in command order.
    Line([Vertex; 2]),
    /// An upright rectangle.
    Rectangle {
        /// First corner, with the colour and the first texel.
        corner: Vertex,
        /// Width and height in pixels.
        size: (i32, i32),
        /// Texture coordinates run backwards in u and in v.
        flip: (bool, bool),
    },
}

impl Shape {
    /// Whether the chip draws a shape of this size (note 12).
    fn fits(&self) -> bool {
        let near =
            |a: &Vertex, b: &Vertex| (a.x - b.x).abs() <= REACH.0 && (a.y - b.y).abs() <= REACH.1;
        match self {
            Self::Triangle([a, b, c]) => near(a, b) && near(b, c) && near(c, a),
            Self::Line([a, b]) => near(a, b),
            Self::Rectangle { .. } => true,
        }
    }
}

/// A decoded drawing command.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Primitive {
    /// The rules for every pixel.
    pub paint: Paint,
    shapes: [Option<Shape>; 2],
}

impl Primitive {
    /// Decodes a packet under the environment the chip holds once the
    /// packet is complete, so with the texture page of a polygon taken.
    #[must_use]
    pub fn new(packet: &Packet, environment: &Environment) -> Self {
        let mut reader = Reader {
            words: packet.words(),
            offset: environment.drawing_offset(),
        };
        let first = reader.word();
        let command = Command(first >> 24);
        let mode = environment.draw_mode;
        let blend = command.semi_transparent().then(|| blend(mode));
        let dither = mode & 0x200 != 0;
        let (palette, shapes) = match first >> 29 {
            1 => reader.polygon(first),
            2 => (0, [Some(reader.line(first)), None]),
            _ => {
                let (palette, shape) = reader.rectangle(first, mode);
                (palette, [Some(shape), None])
            }
        };
        let textured = command.textured() && first >> 29 != 2;
        let texture = textured.then(|| Texture {
            depth: match mode >> 7 & 3 {
                0 => Depth::Four,
                1 => Depth::Eight,
                _ => Depth::Direct,
            },
            page: (
                (mode & 0xf) * 64,
                (mode >> 4 & 1) * 256 + (mode >> 11 & 1) * 512,
            ),
            palette: ((palette & 0x3f) * 16, palette >> 6),
            modulated: !command.raw(),
        });
        Self {
            paint: Paint {
                texture,
                blend,
                dither: dither
                    && match first >> 29 {
                        1 => texture.map_or(command.shaded(), |texture| texture.modulated),
                        2 => true,
                        _ => false,
                    },
            },
            shapes: shapes.map(|shape| shape.filter(Shape::fits)),
        }
    }

    /// The shapes to draw, in order. Shapes over the size limit are left
    /// out.
    pub fn shapes(&self) -> impl Iterator<Item = &Shape> {
        self.shapes.iter().flatten()
    }
}

/// The mixing rule of the draw mode.
const fn blend(mode: u32) -> Blend {
    match mode >> 5 & 3 {
        0 => Blend::Average,
        1 => Blend::Add,
        2 => Blend::Subtract,
        _ => Blend::AddQuarter,
    }
}

/// Bits 31..24 of a drawing command.
#[derive(Clone, Copy)]
struct Command(u32);

impl Command {
    const fn raw(self) -> bool {
        self.0 & 1 != 0
    }

    const fn semi_transparent(self) -> bool {
        self.0 & 2 != 0
    }

    const fn textured(self) -> bool {
        self.0 & 4 != 0
    }

    const fn shaded(self) -> bool {
        self.0 & 0x10 != 0
    }
}

/// Reads the words of a packet in order.
struct Reader<'a> {
    words: &'a [u32],
    offset: (i32, i32),
}

impl Reader<'_> {
    fn word(&mut self) -> u32 {
        let Some((&word, rest)) = self.words.split_first() else {
            return 0;
        };
        self.words = rest;
        word
    }

    /// A position word, with the drawing offset added.
    fn position(&mut self) -> (i32, i32) {
        let word = self.word();
        (
            signed11(word) + self.offset.0,
            signed11(word >> 16) + self.offset.1,
        )
    }

    /// The palette word of a polygon and its one or two triangles
    /// (note 13).
    fn polygon(&mut self, first: u32) -> (u32, [Option<Shape>; 2]) {
        let command = Command(first >> 24);
        let four = first >> 27 & 1 != 0;
        let mut palette = 0;
        let mut corners = [Vertex::default(); 4];
        for (index, corner) in corners.iter_mut().take(3 + usize::from(four)).enumerate() {
            let colour = if index > 0 && command.shaded() {
                self.word()
            } else {
                first
            };
            corner.colour = rgb(colour);
            (corner.x, corner.y) = self.position();
            if command.textured() {
                let word = self.word();
                corner.texel = uv(word);
                if index == 0 {
                    palette = word >> 16;
                }
            }
        }
        let [a, b, c, d] = corners;
        let second = four.then_some(Shape::Triangle([b, c, d]));
        (palette, [Some(Shape::Triangle([a, b, c])), second])
    }

    fn line(&mut self, first: u32) -> Shape {
        let (x, y) = self.position();
        let start = Vertex {
            x,
            y,
            colour: rgb(first),
            ..Vertex::default()
        };
        let colour = if Command(first >> 24).shaded() {
            rgb(self.word())
        } else {
            start.colour
        };
        let (x, y) = self.position();
        Shape::Line([
            start,
            Vertex {
                x,
                y,
                colour,
                ..start
            },
        ])
    }

    /// The palette word of a rectangle and the shape (note 14).
    fn rectangle(&mut self, first: u32, mode: u32) -> (u32, Shape) {
        let (x, y) = self.position();
        let texture = if Command(first >> 24).textured() {
            self.word()
        } else {
            0
        };
        let size = match first >> 27 & 3 {
            0 => {
                let word = self.word();
                (word as i32 & REACH.0, (word >> 16) as i32 & REACH.1)
            }
            1 => (1, 1),
            2 => (8, 8),
            _ => (16, 16),
        };
        let corner = Vertex {
            x: signed11(x as u32),
            y: signed11(y as u32),
            colour: rgb(first),
            texel: uv(texture),
        };
        let flip = (mode & 0x1000 != 0, mode & 0x2000 != 0);
        (texture >> 16, Shape::Rectangle { corner, size, flip })
    }
}

const fn rgb(word: u32) -> [u8; 3] {
    [word as u8, (word >> 8) as u8, (word >> 16) as u8]
}

const fn uv(word: u32) -> [u8; 2] {
    [word as u8, (word >> 8) as u8]
}
