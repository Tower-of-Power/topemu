// SPDX-License-Identifier: MPL-2.0
//! Another renderer in the place of this one (ADR-0096).
//!
//! The pixels of a render are state of the machine: the program can read them.
//! A [`FrameRenderer`] is therefore a fast path that must give the bytes of
//! [`crate::frame::render`], and one that cannot must decline the frame. The
//! machine then draws it with [`crate::series`].
//!
//! A renderer keeps nothing that a later frame depends on, so it is not part of
//! a saved state, and any frame can go to either renderer.

use alloc::string::String;

use crate::scene::Snapshot;

/// How a frame was drawn. The bytes do not depend on it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Drawn {
    /// Tiles of the frame.
    pub tiles: usize,
    /// How many of them the renderer left to the software of this crate.
    pub software_tiles: usize,
}

/// Why a renderer did not draw a frame. It stored nothing.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Declined {
    /// It cannot draw this frame with the same bytes. It can draw others.
    Frame,
    /// It cannot draw any more, for this reason.
    Lost(String),
}

/// Draws whole frames, for example on a graphics device of the host.
///
/// # Contract
///
/// - After [`Ok`], the calls of `store` have written the bytes that
///   [`crate::frame::render`] writes, in the order of the region array. A later
///   tile can write over an earlier one.
/// - After [`Err`], `store` was never called.
/// - `snapshot` does not change during the call and shares no memory with what
///   `store` writes. A renderer can read it after it has stored some tiles.
/// - The call returns when the frame is stored. It leaves no work behind.
pub trait FrameRenderer {
    /// What draws the frames, for the user: the name of the device.
    fn name(&self) -> String;

    /// Draws the frame of `snapshot`. `store` takes the address in texture
    /// memory, in the order of the 64-bit path, and the bytes from there.
    ///
    /// # Errors
    ///
    /// Returns [`Declined`] when the caller must draw the frame.
    fn render(
        &self,
        snapshot: &Snapshot<'_>,
        store: &mut dyn FnMut(usize, &[u8]),
    ) -> Result<Drawn, Declined>;
}
