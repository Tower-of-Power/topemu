// SPDX-License-Identifier: MPL-2.0
//! # Texture reads
//!
//! ## Overview
//!
//! [`Texture::texel`] gives one texel as a colour of 8 bits per component,
//! [`Texture::sample`] the filtered colour at a texture position. The layout of
//! the formats is in `texture.rs` of `top-pvr2-format`.
//!
//! ## Behaviour and quirks
//!
//! 1. Components with fewer than 8 bits are filled up at the low end: with
//!    their own high bits in a twiddled texture, with zeros in raster order. A
//!    component of one bit is repeated in both. (official \[1] §3.6.3,
//!    confidence high)
//! 2. YUV texels turn into `R = Y + 11/8 V'`, `G = Y - 11/32 U' - 22/32 V'` and
//!    `B = Y + 55/32 U'`, with `U'` and `V'` counted from 128, clamped to 8
//!    bits. (official \[1] §3.6.1.2, confidence high) The fractions are cut off
//!    towards zero, one per component. (confidence low, U-5223)
//! 3. The code book of a compressed texture has 64 bits (8 bytes) per entry in
//!    every format: four texels of 16 bits (2×2 twiddled block), eight of 8
//!    bits or sixteen of 4 bits. Small VQ textures need no separate mode: base
//!    addresses and index offsets wrap modulo the 8 MiB VRAM window.
//!    (official \[1] §3.6.2.2, §3.7.9.3, confidence high)
//! 4. Raster and stride textures ignore the mip-map bit (official \[1] §3.6.4,
//!    confidence high) and the code book bit (\[2], confidence low). A stride
//!    texture takes its line pitch from `TEXT_CONTROL[4:0] * 32` texels while
//!    still using `u_size` and `v_size` for coordinate scaling and wrapping.
//!    A mip-mapped texture is square with `u_size`. (official \[1] §3.6.2.1,
//!    §3.6.4, §8.4.2, confidence high)
//! 5. A position is cut to 1/256 of a texel. With bit 2 of `HALF_OFFSET` texels
//!    are sampled at their centres, which moves the position by almost half a
//!    texel. (official \[1] §8.4.2 for the bit; the arithmetic from \[2],
//!    confidence low, U-5223)
//! 6. Clamping wins over flipping; without both the texture repeats. (official
//!    \[1] §3.7.9.2, confidence high) Neighbours beyond an edge follow the same
//!    rule. (official \[1] §3.4.7.2.2, confidence medium)
//! 7. The four weights of the bilinear filter add up to exactly one, so four
//!    texels of alpha 255 give 255. The document needs that for punch-through
//!    polygons. (§3.4.7.2.2, confidence medium; \[2] loses up to two steps)
//! 8. The trilinear passes act as point sampling without mip maps (including
//!    on raster and stride textures, which ignore the mip-map bit). (official
//!    \[1] §3.6.4, §3.7.9.2, confidence high)
//! 9. Stored levels can be inspected independently of the filter via
//!    [`Texture::level`] and sampled via [`Texture::sample_level`] /
//!    [`Texture::sample_mip`] (hooks for `PVR-17`). The 1×1 level of a YUV
//!    texture holds a single RGB565 word in place of a YUV pair. (official \[1]
//!    §3.6.2.4, confidence high, U-5222 resolved)
//!
//! ## Not implemented
//!
//! - Automatic choice of the mip-map level (`PVR-17`): drawing passes
//!   [`MipSelection::BASE`], using the largest level. Trilinear pass A then
//!   gives the bilinear colour and pass B gives nothing. (U-5239)
//! - The brightness of bump maps: alpha is 255. (U-5239)
//! - Super-sampling, big-endian code books and indices, and the bank bit of
//!   `TEXT_CONTROL`.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!    2 September 1999: §§3.4.7, 3.6.1.2, 3.6.2.1, 3.6.2.2, 3.6.2.4, 3.6.3,
//!    3.6.4, 3.7.9.2, 3.7.9.3, and 8.4.2.
//! 2. `refsw-offline` (`cd4551565257e3f567e9d87f3d518be6b45d05b2`),
//!    `src/refsw_pixel.cpp:72-147`, `src/TexCacheEntry.cpp:104-294`, and
//!    `src/TexConv.h:105-420`. <https://github.com/skmp/refsw-offline>
//! 3. `docs/research/dc/pvr2-rounding-and-sorting.md` (§4.3) and
//!    `docs/unknowns/U-5222-dc-texture-mipmap-offsets-and-reserved-format.md`.

use top_pvr2_format::param::FilterMode;
pub use top_pvr2_format::param::{TextureControl, TspWord};
pub use top_pvr2_format::texture::PixelFormat;
use top_pvr2_format::texture::{
    SIZE, level_start, palette4_index, palette8_index, stride_width, twiddled_index,
    vq_codebook_offset, vq_index_location,
};
use top_pvr2_format::{bit, bits};

use crate::number::Real;
use crate::scene::Snapshot;

/// Alpha, red, green and blue.
pub type Colour = [u8; 4];

/// Mip-map level selection passed to [`Texture::sample_mip`].
///
/// `PVR-17` will compute this per pixel or per polygon from the texture
/// coordinate derivatives, `ISP/TSP.dcalc_ctrl` and `TSP.mipmap_d_adjust`
/// (U-5239). Until those equations are settled, shading passes [`Self::BASE`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MipSelection {
    /// Zero-based mip-map level (`0` = largest, `levels - 1` = 1×1).
    pub level: u32,
    /// Fractional blend weight (`0..=255`) towards `level + 1` for two-pass
    /// trilinear filtering (`PVR-17`, U-5239).
    pub fraction: u8,
}

impl MipSelection {
    /// Largest stored level (`level = 0`, `fraction = 0`).
    pub const BASE: Self = Self {
        level: 0,
        fraction: 0,
    };

    /// Creates a whole-level selection with zero trilinear fraction.
    #[must_use]
    pub const fn exact(level: u32) -> Self {
        Self { level, fraction: 0 }
    }
}

/// Decode a palette RAM word using the current `PAL_RAM_CTRL`.
#[must_use]
pub fn palette_colour(control: u32, entry: u32) -> Colour {
    match control & 3 {
        0 => argb1555(entry, true),
        1 => rgb565(entry, true),
        2 => argb4444(entry, true),
        _ => entry.to_be_bytes(),
    }
}

/// A texture of a primitive.
#[derive(Clone, Copy, Debug)]
pub struct Texture<'a> {
    snapshot: &'a Snapshot<'a>,
    tsp: TspWord,
    control: TextureControl,
    /// Width and height in texels, for the texture coordinates.
    size: [u32; 2],
    layout: Layout,
}

#[derive(Clone, Copy, Debug)]
enum Layout {
    Twiddled {
        /// First texel of the level.
        start: u32,
    },
    Raster {
        /// Texels from one line to the next.
        stride: u32,
    },
}

impl<'a> Texture<'a> {
    #[must_use]
    pub const fn new(snapshot: &'a Snapshot<'a>, tsp: TspWord, control: TextureControl) -> Self {
        let (width, height) = (tsp.u_size(), tsp.v_size());
        let (size, layout) = if control.non_twiddled() && !control.pixel_format().is_palette() {
            let stride = if control.stride_select() {
                stride_width(snapshot.registers.texture_control)
            } else {
                width
            };
            ([width, height], Layout::Raster { stride })
        } else if control.mipmapped() {
            let start = level_start(width.trailing_zeros());
            ([width, width], Layout::Twiddled { start })
        } else {
            ([width, height], Layout::Twiddled { start: 0 })
        };
        Self {
            snapshot,
            tsp,
            control,
            size,
            layout,
        }
    }

    /// Width and height in texels.
    #[must_use]
    pub const fn size(&self) -> [u32; 2] {
        self.size
    }

    /// Distance between rows in texels, absent for twiddled data.
    #[must_use]
    pub const fn stride(&self) -> Option<u32> {
        match self.layout {
            Layout::Raster { stride } => Some(stride),
            Layout::Twiddled { .. } => None,
        }
    }

    /// Whether vector quantisation is active for this texture (quirks 3 and 4).
    #[must_use]
    pub const fn is_vq(&self) -> bool {
        self.stride().is_none() && self.control.vq()
    }

    /// Whether mip-mapping is active for this texture (quirk 4).
    #[must_use]
    pub const fn is_mipmapped(&self) -> bool {
        self.levels() > 1
    }

    /// Whether this texture uses the `TEXT_CONTROL` stride width (quirk 4).
    #[must_use]
    pub const fn is_stride(&self) -> bool {
        self.stride().is_some() && self.control.stride_select()
    }

    /// Number of stored levels, including the full resolution.
    #[must_use]
    pub const fn levels(&self) -> u32 {
        if self.stride().is_none() && self.control.mipmapped() {
            self.tsp.u_size().trailing_zeros() + 1
        } else {
            1
        }
    }

    /// Zero-based index of the currently selected mip-map level (`0` = largest).
    #[must_use]
    pub const fn mip_level(&self) -> u32 {
        if self.is_mipmapped() {
            (self.levels() - 1) - self.size[0].trailing_zeros()
        } else {
            0
        }
    }

    /// Select a stored level for inspection. Zero always selects the largest.
    #[must_use]
    pub const fn level(mut self, level: u32) -> Option<Self> {
        let count = self.levels();
        if level >= count {
            return None;
        }
        if count > 1 {
            let log_side = count - 1 - level;
            self.size = [1 << log_side; 2];
            self.layout = Layout::Twiddled {
                start: level_start(log_side),
            };
        }
        Some(self)
    }

    /// The format stored at the current level (quirk 9).
    #[must_use]
    pub const fn format(&self) -> PixelFormat {
        match self.control.pixel_format() {
            PixelFormat::Yuv422 if self.size[0] == 1 => PixelFormat::Rgb565,
            format => format,
        }
    }

    fn byte(&self, address: u32) -> u32 {
        u32::from(self.snapshot.memory[(address & (SIZE - 1)) as usize])
    }

    /// The stored bits of a texel inside the texture.
    fn stored(&self, x: u32, y: u32) -> u32 {
        let format = self.control.pixel_format();
        let width = format.bits_per_texel();
        let mut address = 8 * self.control.address();
        let index = match self.layout {
            Layout::Raster { stride } => y.wrapping_mul(stride).wrapping_add(x),
            Layout::Twiddled { start } => {
                let [log2_width, log2_height] = self.size.map(u32::trailing_zeros);
                let index = start + twiddled_index(x, y, log2_width, log2_height);
                if self.control.vq() {
                    let (index_offset, sub) = vq_index_location(index, format);
                    let code = self.byte(address.wrapping_add(index_offset));
                    address = address.wrapping_add(vq_codebook_offset(code));
                    sub
                } else {
                    index
                }
            }
        };
        let byte_offset = match width {
            16 => index.wrapping_shl(1),
            8 => index,
            _ => index >> 1,
        };
        let place = address.wrapping_add(byte_offset);
        match width {
            16 => self.byte(place) | self.byte(place.wrapping_add(1)) << 8,
            8 => self.byte(place),
            _ => bits(self.byte(place), 4 * (index & 1), 4),
        }
    }

    /// The texel at a column and row inside the texture.
    #[must_use]
    pub fn texel(&self, x: u32, y: u32) -> Colour {
        self.decode(x, y).1
    }

    /// Raw texels and their unfiltered colours in row order. The raw value
    /// is the code book output for VQ and the bank index for paletted data.
    pub fn texels(&self) -> impl Iterator<Item = (u32, Colour)> + '_ {
        let [width, height] = self.size;
        (0..height).flat_map(move |y| (0..width).map(move |x| self.decode(x, y)))
    }

    fn decode(&self, x: u32, y: u32) -> (u32, Colour) {
        let word = self.stored(x, y);
        let twiddled = matches!(self.layout, Layout::Twiddled { .. });
        let colour = match self.format() {
            PixelFormat::Argb1555 | PixelFormat::Reserved => argb1555(word, twiddled),
            PixelFormat::Rgb565 => rgb565(word, twiddled),
            PixelFormat::Argb4444 => argb4444(word, twiddled),
            PixelFormat::Yuv422 => {
                let other = self.stored(x ^ 1, y);
                let (even, odd) = if bit(x, 0) {
                    (other, word)
                } else {
                    (word, other)
                };
                yuv(word >> 8, even & 0xFF, odd & 0xFF)
            }
            PixelFormat::BumpMap => [0xFF; 4],
            PixelFormat::Palette4 => {
                self.palette(palette4_index(self.control.palette_selector4(), word))
            }
            PixelFormat::Palette8 => {
                self.palette(palette8_index(self.control.palette_selector8(), word))
            }
        };
        (word, colour)
    }

    fn palette(&self, index: u32) -> Colour {
        let entry = self.snapshot.palette[index as usize];
        palette_colour(self.snapshot.registers.palette_control, entry)
    }

    /// The filtered colour at a position in texels of the current level.
    #[must_use]
    pub fn sample(&self, u: Real, v: Real) -> Colour {
        self.sample_mip(u, v, MipSelection::exact(self.mip_level()))
    }

    /// The filtered colour at `(u, v)` (in texels of the current level) sampled
    /// from mip-map `level`, clamped to the stored chain.
    ///
    /// For non-mip-mapped textures `level` is ignored.
    #[must_use]
    pub fn sample_level(&self, u: Real, v: Real, level: u32) -> Colour {
        self.sample_mip(u, v, MipSelection::exact(level))
    }

    /// The filtered colour at `(u, v)` (in texels of the current level) using
    /// an explicit [`MipSelection`] (hook for `PVR-17`; automatic level
    /// calculation and trilinear pass weighting remain open in U-5239).
    #[must_use]
    pub fn sample_mip(&self, u: Real, v: Real, selection: MipSelection) -> Colour {
        if self.is_mipmapped() {
            let target = selection.level.min(self.levels() - 1);
            if target != self.mip_level() {
                let selected = self.level(target).unwrap_or(*self);
                let shift = i32::try_from(self.mip_level()).unwrap_or(0)
                    - i32::try_from(target).unwrap_or(0);
                let scale = Real::power_of_two(shift);
                return selected.sample_current(u * scale, v * scale);
            }
        }
        self.sample_current(u, v)
    }

    fn sample_current(&self, u: Real, v: Real) -> Colour {
        let half = bit(self.snapshot.registers.half_offset, 2);
        let fixed = |position: Real| {
            let scaled = position * Real::from_whole(256);
            let moved = if half {
                scaled - Real::from_whole(127)
            } else {
                scaled
            };
            moved.truncated()
        };
        let (u, v) = (fixed(u), fixed(v));
        let texel = |right: i32, down: i32| {
            let x = place(
                (u >> 8) + right,
                self.size[0],
                self.tsp.clamp_u(),
                self.tsp.flip_u(),
            );
            let y = place(
                (v >> 8) + down,
                self.size[1],
                self.tsp.clamp_v(),
                self.tsp.flip_v(),
            );
            self.texel(x, y)
        };
        let mip_mapped = self.is_mipmapped();
        let mut colour = match self.tsp.filter() {
            FilterMode::Point => texel(0, 0),
            FilterMode::TrilinearA | FilterMode::TrilinearB if !mip_mapped => texel(0, 0),
            FilterMode::Bilinear | FilterMode::TrilinearA => {
                let texels = [texel(0, 0), texel(1, 0), texel(0, 1), texel(1, 1)];
                bilinear(texels, u.rem_euclid(256), v.rem_euclid(256))
            }
            FilterMode::TrilinearB => [0; 4],
        };
        if self.tsp.ignore_texture_alpha() {
            colour[0] = 0xFF;
        }
        colour
    }
}

/// Brings a texel position into the texture (quirk 6).
fn place(position: i32, size: u32, clamp: bool, flip: bool) -> u32 {
    let last = size - 1;
    if clamp {
        return u32::try_from(position).unwrap_or(0).min(last);
    }
    // The size is a power of two, so the sign bits do not matter.
    let position = u32::from_ne_bytes(position.to_ne_bytes());
    if flip && position & size != 0 {
        !position & last
    } else {
        position & last
    }
}

/// Mixes the texels top left, top right, bottom left and bottom right. The
/// weights are 1/256 of a texel.
fn bilinear(texels: [Colour; 4], right: i32, down: i32) -> Colour {
    let (left, up) = (256 - right, 256 - down);
    let weights = [left * up, right * up, left * down, right * down];
    core::array::from_fn(|component| {
        let sum: i32 = texels
            .iter()
            .zip(weights)
            .map(|(texel, weight)| i32::from(texel[component]) * weight)
            .sum();
        clamped(sum >> 16)
    })
}

fn clamped(value: i32) -> u8 {
    u8::try_from(value.clamp(0, 255)).unwrap_or(0xFF)
}

/// A component of `width` bits at bit `low`, as 8 bits (quirk 1).
fn component(word: u32, low: u32, width: u32, repeat: bool) -> u8 {
    let value = bits(word, low, width);
    let value = match width {
        1 => value * 0xFF,
        _ if repeat => value << (8 - width) | value >> (2 * width - 8),
        _ => value << (8 - width),
    };
    value.to_le_bytes()[0]
}

fn argb1555(word: u32, repeat: bool) -> Colour {
    [
        component(word, 15, 1, repeat),
        component(word, 10, 5, repeat),
        component(word, 5, 5, repeat),
        component(word, 0, 5, repeat),
    ]
}

fn rgb565(word: u32, repeat: bool) -> Colour {
    [
        0xFF,
        component(word, 11, 5, repeat),
        component(word, 5, 6, repeat),
        component(word, 0, 5, repeat),
    ]
}

fn argb4444(word: u32, repeat: bool) -> Colour {
    [12, 8, 4, 0].map(|low| component(word, low, 4, repeat))
}

/// Quirk 2.
fn yuv(y: u32, u: u32, v: u32) -> Colour {
    let [y, u, v] = [y, u, v].map(|part| i32::from(part.to_le_bytes()[0]));
    let (u, v) = (u - 128, v - 128);
    [
        0xFF,
        clamped(y + 11 * v / 8),
        clamped(y - (11 * u + 22 * v) / 32),
        clamped(y + 55 * u / 32),
    ]
}
