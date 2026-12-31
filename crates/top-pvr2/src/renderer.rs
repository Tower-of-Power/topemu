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
//!
//! The host can also ask for a finer picture of a frame, to look at. It is made
//! of one picture for each part of a pixel ([`SubPixel`]), and no byte of it goes
//! to the machine.
//!
//! [`SubPixel`]: crate::scene::SubPixel

use alloc::{string::String, vec::Vec};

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

/// A line of the frame buffer on its way to the screen.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ShownLine {
    /// Raster line of the field.
    pub raster: u16,
    /// When a line of the frame buffer takes `repeat` raster lines, which of
    /// them this is, from zero.
    pub turn: u32,
    pub repeat: u32,
    /// Time of its first pixel from the start of the raster line, and the time
    /// that each pixel takes, in ticks of the machine.
    pub start: u64,
    pub period: u64,
    pub pixels: u32,
    /// Address of the first pixel on the 32-bit path.
    pub address: u32,
    /// The value of `FB_R_CTRL`.
    pub control: u32,
}

/// The finest picture is this many times as wide and as high as the native one.
pub const MAX_SCALE: u32 = 4;

/// A piece of work for another thread. It is called once.
pub type Job<'a> = dyn FnMut() + Send + 'a;

/// Runs jobs, in any order and on any thread. All have ended when it returns.
pub type RunJobs<'a> = dyn Fn(&mut [&mut Job<'_>]) + 'a;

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

    /// Draws the frame of `snapshot` once for each of
    /// [`SubPixel::all`](crate::scene::SubPixel::all)`(scale)`. Each picture goes
    /// to its own element of `memories`, in the layout and with the bytes that
    /// [`crate::frame::render`] gives for that part. What the frame does not
    /// write stays as it was. `scale` is not above [`MAX_SCALE`].
    ///
    /// # Errors
    ///
    /// Returns [`Declined`] when it cannot. The memories are then as they were.
    fn render_parts(
        &self,
        snapshot: &Snapshot<'_>,
        scale: u32,
        memories: &mut [Vec<u8>],
        run: &RunJobs<'_>,
    ) -> Result<(), Declined> {
        let _ = (snapshot, scale, memories, run);
        Err(Declined::Frame)
    }

    /// The display read these lines. They come in the order and with the pixels
    /// that the sink of the run gets, and only when it wants pixels.
    fn shown(&self, lines: &[ShownLine]) {
        let _ = lines;
    }
}
