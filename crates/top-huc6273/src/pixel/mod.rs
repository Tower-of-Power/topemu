// SPDX-License-Identifier: MPL-2.0

//! Drawing-side interface for Aurora. See the crate specification, quirks 5,
//! 7–8, 10 and 14–23.
//!
//! The front end passes decoded, clipped primitives and unframed command
//! bodies. It owns command and video timing, IRQs, and buffer access fences.
//! Drawing returns a cycle estimate, and image readback goes to a separate
//! output word. The chip owns one texture store shared with both engines.
//!
//! The crate-level register map and references apply here. Quirk 5 shares
//! packed and unpacked texture storage. Quirks 7–8 define the primitive and
//! image payloads. Quirk 10 defines the PE registers. Quirks 14–16 cover
//! addressing, coverage, depth and color. Quirks 17–21 define video latches,
//! scan-out, clears and their ordering.
//!
//! Pending U-1757 measurements, triangles sample pixel centers with inclusive
//! edges, UVs interpolate affinely in screen space, and lines use inclusive
//! integer endpoints. Intensity arithmetic truncates and saturates to six bits.
//! Fog uses the upper six bits of inverted depth, dither adds the destination's
//! three-bit field, and shadow preserves Z. Hidden clear presents the stored
//! pixel and clears validity after the read (U-1756).

mod color;
mod image;
mod raster;
mod texture;
mod video;

pub use texture::TextureMemory;

use top_state::{MemBlock, MemClass, MemId, StateError, pod_struct};

const SIDE: usize = 256;
const WORDS: usize = SIDE * SIDE;
const WIDTH_WIDE: u16 = 320;
const HEIGHT_WIDE: u16 = 200;
const HEIGHT_NARROW: u16 = 240;
const FLAG_VALID: u16 = 0x3000;
const COLOR: u16 = 0x0fff;

const TEXTURE_BANK: usize = 0;
const TARGET: usize = 1;
const DRAW_MASK: usize = 2;
const PIXEL_CONTROL: usize = 3;
const CLEAR_Z: usize = 4;
const FRAME: usize = 5;
const CLEAR_COLOR: usize = 6;
const IC_MASK: usize = 7;
const FLASH: usize = 8;
const COPY_BANK: usize = 9;
const CLEAR_MASK: usize = 10;
const COPY_X: usize = 11;
const COPY_Y: usize = 12;

const C12M: u16 = 1 << 10;
const WDM: u16 = 1 << 11;
const OLEN: u16 = 1 << 8;
const LATCHED_PIXEL: u16 = C12M | WDM | OLEN;
const SWP: u16 = 1;
const SWV: u16 = 1 << 3;
const Z_WRITE: u16 = 1 << 2;
const DISPLAY_WRITE: u16 = 1 << 1;
const READ_Z: u16 = 1;
const FRAME_IDS: [MemId; 2] = [
    MemId {
        path: *b"AURA",
        key: 2,
    },
    MemId {
        path: *b"AURA",
        key: 3,
    },
];
const Z_ID: MemId = MemId {
    path: *b"AURA",
    key: 4,
};
const WRITE_BITS: [u16; 13] = [
    0x001f, 0x0007, 0xffff, 0xff7f, 0xffff, 0x000f, 0xffff, 0x0fff, 0x0fff, 0x031f, 0xffff, 0xe1ff,
    0xa0ff,
];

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
    /// Texel intensity multiplier of a lit vertex, 32768 for one. Zero means
    /// the vertex is unlit and `i` modulates the texel instead.
    pub light: u16,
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
    /// I-C texture fetches from the current PE bank.
    Texture,
    /// Indexed texture fetches from the current PE bank.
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

/// Event that can service a display swap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwapTrigger {
    /// A software request with SWV clear.
    Hblank,
    /// A software request with SWV set.
    Vsync,
    /// An automatic frame-sync event, independent of SWP.
    FrameSync,
}

/// Estimated scheduling cost in V810 cycles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// Cost of the drawing operation.
    pub cycles: u32,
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
/// - `swap(DisplayControl, SwapTrigger) -> bool`. A true return means the
///   request was serviced. Call
///   `clear_back(&mut TextureMemory) -> Work` for the clear phase.
/// - `scan_out(&mut self, line: u16, x: u16) -> u16`, including hidden clear.
pub struct PixelEngine {
    state: PixelState,
    front_back: [MemBlock; 2],
    z: MemBlock,
}

/// Pixel-side scalar continuation. Its memory blocks are serialized separately.
#[derive(Clone, Copy)]
pub struct PixelState {
    regs: [u16; 13],
    overlay: [u16; 3],
    front: u8,
    active_display: u16,
    active_pixel: u16,
    active_ic_mask: u16,
}

pod_struct!(PixelState {
    1 => regs: [u16; 13],
    2 => overlay: [u16; 3],
    3 => front: u8 => 0..2,
    4 => active_display: u16,
    5 => active_pixel: u16,
    6 => active_ic_mask: u16,
});

impl PixelState {
    const COLD: Self = Self {
        regs: [
            0, 0x0006, 0xffff, 0x0200, 0, 0x000c, 0, 0x0e3f, 0, 0, 0xffff, 0, 0,
        ],
        overlay: [0; 3],
        front: 0,
        active_display: 0x1200,
        active_pixel: 0,
        active_ic_mask: 0x0e3f,
    };

    /// # Errors
    /// Rejects inconsistent register or buffer state.
    pub fn validate(&self) -> Result<(), StateError> {
        if self.front > 1
            || self.active_pixel & !LATCHED_PIXEL != 0
            || self.active_ic_mask & !COLOR != 0
            || self.active_display & 0x0040 != 0
            || self
                .regs
                .iter()
                .zip(WRITE_BITS)
                .any(|(&reg, mask)| reg & !mask != 0)
            || self.overlay.iter().any(|&entry| entry & !COLOR != 0)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

impl Default for PixelState {
    fn default() -> Self {
        Self::COLD
    }
}

impl Default for PixelEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl PixelEngine {
    /// Allocates both display buffers and the shared Z plane.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: PixelState::COLD,
            front_back: FRAME_IDS.map(|id| MemBlock::new(id, MemClass::Volatile, WORDS * 2)),
            z: MemBlock::new(Z_ID, MemClass::Volatile, WORDS * 2),
        }
    }

    /// Restores register defaults and discards a pending swap.
    pub fn reset(&mut self) {
        self.state = PixelState::COLD;
    }

    /// Cancels pending PE work while preserving programmable registers.
    pub fn restart(&mut self) {
        self.state.regs[FRAME] &= !SWP;
    }

    /// Current scalar continuation.
    #[must_use]
    pub const fn state(&self) -> &PixelState {
        &self.state
    }

    /// Restores the PE registers and live display latches.
    ///
    /// # Errors
    /// Returns an error if a scalar is out of range.
    pub fn load_state(&mut self, state: PixelState) -> Result<(), StateError> {
        state.validate()?;
        self.state = state;
        Ok(())
    }

    /// Both display blocks followed by the shared Z block, in state-ID order.
    #[must_use]
    pub const fn memory(&self) -> [&MemBlock; 3] {
        [&self.front_back[0], &self.front_back[1], &self.z]
    }

    /// Mutable blocks for the state visitor.
    #[must_use]
    pub const fn memory_mut(&mut self) -> [&mut MemBlock; 3] {
        let [zero, one] = &mut self.front_back;
        [zero, one, &mut self.z]
    }

    /// Applies a PE register packet. The caller handles the PES strobe and
    /// frame-control fencing.
    pub fn control_write(&mut self, option: u8, words: &[u16]) {
        let index = usize::from(option);
        if let (Some(reg), [word]) = (self.state.regs.get_mut(index), words) {
            *reg = word & WRITE_BITS[index];
        }
    }

    /// Reads a PE register. PES is a write-only strobe.
    #[must_use]
    pub fn control_read(&self, option: u8) -> u16 {
        self.state
            .regs
            .get(usize::from(option))
            .copied()
            .unwrap_or(0)
    }

    /// Writes overlay entry 1, 2 or 3. Entry zero is transparent.
    pub fn overlay_write(&mut self, entry: u8, color: u16) {
        if let Some(slot) = self
            .state
            .overlay
            .get_mut(usize::from(entry.wrapping_sub(1)))
        {
            *slot = color & COLOR;
        }
    }

    /// Reads an overlay LUT entry.
    #[must_use]
    pub fn overlay_read(&self, entry: u8) -> u16 {
        self.state
            .overlay
            .get(usize::from(entry.wrapping_sub(1)))
            .copied()
            .unwrap_or(0)
    }

    pub(crate) const fn clear_z(&self) -> u16 {
        self.state.regs[CLEAR_Z]
    }

    fn back(&self) -> &MemBlock {
        &self.front_back[usize::from(self.state.front ^ 1)]
    }

    fn back_mut(&mut self) -> &mut MemBlock {
        &mut self.front_back[usize::from(self.state.front ^ 1)]
    }

    fn write_planes(&mut self, at: usize, color: u16, z: Option<u16>) {
        let target = self.state.regs[TARGET];
        if target & DISPLAY_WRITE != 0 {
            let mask = self.state.regs[DRAW_MASK];
            let stored = memory_word(self.back(), at);
            let _ = self.back_mut().set16w(at, masked(stored, color, mask));
        }
        if let Some(depth) = z.filter(|_| target & Z_WRITE != 0) {
            let _ = self.z.set16w(at, depth);
        }
    }

    fn depth_at(&self, at: usize, stored: u16) -> u16 {
        if self.hidden_clear() && stored & FLAG_VALID == 0 {
            self.clear_z()
        } else {
            memory_word(&self.z, at)
        }
    }

    pub(crate) fn sprite_pixel(
        &mut self,
        coord: [u16; 2],
        texel: u16,
        depth: u16,
        attributes: u16,
        visible: bool,
    ) -> u16 {
        let Some(at) = display_address(coord[0], coord[1]) else {
            return 0;
        };
        let stored = memory_word(self.back(), at);
        if attributes & 0x2000 != 0 && depth < self.depth_at(at, stored) {
            return 0;
        }
        let collision = if attributes & 0x8000 != 0 {
            (stored >> 12) & attributes & 0xf
        } else {
            0
        };
        let mut color = stored | ((attributes & 0x00f0) << 8);
        if visible {
            color = masked(color, self.texture_color(texel), COLOR);
        }
        if color != stored {
            let _ = self.back_mut().set16w(at, color);
        }
        if attributes & 0x1000 != 0 {
            let _ = self.z.set16w(at, depth);
        }
        collision
    }
}

fn memory_word(memory: &MemBlock, word: usize) -> u16 {
    let byte = word * 2;
    let bytes = memory.bytes();
    u16::from_be_bytes([bytes[byte], bytes[byte + 1]])
}

const fn masked(old: u16, new: u16, mask: u16) -> u16 {
    (old & !mask) | (new & mask)
}

fn display_address(x: u16, y: u16) -> Option<usize> {
    let (x, y) = match x {
        0..=255 => (x, y),
        256..=319 => (x - 256 + 64 * (y & 3), 200 + (y >> 2)),
        _ => return None,
    };
    (usize::from(y) < SIDE).then(|| usize::from(x) + usize::from(y) * SIDE)
}
