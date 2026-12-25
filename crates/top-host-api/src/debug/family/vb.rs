// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Nintendo Virtual Boy.
//!
//! The memory view shows the video chip's memory as bytes. This view has what
//! the chip makes of them: the worlds, the objects, the palettes, the
//! registers and the four frame buffers.

use alloc::boxed::Box;

use crate::{DebugError, Probe};

/// Width of a frame buffer in pixels.
pub const VB_FRAME_BUFFER_WIDTH: usize = 384;
/// Height of a frame buffer in pixels.
pub const VB_FRAME_BUFFER_HEIGHT: usize = 224;
/// Bytes of one frame-buffer column: 256 rows, of which 224 are shown.
const COLUMN_BYTES: usize = 64;

/// What a world shows.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum VbWorldMode {
    #[default]
    Normal,
    /// A background with a horizontal offset for each row and eye.
    HBias,
    /// A background through parameters for each row.
    Affine,
    /// A group of objects.
    Objects,
}

/// One of the 32 layers. Pairs are for the left and the right eye.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VbWorldView {
    /// Whether the eye gets this world (`LON` and `RON`).
    pub eyes: [bool; 2],
    /// This world and those with lower numbers are not drawn.
    pub end: bool,
    pub mode: VbWorldMode,
    /// Left edge on the display.
    pub x: [i32; 2],
    pub y: i32,
    pub width: i32,
    pub height: i32,
    /// Left edge in the background.
    pub source_x: [i32; 2],
    pub source_y: i32,
    /// First background map, 0 to 15.
    pub map: u8,
    /// Maps side by side and one below the other.
    pub maps: [u8; 2],
    /// Halfword index of the row parameters, for the modes that have them.
    pub parameters: Option<u16>,
    /// Halfword index of the cell drawn outside the background, when it does
    /// not repeat.
    pub overplane: Option<u16>,
    /// The object group this world draws, when it is drawn.
    pub group: Option<u8>,
}

impl VbWorldView {
    /// Whether the chip draws the world, if no higher world ends the list.
    #[must_use]
    pub const fn on(&self) -> bool {
        !self.end && (self.eyes[0] || self.eyes[1])
    }
}

/// One object. Pairs are for the left and the right eye.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VbObjectView {
    pub number: u16,
    /// Whether the eye gets this object (`JLON` and `JRON`).
    pub eyes: [bool; 2],
    /// Left edge on the display.
    pub x: [i32; 2],
    pub y: i32,
    /// Number of the object palette.
    pub palette: u8,
    /// Mirrored horizontally and vertically.
    pub flips: [bool; 2],
    /// Character number, 0 to 2047.
    pub character: u16,
}

/// The video chip at a cut.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct VbVideoView {
    /// By number. The chip draws from 31 down to 0.
    pub worlds: [VbWorldView; 32],
    /// The objects that at least one eye gets, by number.
    pub objects: Box<[VbObjectView]>,
    /// First and last object of each group, in drawing order. The numbers go
    /// down, through 0 to 1,023 if needed.
    pub groups: [[u16; 2]; 4],
    /// The registers that can be read, by name, as a read would give them.
    pub registers: Box<[(&'static str, u16)]>,
    /// Background palettes. Bits 2 and 3 are the level of character pixel 1,
    /// the next pairs those of 2 and 3. Pixel 0 is transparent.
    pub background_palettes: [u8; 4],
    /// Object palettes, in the same format.
    pub object_palettes: [u8; 4],
    /// Level that `BKCOL` has for a pixel that nothing covers, 0 to 3. The chip
    /// uses a new value after the first block of its next picture.
    pub backdrop: u8,
    /// Number of the frame buffer that both eyes see now, 0 or 1. The chip
    /// draws into the other one.
    pub shown: u8,
    /// By eye and number, as the chip stores them.
    pub frame_buffers: [[Box<[u8]>; 2]; 2],
}

impl VbVideoView {
    /// The level of a stored pixel, 0 to 3. A place outside the buffer is 0.
    #[must_use]
    pub fn level(&self, right: bool, buffer: u8, x: usize, y: usize) -> u8 {
        if y >= VB_FRAME_BUFFER_HEIGHT {
            return 0;
        }
        let bytes = &self.frame_buffers[usize::from(right)][usize::from(buffer & 1)];
        let byte = bytes.get(x * COLUMN_BYTES + y / 4);
        byte.map_or(0, |byte| (byte >> (y % 4 * 2)) & 3)
    }
}

/// Debugger methods of the Virtual Boy.
pub trait VbProbeExt: Probe {
    /// The video chip, read without side effects.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session has no chip to show.
    fn vb_video(&self) -> Result<VbVideoView, DebugError>;
}

/// Debugger commands of the Virtual Boy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VbCommand {}

impl VbCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn VbProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
