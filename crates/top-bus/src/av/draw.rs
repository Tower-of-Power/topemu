// SPDX-License-Identifier: MPL-2.0
//! The draw list: what a machine that draws primitives into a framebuffer
//! tells a presentation renderer (ADR-0044).
//!
//! # Used in
//! Producers are family boards in `top-core`. They emit records through
//! [`Observer::draw`](crate::Observer::draw) and only when the observer sets
//! [`Observer::DRAW_LIST`](crate::Observer::DRAW_LIST). The first producer is
//! the 3DO CEL engine. Consumers are the rasterizer of `top-enhance` and,
//! later, a GPU backend fed the same records.
//!
//! # Overview
//! The native run decides every dot. A record says what was drawn, with the
//! geometry the machine used, so a renderer outside the machine can repeat
//! the fill at more samples per dot. Records are plain integers: no host
//! colour, no reference to a machine type, no borrowed memory.
//!
//! # Rules
//!
//! 1. A list is append-only inside a pass. A discarded pass truncates it.
//! 2. A [`Target`] names the surface of every record after it, until the
//!    next `Target`.
//! 3. A [`Quad`] is current until the next `Quad` or `Target`. Every [`Dot`]
//!    after it was stored through it.
//! 4. The native sample of a dot is its top-left corner. A renderer keeps
//!    that sample equal to the code of the last `Dot` there and never writes
//!    it from a quad fill.
//! 5. A code is the value in the surface's own format. The family's
//!    presentation code turns it into a colour.
//! 6. A new record kind or field bumps [`DRAW_LIST_VERSION`]. The list is
//!    host data and is never stored.
//! 7. A [`Scan`] says which memory the display read for a raster line, and
//!    comes with the codes it read
//!    ([`Observer::scan`](crate::Observer::scan)). It ties the picture to a
//!    surface: the codes are the native samples a renderer checks against.
//!
//! # Versions
//!
//! | Version | Change |
//! | --- | --- |
//! | 1 | `Target`, `Quad`, `Dot`, `Clear` |
//! | 2 | `Scan` and `Observer::scan` |

/// Version of the record set below.
pub const DRAW_LIST_VERSION: u16 = 2;

/// The surface the following records draw into.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Target {
    /// Producer-chosen identity of the surface, stable while the guest keeps
    /// drawing into the same memory. The 3DO uses the write base address.
    pub surface: u32,
    /// Dots per line of the surface.
    pub width: u16,
    /// Lines of the surface.
    pub height: u16,
    /// Last dot of a line and last line that a record may write, inclusive.
    pub clip: [u16; 2],
    /// Fractional bits of [`Quad::corners`].
    pub frac_bits: u8,
}

/// One flat-coloured quadrilateral the machine projected.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Quad {
    /// Corners as `[x, y]` in surface dots with [`Target::frac_bits`]
    /// fractional bits, in drawing order around the outline.
    pub corners: [[i64; 2]; 4],
    /// The stored code does not depend on what the surface held before.
    pub flat: bool,
    /// A renderer may fill samples of dots the machine did not write, when
    /// they lie inside the outline. Only ever set together with `flat`.
    pub spread: bool,
}

/// One dot the machine stored through the current quad.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Dot {
    pub x: u16,
    pub y: u16,
    /// The value stored, in the surface's own format.
    pub code: u32,
}

/// A rectangle of a surface written by something the list does not
/// describe. Both ranges are half-open, in dots.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Clear {
    pub surface: u32,
    pub x: [u16; 2],
    pub y: [u16; 2],
}

/// One raster line the display read from guest memory. The codes it read
/// travel beside this record as bytes, in the machine's own byte order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Scan {
    /// Raster line of the field that shows the row.
    pub line: u16,
    /// Address of the first dot read, in the address space the producer
    /// uses for [`Target::surface`]. The family's presentation code turns it
    /// into a surface and a dot.
    pub address: u32,
    /// Dots read.
    pub dots: u16,
    /// Bytes of one code.
    pub code_bytes: u8,
    /// Whether a code is stored most significant byte first.
    pub big_endian: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DrawRecord {
    Target(Target),
    Quad(Quad),
    Dot(Dot),
    Clear(Clear),
}
