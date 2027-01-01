// SPDX-License-Identifier: MPL-2.0
//! Driver video geometry before cabinet rotation.
pub use top_time::ClockRatio;

/// Cabinet presentation from scan order. Rotations are counterclockwise.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScreenOrientation {
    Rot0,
    Rot90,
    Rot180,
    Rot270,
    /// The cabinet reflects the image about its horizontal midline.
    FlipY,
    /// `Rot90`, then a mirror from left to right.
    Rot90FlipX,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VisibleRect {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScreenSpec {
    pub width: u16,
    pub height: u16,
    pub visible: VisibleRect,
    pub orientation: ScreenOrientation,
    pub refresh: ClockRatio,
    pub pixel_clock: ClockRatio,
}
