// SPDX-License-Identifier: MPL-2.0
//! The surface a game draws and the frame the machine hands to presentation.
//!
//! A game draws into a 16-bit 5:6:5 colour buffer, double buffered, 640 × 480 by default
//! (developer guide §2.1, §7.1.1, §7.4.1). When it swaps, the display processor copies the
//! buffer towards the TV encoder, resampling it to the television signal (§3.1, §11.2). A
//! window surface may be given a source and a destination rectangle and is then scaled
//! while it is posted (§8.3).
//!
//! The machine's canonical frame (plan D9) is the posted buffer as 5:6:5 pixel codes plus
//! the two rectangles. Scaling, the television encoding and overscan are presentation.

/// Display width in pixels.
pub const DISPLAY_WIDTH: u32 = 640;
/// Display height in pixels.
pub const DISPLAY_HEIGHT: u32 = 480;
/// Bits per pixel of the colour buffer.
pub const COLOR_BITS: u32 = 16;
/// Safe-area margin the platform holder asks for on each edge, in pixels: the lower and
/// upper bound of the guide's "four to eight".
pub const SAFE_MARGIN_PIXELS: [u32; 2] = [4, 8];

/// Red field of a 5:6:5 pixel code.
#[must_use]
pub const fn red5(code: u16) -> u8 {
    (code >> 11) as u8
}

/// Green field of a 5:6:5 pixel code.
#[must_use]
pub const fn green6(code: u16) -> u8 {
    ((code >> 5) & 0x3F) as u8
}

/// Blue field of a 5:6:5 pixel code.
#[must_use]
pub const fn blue5(code: u16) -> u8 {
    (code & 0x1F) as u8
}

/// A rectangle in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// The whole display.
pub const FULL_DISPLAY: Rect = Rect {
    x: 0,
    y: 0,
    width: DISPLAY_WIDTH,
    height: DISPLAY_HEIGHT,
};

/// Description of one posted frame, beside its pixel codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PostedFrame {
    /// Surface width in pixels (the row length of the pixel codes).
    pub width: u32,
    /// Surface height in pixels.
    pub height: u32,
    /// Part of the surface that is shown; the whole surface when no scaling was requested.
    pub source: Rect,
    /// Where on the display it is shown; [`FULL_DISPLAY`] when no scaling was requested.
    pub destination: Rect,
}

impl PostedFrame {
    /// A frame of the default surface without scaling.
    #[must_use]
    pub const fn unscaled() -> Self {
        Self {
            width: DISPLAY_WIDTH,
            height: DISPLAY_HEIGHT,
            source: FULL_DISPLAY,
            destination: FULL_DISPLAY,
        }
    }
}
