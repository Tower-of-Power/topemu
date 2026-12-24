// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Magnavox Odyssey² / Philips Videopac family.
//!
//! The video chip locks its object and grid registers while it shows them, so
//! the memory view reads zeros there. This view has what the chip holds.

use crate::{DebugError, Probe};

/// One of the four sprites.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Odyssey2SpriteView {
    pub x: u8,
    pub y: u8,
    /// Red, green and blue as the session shows them.
    pub rgb: [u8; 3],
    pub double_size: bool,
    /// Every row starts half a pixel later.
    pub shifted: bool,
    /// The shift is inverted in rows 0, 2, 4 and 6.
    pub even_shifted: bool,
    /// Rows from the top. Bit 0 is the left pixel.
    pub shape: [u8; 8],
}

/// One character, alone or in a quad.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Odyssey2CharacterView {
    pub x: u8,
    pub y: u8,
    /// Position in the character ROM, 9 bits, before the chip adds the line.
    pub pointer: u16,
    pub rgb: [u8; 3],
}

/// The switches of the chip's control register that the picture shows.
#[allow(clippy::struct_excessive_bools)] // Four independent register bits.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Odyssey2VideoSwitches {
    /// Sprites, characters and quads are on, and their registers locked.
    pub objects: bool,
    /// The grid is on, and its registers locked.
    pub grid: bool,
    pub grid_dots: bool,
    pub grid_fill: bool,
}

/// The sound generator.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Odyssey2SoundView {
    pub enabled: bool,
    pub noise: bool,
    /// The register shifts every 4 lines, not every 16.
    pub fast: bool,
    pub volume: u8,
    /// Shift register, 24 bits.
    pub shift: u32,
}

/// The video and sound chip at a cut.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Odyssey2VideoView {
    pub sprites: [Odyssey2SpriteView; 4],
    pub characters: [Odyssey2CharacterView; 12],
    /// Four characters with one position.
    pub quads: [[Odyssey2CharacterView; 4]; 4],
    /// Horizontal grid segments by column. Bit n is line n, from the top.
    pub horizontal: [u16; 9],
    /// Vertical grid segments by grid line. Bit n is row n, from the top.
    pub vertical: [u8; 10],
    pub switches: Odyssey2VideoSwitches,
    pub background: [u8; 3],
    pub grid: [u8; 3],
    pub control: u8,
    /// What a read of the status register would give. The view clears nothing.
    pub status: u8,
    /// Objects whose collisions the chip tests, and those met since the last
    /// read. Bits 0 to 3 are the sprites, 4 the vertical and 5 the horizontal
    /// grid, 6 an external signal and 7 the characters.
    pub collision_mask: u8,
    pub collisions: u8,
    /// The chip asserts its interrupt output.
    pub interrupt: bool,
    pub sound: Odyssey2SoundView,
}

/// Debugger methods of the Odyssey² family.
pub trait Odyssey2ProbeExt: Probe {
    /// The video and sound chip, read without side effects.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session has no chip to show.
    fn odyssey2_video(&self) -> Result<Odyssey2VideoView, DebugError>;
}

/// Debugger commands of the Odyssey² family.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Odyssey2Command {}

impl Odyssey2Command {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn Odyssey2ProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
