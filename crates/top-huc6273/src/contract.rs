// SPDX-License-Identifier: MPL-2.0

//! Drawing-side interface for Aurora. See the crate specification, quirks 5,
//! Value types shared between the Aurora front end and drawing engines.
//! Drawing returns an estimated V810-cycle cost. The front end owns timing.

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
    /// Texture fetches with indexed color.
    IndexedTexture,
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

/// Event at which the memory controller can service a swap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwapTrigger {
    /// Programmed horizontal blank begins.
    Hblank,
    /// External vertical sync begins.
    Vsync,
    /// The frame divider expires.
    FrameSync,
}

/// Live sprite visibility overrides from the miscellaneous host register.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpriteFlags {
    /// GSTD forces visible writes.
    pub force_visible: bool,
    /// FGST forces invisible writes unless GSTD overrides it.
    pub force_ghost: bool,
}

/// Drawing operations used by the command and memory controllers.
///
/// A drawing implementation owns the single texture store used by these
/// operations and host accesses. Drawing costs are measured in V810 cycles.
pub trait Drawing {
    /// Read one texture texel by absolute address.
    fn texture_read(&self, texel: u32) -> u16;
    /// Write one texture texel by absolute address.
    fn texture_write(&mut self, texel: u32, value: u16);
    /// Apply a PE register write.
    fn control_write(&mut self, option: u8, words: &[u16]);
    /// Read a PE register, including the frame swap request.
    fn control_read(&self, option: u8) -> u16;
    /// Apply an overlay entry write.
    fn overlay_write(&mut self, entry: u8, color: u16);
    /// Read an overlay entry.
    fn overlay_read(&self, entry: u8) -> u16;
    /// Draw a clipped triangle.
    fn triangle(&mut self, vertices: &[Vertex; 3], source: Source) -> Work;
    /// Draw a clipped line.
    fn line(&mut self, vertices: &[Vertex; 2], source: Source) -> Work;
    /// Execute an image command and return any readback through `result`.
    fn image(&mut self, op: ImageOp, words: &[u16], result: &mut u16) -> Work;
    /// Service a frame-control request or an automatic frame swap.
    fn swap(&mut self, control: DisplayControl, trigger: SwapTrigger) -> bool;
    /// Read the display control as latched at the last swap.
    fn active_display(&self) -> DisplayControl;
    /// Clear the new back buffer after a swap.
    fn clear_back(&mut self) -> Work;
    /// Latch and start one sprite list.
    fn sprite_start(&mut self, table: u32, count: u16);
    /// Execute the next sprite operation.
    fn sprite_step(&mut self, flags: SpriteFlags) -> Work;
    /// Read the sprite state-machine phase, zero in standby and 6 on done.
    fn sprite_phase(&self) -> u8;
    /// Read whether an enabled sprite is in its drawing phase.
    fn sprite_active_drawing(&self) -> bool;
    /// Read whether a sprite list is in progress.
    fn sprite_busy(&self) -> bool;
    /// Read a live sprite clip register.
    fn clip_read(&self, edge: u8) -> u16;
    /// Write a live sprite clip register.
    fn clip_write(&mut self, edge: u8, value: u16);
    /// Read four sprite collision result nibbles.
    fn collision_read(&self, word: u8) -> u16;
    /// Write four sprite collision result nibbles.
    fn collision_write(&mut self, word: u8, value: u16);
    /// Cancel drawing, retaining programmable registers and volatile memory.
    fn restart(&mut self);
    /// Restore power-on programmable defaults, retaining volatile memory.
    fn reset(&mut self);
    /// Convert one logical display sample for the video encoder.
    fn scan_out(&mut self, line: u16, x: u16) -> u16;
}
