// SPDX-License-Identifier: MPL-2.0
//! The status strip outside the `WonderSwan` scan (ADR-0051 §§6, 8).

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Orientation {
    Horizontal,
    /// A counter-clockwise quarter turn, placing the Y keys on the left.
    Vertical,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Output {
    Headphones,
    Speaker,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each panel segment lights independently"
)]
pub struct Panel {
    /// The picture and control layout after applying any player override.
    pub orientation: Orientation,
    /// The active jack, even when its indicator has timed out.
    pub output: Output,
    /// Independent game-controlled segments of port 0x15.
    pub sleep: bool,
    pub vertical: bool,
    pub horizontal: bool,
    /// Small, medium and large circles, from bit zero up.
    pub circles: u8,
    /// Port 0x1A. The volume segments have their own encoding, distinct
    /// from the speaker's main volume level.
    pub cartridge: bool,
    pub speaker: bool,
    pub headphones: bool,
    pub volume_segments: u8,
    pub volume: u8,
}
