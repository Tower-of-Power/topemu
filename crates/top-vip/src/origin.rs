// SPDX-License-Identifier: MPL-2.0
//! What drew each dot of a block, for whoever presents the picture.
//!
//! # Overview
//!
//! The frame buffer keeps two bits a dot. A presentation that colours the
//! picture also has to know the character, the palette, the world and the map
//! cell or object a dot came from. [`crate::Vip::run_traced`] draws the same
//! picture and hands that to a [`Tracer`].
//!
//! # Behaviour
//!
//! 1. An [`Origin`] is a fact for the presentation only. The chip keeps none
//!    and never reads one back, and none may reach a saved state, a movie, a
//!    digest or a comparison of two runs.
//! 2. The level in an origin is the one the drawing pass stores for the dot.
//!    The processor can write the frame buffer afterwards, so whoever shows a
//!    dot compares the two and drops an origin that disagrees.
//! 3. A dot that no opaque pixel covers keeps the origin of the farthest
//!    transparent background pixel over it, with [`Origin::value`] zero.
//!    Transparent object pixels leave nothing.
//! 4. [`crate::Vip::run`] draws without origins, in code of its own.

use crate::{BLOCK_ROWS, Cell, Column, Vip, WIDTH};

/// Where a dot of the picture came from. The default is the backdrop at
/// level 0.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Origin(u64);

/// What placed a character on the display.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Placed {
    /// The map cell at this halfword of the background area.
    Map(u16),
    /// The object with this number.
    Object(u16),
}

// Fields of an origin: level 0..2, value 2..4, pixel 4..10, palette 10..12,
// character 12..23, world 23..28, object 28, drawn 29, place 32..48.
const VALUE: u32 = 2;
const PIXEL: u32 = 4;
const PALETTE: u32 = 10;
const CHARACTER: u32 = 12;
const WORLD: u32 = 23;
const OBJECT: u32 = 28;
const DRAWN: u32 = 29;
const PLACE: u32 = 32;

impl Origin {
    /// The backdrop.
    #[must_use]
    pub const fn backdrop(level: u8) -> Self {
        Self((level & 3) as u64)
    }

    /// Pixel `pixel` of a cell's character, with this value and the level its
    /// palette gives. The pixel is row times 8 plus column of the character as
    /// memory holds it: a flip changes the dot on which it falls and not its
    /// number.
    #[must_use]
    pub fn new(cell: Cell, pixel: u8, value: u8, level: u8, world: u8, placed: Placed) -> Self {
        let (object, place) = match placed {
            Placed::Map(cell) => (0, cell),
            Placed::Object(index) => (1, index),
        };
        Self(
            u64::from(level & 3)
                | u64::from(value & 3) << VALUE
                | u64::from(pixel & 63) << PIXEL
                | u64::from(cell.palette()) << PALETTE
                | u64::from(cell.character()) << CHARACTER
                | u64::from(world & 31) << WORLD
                | object << OBJECT
                | 1 << DRAWN
                | u64::from(place) << PLACE,
        )
    }

    const fn field(self, at: u32, bits: u32) -> u8 {
        ((self.0 >> at) & ((1 << bits) - 1)).to_le_bytes()[0]
    }

    /// The level the drawing pass stored.
    #[must_use]
    pub const fn level(self) -> u8 {
        self.field(0, 2)
    }

    /// The character pixel's value. Zero is a transparent pixel, through
    /// which the backdrop shows (behaviour 3).
    #[must_use]
    pub const fn value(self) -> u8 {
        self.field(VALUE, 2)
    }

    /// The pixel in the character as memory holds it: row times 8 plus column.
    #[must_use]
    pub const fn pixel(self) -> u8 {
        self.field(PIXEL, 6)
    }

    /// The palette of the cell, in `GPLT` for a map and `JPLT` for an object.
    #[must_use]
    pub const fn palette(self) -> u8 {
        self.field(PALETTE, 2)
    }

    #[must_use]
    pub const fn character(self) -> u16 {
        let bytes = ((self.0 >> CHARACTER) & 0x7ff).to_le_bytes();
        u16::from_le_bytes([bytes[0], bytes[1]])
    }

    #[must_use]
    pub const fn world(self) -> u8 {
        self.field(WORLD, 5)
    }

    /// What placed the character, or `None` for the backdrop.
    #[must_use]
    pub const fn placed(self) -> Option<Placed> {
        if self.0 >> DRAWN & 1 == 0 {
            return None;
        }
        let bytes = (self.0 >> PLACE).to_le_bytes();
        let place = u16::from_le_bytes([bytes[0], bytes[1]]);
        Some(if self.0 >> OBJECT & 1 == 0 {
            Placed::Map(place)
        } else {
            Placed::Object(place)
        })
    }
}

/// The origins of the 8 rows of a block for one eye, top row first.
pub type OriginBlock = [[Origin; WIDTH as usize]; BLOCK_ROWS];

/// Takes the columns shown and the origins of a drawing pass.
pub trait Tracer {
    fn column(&mut self, column: &Column);
    /// The pass into frame-buffer pair `pair` starts. The chip's memory and
    /// palettes are as the first block sees them.
    fn pass(&mut self, pair: u8, vip: &Vip);
    /// Block `block` of one eye is drawn.
    fn block(&mut self, pair: u8, right: bool, block: u8, rows: &OriginBlock);
}

/// Where a run puts what it makes, and whether it draws with origins.
pub(crate) trait Trace {
    fn column(&mut self, column: &Column);
    fn draw(&mut self, vip: &mut Vip, block: u8);
}

/// Draws levels only (behaviour 4).
pub(crate) struct Untraced<F>(pub F);

impl<F: FnMut(&Column)> Trace for Untraced<F> {
    fn column(&mut self, column: &Column) {
        self.0(column);
    }

    fn draw(&mut self, vip: &mut Vip, block: u8) {
        for right in [false, true] {
            let rows = vip.compose::<u8>(block, right);
            vip.store(block, right, &rows, |level| level);
        }
    }
}

pub(crate) struct Traced<'a, T: ?Sized>(pub &'a mut T);

impl<T: Tracer + ?Sized> Trace for Traced<'_, T> {
    fn column(&mut self, column: &Column) {
        self.0.column(column);
    }

    fn draw(&mut self, vip: &mut Vip, block: u8) {
        let pair = vip.state().shown ^ 1;
        if block == 0 {
            self.0.pass(pair, vip);
        }
        for right in [false, true] {
            let rows = vip.compose::<Origin>(block, right);
            vip.store(block, right, &rows, Origin::level);
            self.0.block(pair, right, block, &rows);
        }
    }
}

/// One character pixel on its way to a dot.
pub(crate) struct Texel {
    pub cell: Cell,
    pub pixel: u8,
    pub value: u8,
    pub placed: Placed,
}

/// What a block is composed of.
pub(crate) trait Dot: Copy {
    fn backdrop(level: u8) -> Self;
    /// A character pixel of world `world` falls on the dot. `level` is
    /// `None` if it is transparent.
    fn cover(&mut self, level: Option<u8>, world: u8, texel: &Texel);
}

impl Dot for u8 {
    #[inline]
    fn backdrop(level: u8) -> Self {
        level
    }

    #[inline]
    fn cover(&mut self, level: Option<u8>, _: u8, _: &Texel) {
        if let Some(level) = level {
            *self = level;
        }
    }
}

impl Dot for Origin {
    fn backdrop(level: u8) -> Self {
        Self::backdrop(level)
    }

    fn cover(&mut self, level: Option<u8>, world: u8, texel: &Texel) {
        // Behaviour 3.
        let fills = matches!(texel.placed, Placed::Map(_)) && self.placed().is_none();
        if level.is_some() || fills {
            let level = level.unwrap_or(self.level());
            *self = Self::new(
                texel.cell,
                texel.pixel,
                texel.value,
                level,
                world,
                texel.placed,
            );
        }
    }
}
