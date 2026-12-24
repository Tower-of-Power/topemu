// SPDX-License-Identifier: MPL-2.0
//! The surface a game draws and the frame the machine hands to presentation.
//!
//! A game draws into a 16-bit 5:6:5 colour buffer, double buffered, 640 × 480 by default
//! (developer guide §2.1, §7.1.1, §7.4.1). When it swaps, the display processor copies the
//! buffer towards the TV encoder, resampling it to the television signal (§3.1, §11.2). A
//! window surface may be given a source and a destination rectangle and is then scaled
//! while it is posted (§8.3).
//!
//! The canonical picture is the whole display, 640 × 480, once per field (ADR-0062 §7).
//! [`PostedFrame::compose`] is the only place that scales a post into it and [`rgb888`] the only
//! place that widens a pixel code. The television encoding and overscan are presentation.
//!
//! Three things are choices of this model, not known behaviour of the console: the nearest
//! sample and the black around a smaller picture (U-5434), and the corner from which the
//! rectangles are measured (U-5435).

/// Display width in pixels.
pub const DISPLAY_WIDTH: u32 = 640;
/// Display height in pixels.
pub const DISPLAY_HEIGHT: u32 = 480;
/// Bits per pixel of the colour buffer.
pub const COLOR_BITS: u32 = 16;
/// Safe-area margin the platform holder asks for on each edge, in pixels: the lower and
/// upper bound of the range the guide gives.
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

/// A 5:6:5 pixel code as red, green and blue of 8 bits. The top bits are repeated below, so
/// the darkest and the brightest code reach 0 and 255, and the top bits of the result are the
/// code again.
#[must_use]
pub const fn rgb888(code: u16) -> [u8; 3] {
    let (r, g, b) = (red5(code), green6(code), blue5(code));
    [r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2]
}

/// The pixels of the display.
pub const DISPLAY_PIXELS: usize = (DISPLAY_WIDTH * DISPLAY_HEIGHT) as usize;
/// What the display shows where a post puts nothing.
pub const BLACK: u16 = 0;

/// A rectangle in pixels, measured from the upper left corner (U-5435).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    /// Whether it has pixels and all of them are in an area of this size.
    const fn is_inside(self, width: u32, height: u32) -> bool {
        // The sums cannot overflow in 64 bits.
        self.width > 0
            && self.height > 0
            && self.x >= 0
            && self.y >= 0
            && self.x as i64 + self.width as i64 <= width as i64
            && self.y as i64 + self.height as i64 <= height as i64
    }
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

    /// The picture of the display, row by row from the top, as pixel codes. `codes` has the
    /// surface in the same order.
    ///
    /// Every pixel of the destination takes the surface pixel below its centre. Without scaling
    /// that is the same pixel.
    ///
    /// # Errors
    /// The reason why the post cannot be shown. The display is unchanged then.
    pub fn compose(
        &self,
        codes: &[u16],
        display: &mut [u16; DISPLAY_PIXELS],
    ) -> Result<(), PostError> {
        let Self {
            width,
            height,
            source,
            destination,
        } = *self;
        if u64::from(width) * u64::from(height) != codes.len() as u64 {
            return Err(PostError::SurfaceSize);
        }
        if !source.is_inside(width, height) {
            return Err(PostError::Source);
        }
        if !destination.is_inside(DISPLAY_WIDTH, DISPLAY_HEIGHT) {
            return Err(PostError::Destination);
        }
        display.fill(BLACK);
        let mut columns = [0; DISPLAY_WIDTH as usize];
        let columns = &mut columns[..destination.width as usize];
        for (n, column) in (0..).zip(&mut *columns) {
            *column = nearest(n, source.x, source.width, destination.width);
        }
        let rows = display
            .chunks_exact_mut(DISPLAY_WIDTH as usize)
            .skip(offset(destination.y))
            .take(destination.height as usize);
        for (n, row) in (0..).zip(rows) {
            let y = nearest(n, source.y, source.height, destination.height);
            let from = &codes[y * width as usize..][..width as usize];
            let to = &mut row[offset(destination.x)..];
            for (pixel, &column) in to.iter_mut().zip(&*columns) {
                *pixel = from[column];
            }
        }
        Ok(())
    }
}

/// Why a post cannot be shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PostError {
    /// There are more or fewer pixel codes than the surface has pixels.
    SurfaceSize,
    /// The source rectangle is empty or outside the surface.
    Source,
    /// The destination rectangle is empty or outside the display.
    Destination,
}

/// The pixel of a side of `from` pixels, starting at `start`, that lies below the centre of
/// pixel `n` of a side of `to` pixels: `start + floor((n + 1/2) * from / to)`. `start` is not
/// negative.
const fn nearest(n: u32, start: i32, from: u32, to: u32) -> usize {
    let step = (2 * n as u64 + 1) * from as u64 / (2 * to as u64);
    offset(start) + step as usize
}

/// A place that [`Rect::is_inside`] has found not to be negative.
const fn offset(place: i32) -> usize {
    place.unsigned_abs() as usize
}
