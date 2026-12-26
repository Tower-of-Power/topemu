// SPDX-License-Identifier: MPL-2.0
//! Presentation-only enhancements (ADR-0005 §8).
//!
//! This crate reads observation records and produces pixels. It has no
//! dependency on `top-core`, so it cannot name a machine, and all arithmetic
//! is integer. Nothing here can reach emulated state.
//!
//! # Mega CD graphics operations at a higher resolution
//!
//! The graphics processor writes a rotated or scaled picture into Word RAM as
//! packed cells, software transfers the cells to VRAM, and the VDP shows them
//! as ordinary patterns. The enhancement follows that path:
//!
//! 1. [`Journal`] records each operation, the VDP FIFO traffic, the pattern
//!    fetches and the mux inputs of a field. It is append-only, so a repeated
//!    pass rewinds it by truncation.
//! 2. [`stamp`] evaluates the operation's own trace vectors at more points per
//!    dot. The sample at the top left of a dot is the native sample.
//! 3. [`Compositor`] follows the resulting cells through DMA into VRAM and
//!    repeats the layer mux with the finer pixels.
//!
//! # Where the native picture stays
//!
//! Each rule below falls back without guessing:
//!
//! - A dot of an operation whose top-left sample is not the nibble the machine
//!   stored keeps the stored nibble.
//! - A pattern needs all 16 words from the same Word RAM cell, in place, with
//!   unchanged values. CPU copies, fills, VRAM copies, misaligned transfers and
//!   reused patterns stay native. Up to two words may be rewritten by the CPU
//!   with the value they should have, because the first word of a Word RAM DMA
//!   is late and software repairs it.
//! - A layer pixel is replaced only if the mux saw the native pixel of the
//!   same pattern there.
//! - If the mux repeated on native inputs does not give the canonical colour
//!   for a dot under consideration, the whole field stays native (ADR-0005
//!   §7.2).
//! - Interlace mode 2, 128 KiB VRAM, Mode 4 and dots the VDP does not decide
//!   with the ordinary mux have no replacement.
//!
//! # Draw lists
//!
//! A machine that draws primitives into a framebuffer reports them as a draw
//! list (ADR-0044). [`DrawList`] keeps the records of a run and [`Canvas`]
//! renders them at several samples per dot. [`Painter`] turns a line the
//! display scanned into colours. The rules are in [`draw`].
//!
//! # Limits
//!
//! Source art is not redrawn. A stamp texel has a sharper edge, and no more
//! detail than the game's art.
#![no_std]
extern crate alloc;

mod compose;
pub mod draw;
pub mod jag;
mod journal;
pub mod stamp;
mod vram;

pub use compose::{Compositor, Patch};
pub use draw::{Canvas, DrawList, Mark, Painter};
pub use journal::Journal;

/// Output samples per native dot, on each axis.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scale {
    Two,
    Four,
}

impl Scale {
    #[must_use]
    pub const fn factor(self) -> usize {
        match self {
            Self::Two => 2,
            Self::Four => 4,
        }
    }
    const fn log2(self) -> u32 {
        match self {
            Self::Two => 1,
            Self::Four => 2,
        }
    }
}
