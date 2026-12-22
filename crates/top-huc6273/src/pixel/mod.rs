// SPDX-License-Identifier: MPL-2.0

//! Drawing-side interface for Aurora. See the crate specification, quirks 5,
//! 7–8, 10 and 14–23.
//!
//! The front end passes decoded, clipped primitives and unframed command
//! bodies. It owns command and video timing, IRQs, and buffer access fences.
//! Drawing returns a cycle estimate, and image readback goes to a separate
//! output word. The chip owns one texture store shared with both engines.

/// Fractional bits of the signed window coordinates in [`Vertex`].
///
/// This is the emulation interface's precision pending hardware measurements
/// (U-1757).
pub const SUBPIXEL_BITS: u32 = 8;

/// One projected vertex in window coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Vertex {
    /// Signed window X, scaled by 256.
    pub x: i32,
    /// Signed window Y, scaled by 256.
    pub y: i32,
    /// Unsigned depth, larger is nearer.
    pub z: u16,
    /// Intensity in the range 0–63.
    pub i: u16,
    /// Flat color field (low six bits) or palette index, from the last vertex.
    pub c: u16,
    /// Texture X, with the TE offset already applied.
    pub u: u8,
    /// Texture Y, with the TE offset already applied.
    pub v: u8,
}

/// Pixel source handed over by the transformation engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorSource {
    /// Interpolated intensity and flat chroma.
    IntensityColor,
    /// Flat index.
    Indexed,
    /// Texture fetches from the current PE bank.
    Texture,
}

/// Rasterizer controls to use for a primitive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source {
    /// Interpretation of the vertex attributes.
    pub color: ColorSource,
    /// TE mesh bits, or None when MSH disables mesh.
    pub mesh: Option<u16>,
}

/// Decoded image packet. The slice begins immediately after the command
/// header and excludes the terminator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageOp {
    /// Put Image 6/0, a common Z before the rectangle.
    Put,
    /// Put Image 6/1, selected texture bank.
    PutTexture,
    /// Put Image 6/2, a Z after each display word.
    PutWithDepth,
    /// Read Image 7/0, display or Z according to RBSEL.
    Read,
    /// Read Image 7/1, selected texture bank.
    ReadTexture,
    /// Fill A/0, rectangle followed by display and Z.
    Fill,
}

/// Display control register value from host offset 0x2C.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct DisplayControl(pub u16);

impl Default for DisplayControl {
    fn default() -> Self {
        Self(0x1200)
    }
}

/// Estimated scheduling cost in V810 cycles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// Cost of the drawing operation.
    pub cycles: u32,
}

/// Shared texture RAM. Addresses to read/write are absolute texel indices
/// (bank times 65,536, plus X plus 256 times Y). Packed access uses the same
/// address units and combines two consecutive low octets.
pub struct TextureMemory {
    words: Box<[u16]>,
    mask: u16,
}

/// Pixel engine registers, two display buffers and shared Z plane.
///
/// The drawing interface is:
///
/// - `control_write(option: u8, words: &[u16])` and
///   `control_read(option: u8) -> u16`, using the PE selector.
/// - `overlay_write(entry: u8, color: u16)` and
///   `overlay_read(entry: u8) -> u16`, using LUT entries 1–3.
/// - `triangle(&[Vertex; 3], Source, &mut TextureMemory) -> Work` and
///   `line(&[Vertex; 2], Source, &mut TextureMemory) -> Work`.
/// - `image(ImageOp, &[u16], &mut TextureMemory, &mut u16) -> Work`. The
///   final argument receives a read result and is untouched by writes.
/// - `swap(DisplayControl, vsync: bool) -> bool`. Call with false at Hblank
///   or true at Vsync. A true return means the request was serviced. Call
///   `clear_back(&mut TextureMemory) -> Work` for the clear phase.
/// - `scan_out(&mut self, line: u16, x: u16) -> u16`, including hidden clear.
pub struct PixelEngine {
    state: PixelState,
    front_back: [Box<[u16]>; 2],
    z: Box<[u16]>,
}

struct PixelState {
    regs: [u16; 13],
    overlay: [u16; 3],
    front: u8,
    active_display: u16,
    active_pixel: u16,
    active_ic_mask: u16,
}
