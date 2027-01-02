// SPDX-License-Identifier: MPL-2.0
//! # Texture reads and filtering
//!
//! ## Overview
//!
//! [`Texture::texel`] gives one texel as a colour of 8 bits per component,
//! [`Texture::sample`] the filtered colour at a texture position, and
//! [`Texture::bump_texel`] / [`Texture::sample_bump`] /
//! [`Texture::sample_mip_with_offset`] evaluate bump-map brightness against
//! per-pixel offset parameters `[K1, K2, K3, Q]`. [`UvJacobian`] and
//! [`MipSelection`] select the active mip-map level and trilinear blend weight
//! from screen-space texture-coordinate derivatives, `ISP/TSP.dcalc_ctrl`, and
//! `TSP.mipmap_d_adjust`. Pure conversion helpers [`yuv_to_rgb`],
//! [`bump_angles`], [`bump_intensity`], and [`bump_colour`] expose the exact
//! software arithmetic. The layout of the formats is in `texture.rs` of
//! `top-pvr2-format`.
//!
//! ## Behaviour and quirks
//!
//! 1. Components with fewer than 8 bits are filled up at the low end: with
//!    their own high bits in a twiddled texture, with zeros in raster order. A
//!    component of one bit is repeated in both. (official \[1] §3.6.3,
//!    confidence high)
//! 2. YUV 4:2:2 texels pair each even column `(2k, y)` (`Y0` in bits 15:8, `U`
//!    in bits 7:0) with its odd neighbour `(2k + 1, y)` (`Y1` in bits 15:8,
//!    `V` in bits 7:0) across raster, stride, twiddled, VQ (one 2×2 twiddled
//!    code-book entry holds `(0,0)`, `(0,1)`, `(1,0)`, `(1,1)`), and
//!    mip-mapped (`2×2..1024×1024`) layouts. Conversion computes
//!    `R = Y + 11/8 V'`, `G = Y - (11 U' + 22 V') / 32`, and
//!    `B = Y + 55/32 U'`, with `U'` and `V'` centred at 128, clamped to
//!    `0..=255` with alpha `255`. (official \[1] §§3.6.1.2, 3.6.2.2, 3.6.2.4,
//!    confidence high) Each chroma correction is truncated toward zero before
//!    adding to `Y`. (confidence low, U-5223)
//! 3. The code book of a compressed texture has 64 bits (8 bytes) per entry in
//!    every format: four texels of 16 bits (2×2 twiddled block), eight of 8
//!    bits or sixteen of 4 bits. Small VQ textures need no separate mode: base
//!    addresses and index offsets wrap modulo the populated VRAM window
//!    (`8 MiB` on Dreamcast, `16 MiB` on NAOMI).
//!    (official \[1] §3.6.2.2, §3.7.9.3, confidence high; NAOMI 16 MiB
//!    single-source \[5], U-5841)
//! 4. Raster and stride textures ignore the mip-map bit (official \[1] §3.6.4,
//!    confidence high) and the code book bit (\[2], confidence low). A stride
//!    texture takes its line pitch from `TEXT_CONTROL[4:0] * 32` texels while
//!    still using `u_size` and `v_size` for coordinate scaling and wrapping.
//!    A mip-mapped texture is square with `u_size`. (official \[1] §3.6.2.1,
//!    §3.6.4, §8.4.2, confidence high)
//! 5. A position is cut to 1/256 of a texel. With bit 2 of `HALF_OFFSET` texels
//!    are sampled at their centres, which moves the position by `-127/256` of a
//!    texel before truncation toward zero. The signed whole part `q >> 8`
//!    selects the base texel and `q.rem_euclid(256)` gives the 8-bit fractional
//!    weight. (official \[1] §8.4.2 for the bit; the arithmetic from \[2],
//!    confidence low, U-5223)
//! 6. Clamping wins over flipping; without both the texture repeats. (official
//!    \[1] §3.7.9.2, confidence high) Neighbours beyond an edge follow the same
//!    rule independently on each axis. (official \[1] §3.4.7.2.2, confidence
//!    medium)
//! 7. The four weights of the bilinear filter `(256 - fx, fx) × (256 - fy, fy)`
//!    add up to exactly `65536` and are summed before shifting right by 16, so
//!    four texels of alpha 255 give 255. The document needs that for
//!    punch-through polygons. (§3.4.7.2.2, confidence medium; \[2] loses up to
//!    four steps by complementing from 255 and shifting each term before
//!    summing, U-5223)
//! 8. The trilinear passes act as point sampling without mip maps (including
//!    on raster and stride textures, which ignore the mip-map bit). (official
//!    \[1] §3.6.4, §3.7.9.2, confidence high)
//! 9. Stored levels can be inspected independently of the filter via
//!    [`Texture::level`] and sampled via [`Texture::sample_level`] /
//!    [`Texture::sample_mip`]. The 1×1 level of a YUV texture holds a single
//!    `RGB565` word in place of a YUV pair. (official \[1] §3.6.2.4, confidence
//!    high, U-5222 resolved)
//! 10. Automatic mip-map level selection computes the squared base-level texel
//!     footprint `D²` per pixel from the perspective-correct UV Jacobian
//!     `[∂u/∂x, ∂u/∂y]` and `[∂v/∂x, ∂v/∂y]`: `|det(J)|` when
//!     `ISP/TSP.dcalc_ctrl = 0` and `max(‖∂/∂x‖², ‖∂/∂y‖²)` when
//!     `ISP/TSP.dcalc_ctrl = 1`, scaled by `(TSP.mipmap_d_adjust / 4)²` in
//!     unsigned 2.2 fixed point (`4` = `1.0`, `0` documented as illegal and
//!     clamped to level `0`). `D_adj <= 1` selects level `0` (`fraction = 0`);
//!     `D_adj >= 2^(levels - 1)` clamps to the 1×1 level (`fraction = 0`);
//!     intermediate values select `level = floor(log2(D_adj))` and linear
//!     8-bit fraction `floor((D_adj / 2^level - 1) * 256)` via exact integer
//!     square root on the binary32 significand. (official \[1] §§3.4.7.1,
//!     3.7.9.1, 3.7.9.2 for `D = 1` at full size, `D = 2` at half size, 2.2
//!     adjust multiplier, and `Dcalc Ctrl`; exact silicon equations and
//!     transition rounding provisional in U-5239 and U-5247)
//! 11. Two-pass trilinear filtering on a mip-mapped texture samples `level`
//!     with bilinear filtering in [`FilterMode::TrilinearA`] weighted by
//!     `(256 - fraction) / 256`, and `(level + 1).min(max_level)` with bilinear
//!     filtering in [`FilterMode::TrilinearB`] weighted by `fraction / 256`
//!     (returning `[0; 4]` when `fraction == 0`). `ignore_texture_alpha`
//!     applies to the bilinear texel before pass weighting so additive two-pass
//!     recombination (`One + One`) preserves opaque alpha (`255`) rather than
//!     doubling it. (official \[1] §§3.4.7.2.3, 3.7.9.2 for two-pass model;
//!     weight precision and stage order provisional in U-5239 and U-5247)
//! 12. Bump-map texels store two 8-bit polar angles in 16 bits: elevation `S`
//!     in bits 15:8 (`0..=255` over `[0, π/2]`, where `255` is a flat surface
//!     normal) and azimuth `R` in bits 7:0 (`0..=255` over `[0, 2π)`), across
//!     twiddled, raster, stride, VQ, and mip-mapped layouts (including `1×1`).
//!     With per-pixel offset parameters `[K1, K2, K3, Q]` (`A, R, G, B`), the
//!     texel outputs RGB `[255, 255, 255]` and alpha
//!     `I = clamp(K1 + K2 * sin(S) + K3 * cos(S) * cos(R - Q), 0, 255)`,
//!     computed deterministically via Q15 integer lookup tables (`S / 255` for
//!     elevation and `(R - Q) mod 256` for azimuth, rounded to nearest).
//!     Bilinear filtering blends the four decoded texel intensities, and
//!     `ignore_texture_alpha` does not overwrite bump-map alpha. Without
//!     offset parameters ([`Texture::texel`] / [`Texture::sample`]), bump maps
//!     return `[255; 4]`. (official \[1] §§3.4.7.3.1, 3.6.1.3 for layout and
//!     equation; single-source \[3] for white RGB and `ignore_texture_alpha`;
//!     silicon LUT precision/quantization and filter ordering in U-5239 and
//!     U-5246)
//!
//! ## Not implemented
//!
//! - `TSP[12]` (`SuperSample` / anisotropic filtering) is decoded in
//!   `top-pvr2-format` and left as a single isotropic lookup pending silicon
//!   tap-geometry confirmation (U-5247).
//! - Big-endian code books and indices, and the bank bit of `TEXT_CONTROL`.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!    2 September 1999: §§3.4.7, 3.4.7.1, 3.4.7.2, 3.4.7.3.1, 3.6.1.2,
//!    3.6.1.3, 3.6.2.1, 3.6.2.2, 3.6.2.4, 3.6.3, 3.6.4, 3.7.9.1, 3.7.9.2,
//!    3.7.9.3, and 8.4.2.
//! 2. `refsw-offline` (`cd4551565257e3f567e9d87f3d518be6b45d05b2`),
//!    `src/refsw_pixel.cpp:72-147`, `src/TexCacheEntry.cpp:104-294`, and
//!    `src/TexConv.h:105-420`. <https://github.com/skmp/refsw-offline>
//! 3. `Flycast` (`6c97987589022eb883dcdc02c02ed69f1c44d247`),
//!    `core/rend/gles/gles.cpp` (`pp_BumpMap` lighting and offset handling),
//!    `core/rend/gles/gldraw.cpp:124-133,214-234` (trilinear bias handling).
//!    <https://github.com/flyinghead/flycast>
//! 4. `docs/research/dc/pvr2-rounding-and-sorting.md` (§4.3),
//!    `docs/unknowns/U-5222-dc-texture-mipmap-offsets-and-reserved-format.md`,
//!    `docs/unknowns/U-5239-dc-pvr2-mip-level-and-bump-equations.md`,
//!    `docs/unknowns/U-5246-dc-pvr2-bump-and-yuv-pipeline-edges.md`, and
//!    `docs/unknowns/U-5247-dc-pvr2-supersample-and-trilinear-edges.md`.
//! 5. `docs/research/naomi/README.md` §§1, 3, `docs/research/naomi/plan.md`
//!    §2.2, and `docs/unknowns/U-5841-naomi-vram-banks.md` (16 MiB CLX2 VRAM
//!    geometry).

pub use top_pvr2_format::param::{FilterMode, TextureControl, TspWord};
pub use top_pvr2_format::texture::PixelFormat;
use top_pvr2_format::texture::{
    level_start, palette4_index, palette8_index, stride_width, twiddled_index, vq_codebook_offset,
    vq_index_location,
};
use top_pvr2_format::{bit, bits};

use crate::cache::{CachedLevel, TextureCache};
use crate::number::Real;
use crate::scene::Snapshot;

/// Alpha, red, green and blue.
pub type Colour = [u8; 4];

/// Screen-space partial derivatives `[∂/∂x, ∂/∂y]` of base-level texel
/// coordinates `(u, v)`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UvJacobian {
    /// `[∂u/∂x, ∂u/∂y]` in base-level texels per screen pixel.
    pub du: [Real; 2],
    /// `[∂v/∂x, ∂v/∂y]` in base-level texels per screen pixel.
    pub dv: [Real; 2],
}

impl UvJacobian {
    /// Squared texel-to-pixel footprint `D²` (quirk 10, U-5239).
    ///
    /// When `exact` is false (`ISP/TSP.dcalc_ctrl = 0`), returns the Jacobian
    /// area `|∂u/∂x · ∂v/∂y − ∂u/∂y · ∂v/∂x|`. When `exact` is true
    /// (`ISP/TSP.dcalc_ctrl = 1`), returns the squared maximum screen-axis
    /// gradient `max((∂u/∂x)² + (∂v/∂x)², (∂u/∂y)² + (∂v/∂y)²)`.
    #[must_use]
    pub fn squared_footprint(self, exact: bool) -> Real {
        let [u_x, u_y] = self.du;
        let [v_x, v_y] = self.dv;
        if exact {
            let step_sq = |a: Real, b: Real| a * a + b * b;
            let along_x = step_sq(u_x, v_x);
            let along_y = step_sq(u_y, v_y);
            if along_x.is_nan() || along_y.is_nan() {
                Real::ZERO
            } else {
                along_x.max(along_y)
            }
        } else {
            (u_x * v_y - u_y * v_x).abs()
        }
    }
}

/// Mip-map level selection passed to [`Texture::sample_mip`].
///
/// Computed per pixel from the perspective-correct texture-coordinate
/// [`UvJacobian`], `ISP/TSP.dcalc_ctrl`, and `TSP.mipmap_d_adjust` (quirk 10,
/// U-5239).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MipSelection {
    /// Zero-based mip-map level (`0` = largest, `levels - 1` = 1×1).
    pub level: u32,
    /// Fractional blend weight (`0..=255`) towards `level + 1` for two-pass
    /// trilinear filtering (quirk 11, U-5239).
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

    /// Selects a mip-map level and trilinear blend fraction from a squared
    /// footprint `D²`, the unsigned 2.2 fixed-point `TSP.mipmap_d_adjust`
    /// (`4` = `1.0`), and the number of stored mip levels (quirk 10, U-5239).
    #[must_use]
    pub fn from_d_squared(d_sq: Real, d_adjust: u32, levels: u32) -> Self {
        let adjust = d_adjust & 0xF;
        if levels <= 1 || adjust == 0 {
            return Self::BASE;
        }
        // `(adjust / 4)² = adjust² / 16` is exact in binary32 for `0..=15`.
        let scale_sq = Real::from_whole(adjust * adjust) * Real::power_of_two(-4);
        let adj_sq = d_sq * scale_sq;
        if adj_sq.is_nan() || adj_sq <= Real::ONE {
            return Self::BASE;
        }
        let max_level = levels - 1;
        let raw = adj_sq.bits();
        let raw_exp = bits(raw, 23, 8);
        if raw_exp == 0xFF {
            return Self::exact(max_level);
        }
        let unbiased = raw_exp - 127;
        let level = unbiased >> 1;
        if level >= max_level {
            return Self::exact(max_level);
        }
        let odd = unbiased & 1;
        let sig = 0x0080_0000_u64 | u64::from(bits(raw, 0, 23));
        // `sig << (9 + odd)` equals `(adj_sq / 2^(2 * level)) * 2^32` in `[2^32, 2^34)`.
        // Its exact integer square root lies in `[65536, 131071]`, giving
        // `D_adj / 2^level - 1` in Q16 fixed point.
        let root = (sig << (9 + odd)).isqrt();
        let frac_q16 = root.saturating_sub(65_536);
        let fraction = u8::try_from(frac_q16 >> 8).unwrap_or(0xFF);
        Self { level, fraction }
    }

    /// Selects a mip-map level and trilinear blend fraction from the
    /// base-level [`UvJacobian`], `ISP/TSP.dcalc_ctrl`, `TSP.mipmap_d_adjust`,
    /// and the number of stored mip levels (quirk 10, U-5239).
    #[must_use]
    pub fn from_jacobian(
        jacobian: UvJacobian,
        dcalc_exact: bool,
        d_adjust: u32,
        levels: u32,
    ) -> Self {
        Self::from_d_squared(jacobian.squared_footprint(dcalc_exact), d_adjust, levels)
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

    pub(crate) const fn control(&self) -> TextureControl {
        self.control
    }

    pub(crate) const fn snapshot(&self) -> &'a Snapshot<'a> {
        self.snapshot
    }

    pub(crate) const fn level_start_texel(&self) -> u32 {
        match self.layout {
            Layout::Twiddled { start } => start,
            Layout::Raster { .. } => 0,
        }
    }

    fn byte(&self, address: u32) -> u32 {
        u32::from(self.snapshot.memory[self.snapshot.geometry().place_wide(address)])
    }

    /// The 16-bit texel at an even address, so both bytes wrap together.
    fn half(&self, address: u32) -> u32 {
        let place = self.snapshot.geometry().place_wide(address);
        let texel = &self.snapshot.memory[place..place + 2];
        u32::from(u16::from_le_bytes([texel[0], texel[1]]))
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
            16 => self.half(place),
            8 => self.byte(place),
            _ => bits(self.byte(place), 4 * (index & 1), 4),
        }
    }

    /// The texel at a column and row inside the texture.
    #[must_use]
    pub fn texel(&self, x: u32, y: u32) -> Colour {
        self.decode(x, y).1
    }

    /// Raw `(S, R)` polar angles of a bump-map texel at `(x, y)` (quirk 12).
    #[must_use]
    pub fn bump_angles(&self, x: u32, y: u32) -> (u8, u8) {
        let [rotation, elevation, ..] = self.stored(x, y).to_le_bytes();
        (elevation, rotation)
    }

    /// Decodes the texel at `(x, y)` with bump-map offset parameters
    /// `[K1, K2, K3, Q]` when the format is [`PixelFormat::BumpMap`]; behaves
    /// like [`Self::texel`] for all other formats (quirk 12).
    #[must_use]
    pub fn bump_texel(&self, x: u32, y: u32, offset: Colour) -> Colour {
        if self.format() == PixelFormat::BumpMap {
            let (elevation, rotation) = self.bump_angles(x, y);
            bump_colour(elevation, rotation, offset)
        } else {
            self.texel(x, y)
        }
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
                yuv_to_rgb(
                    word.to_le_bytes()[1],
                    even.to_le_bytes()[0],
                    odd.to_le_bytes()[0],
                )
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

    /// The filtered colour at a position in texels of the current level,
    /// evaluating bump-map brightness against `[K1, K2, K3, Q]` when the
    /// format is [`PixelFormat::BumpMap`] (quirk 12).
    #[must_use]
    pub fn sample_bump(&self, u: Real, v: Real, offset: Colour) -> Colour {
        self.sample_mip_with_offset(u, v, MipSelection::exact(self.mip_level()), offset)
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
    /// an explicit [`MipSelection`] (quirks 8, 10, and 11).
    #[must_use]
    pub fn sample_mip(&self, u: Real, v: Real, selection: MipSelection) -> Colour {
        self.sample_mip_inner(u, v, selection, None, None)
    }

    /// The filtered colour at `(u, v)` (in texels of the current level) using
    /// an explicit [`MipSelection`] and bump-map offset parameters
    /// `[K1, K2, K3, Q]` (quirks 10, 11, and 12).
    #[must_use]
    pub fn sample_mip_with_offset(
        &self,
        u: Real,
        v: Real,
        selection: MipSelection,
        offset: Colour,
    ) -> Colour {
        self.sample_mip_inner(u, v, selection, Some(offset), None)
    }

    /// Like [`Self::sample`], serving decoded texels through `cache`.
    #[must_use]
    pub fn sample_cached(&self, u: Real, v: Real, cache: &mut TextureCache) -> Colour {
        self.sample_mip_cached(u, v, MipSelection::exact(self.mip_level()), cache)
    }

    /// Like [`Self::sample_bump`], serving decoded bump angles through `cache`.
    #[must_use]
    pub fn sample_bump_cached(
        &self,
        u: Real,
        v: Real,
        offset: Colour,
        cache: &mut TextureCache,
    ) -> Colour {
        self.sample_mip_with_offset_cached(
            u,
            v,
            MipSelection::exact(self.mip_level()),
            offset,
            cache,
        )
    }

    /// Like [`Self::sample_mip`], serving decoded texels through `cache`.
    #[must_use]
    pub fn sample_mip_cached(
        &self,
        u: Real,
        v: Real,
        selection: MipSelection,
        cache: &mut TextureCache,
    ) -> Colour {
        self.sample_mip_inner(u, v, selection, None, Some(cache))
    }

    /// Like [`Self::sample_mip_with_offset`], serving decoded texels through
    /// `cache`.
    #[must_use]
    pub fn sample_mip_with_offset_cached(
        &self,
        u: Real,
        v: Real,
        selection: MipSelection,
        offset: Colour,
        cache: &mut TextureCache,
    ) -> Colour {
        self.sample_mip_inner(u, v, selection, Some(offset), Some(cache))
    }

    pub(crate) fn sample_mip_inner(
        &self,
        u: Real,
        v: Real,
        selection: MipSelection,
        bump_offset: Option<Colour>,
        cache: Option<&mut TextureCache>,
    ) -> Colour {
        let filter = self.tsp.filter();
        if !self.is_mipmapped() {
            // Non-mip-mapped textures (including raster/stride) ignore mip level
            // and treat both trilinear passes as point sampling (quirks 4 and 8).
            return self.sample_level_filtered(
                u,
                v,
                filter == FilterMode::Bilinear,
                bump_offset,
                cache,
            );
        }

        let max_level = self.levels() - 1;
        let (target, weight) = match filter {
            FilterMode::Point | FilterMode::Bilinear => (selection.level.min(max_level), 256),
            FilterMode::TrilinearA => (
                selection.level.min(max_level),
                256 - u32::from(selection.fraction),
            ),
            FilterMode::TrilinearB => {
                let weight = u32::from(selection.fraction);
                if weight == 0 {
                    return [0; 4];
                }
                (selection.level.saturating_add(1).min(max_level), weight)
            }
        };

        let bilinear_mode = filter != FilterMode::Point;
        let colour = if target == self.mip_level() {
            self.sample_level_filtered(u, v, bilinear_mode, bump_offset, cache)
        } else {
            let selected = self.level(target).unwrap_or(*self);
            let shift =
                i32::try_from(self.mip_level()).unwrap_or(0) - i32::try_from(target).unwrap_or(0);
            let scale = Real::power_of_two(shift);
            selected.sample_level_filtered(u * scale, v * scale, bilinear_mode, bump_offset, cache)
        };

        if weight == 256 {
            colour
        } else {
            trilinear_scale(colour, weight)
        }
    }

    fn sample_level_filtered(
        &self,
        u: Real,
        v: Real,
        bilinear_mode: bool,
        bump_offset: Option<Colour>,
        cache: Option<&mut TextureCache>,
    ) -> Colour {
        if let Some(level) = cache.and_then(|tex_cache| tex_cache.get_or_decode(self)) {
            let is_bump = self.format() == PixelFormat::BumpMap;
            self.sample_filtered_with(u, v, bilinear_mode, |x, y| {
                Self::fetch_cached(level, x, y, is_bump, bump_offset)
            })
        } else {
            let repeat = matches!(self.layout, Layout::Twiddled { .. });
            match self.format() {
                PixelFormat::Argb1555 | PixelFormat::Reserved => {
                    self.sample_words(u, v, bilinear_mode, |word| argb1555(word, repeat))
                }
                PixelFormat::Rgb565 => {
                    self.sample_words(u, v, bilinear_mode, |word| rgb565(word, repeat))
                }
                PixelFormat::Argb4444 => {
                    self.sample_words(u, v, bilinear_mode, |word| argb4444(word, repeat))
                }
                _ => self.sample_texels(u, v, bilinear_mode, bump_offset),
            }
        }
    }

    /// The filtered colour, with every texel read on its own.
    fn sample_texels(
        &self,
        u: Real,
        v: Real,
        bilinear_mode: bool,
        bump_offset: Option<Colour>,
    ) -> Colour {
        self.sample_filtered_with(u, v, bilinear_mode, |x, y| match bump_offset {
            Some(offset) => self.bump_texel(x, y, offset),
            None => self.texel(x, y),
        })
    }

    /// Like [`Self::sample_texels`] for a format with 16 bits for each texel,
    /// where `unpack` makes the colour from them alone. The four texels of the
    /// filter share two columns and two rows, so each of these is placed once.
    fn sample_words(
        &self,
        u: Real,
        v: Real,
        bilinear_mode: bool,
        unpack: impl Fn(u32) -> Colour,
    ) -> Colour {
        let address = 8 * self.control.address();
        let start = self.level_start_texel();
        let column = |x| self.column_index(x);
        let row = |y| self.row_index(y);
        if self.is_vq() {
            self.sample_placed_with(u, v, bilinear_mode, column, row, |column, row| {
                let index = start.wrapping_add(column).wrapping_add(row);
                let (code, sub) = vq_index_location(index, PixelFormat::Rgb565);
                let entry = vq_codebook_offset(self.byte(address.wrapping_add(code)));
                unpack(self.half(address.wrapping_add(entry).wrapping_add(2 * sub)))
            })
        } else {
            self.sample_placed_with(u, v, bilinear_mode, column, row, |column, row| {
                let index = start.wrapping_add(column).wrapping_add(row);
                unpack(self.half(address.wrapping_add(index.wrapping_shl(1))))
            })
        }
    }

    /// What a column adds to the index of a texel. In twiddled data a column
    /// and a row have no bit in common, so the index is their sum there too.
    const fn column_index(&self, x: u32) -> u32 {
        match self.layout {
            Layout::Raster { .. } => x,
            Layout::Twiddled { .. } => {
                let [width, height] = self.size;
                twiddled_index(x, 0, width.trailing_zeros(), height.trailing_zeros())
            }
        }
    }

    /// What a row adds to the index of a texel.
    const fn row_index(&self, y: u32) -> u32 {
        match self.layout {
            Layout::Raster { stride } => y.wrapping_mul(stride),
            Layout::Twiddled { .. } => {
                let [width, height] = self.size;
                twiddled_index(0, y, width.trailing_zeros(), height.trailing_zeros())
            }
        }
    }

    fn fetch_cached(
        level: &CachedLevel,
        x: u32,
        y: u32,
        is_bump: bool,
        bump_offset: Option<Colour>,
    ) -> Colour {
        match bump_offset {
            Some(offset) if is_bump => level.bump_texel(x, y, offset),
            _ => level.texel(x, y),
        }
    }

    fn sample_filtered_with(
        &self,
        u: Real,
        v: Real,
        bilinear_mode: bool,
        fetch: impl FnMut(u32, u32) -> Colour,
    ) -> Colour {
        self.sample_placed_with(u, v, bilinear_mode, |x| x, |y| y, fetch)
    }

    /// The filtered colour at a position. `fetch` gets what `column` and `row`
    /// make of the column and the row of a texel.
    fn sample_placed_with(
        &self,
        u: Real,
        v: Real,
        bilinear_mode: bool,
        column: impl Fn(u32) -> u32,
        row: impl Fn(u32) -> u32,
        mut fetch: impl FnMut(u32, u32) -> Colour,
    ) -> Colour {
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
        let is_bump = self.format() == PixelFormat::BumpMap;
        let column = |right: i32| {
            column(place(
                (u >> 8) + right,
                self.size[0],
                self.tsp.clamp_u(),
                self.tsp.flip_u(),
            ))
        };
        let row = |down: i32| {
            row(place(
                (v >> 8) + down,
                self.size[1],
                self.tsp.clamp_v(),
                self.tsp.flip_v(),
            ))
        };
        let (left, top) = (column(0), row(0));
        let mut colour = if bilinear_mode {
            let (right, bottom) = (column(1), row(1));
            let texels = [
                fetch(left, top),
                fetch(right, top),
                fetch(left, bottom),
                fetch(right, bottom),
            ];
            bilinear(texels, u.to_le_bytes()[0], v.to_le_bytes()[0])
        } else {
            fetch(left, top)
        };
        if !is_bump && self.tsp.ignore_texture_alpha() {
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

/// Scales each channel of `colour` by `weight / 256` (`weight` in `0..=256`)
/// for two-pass trilinear filtering (quirk 11).
fn trilinear_scale(colour: Colour, weight: u32) -> Colour {
    colour.map(|channel| {
        let scaled = (u32::from(channel) * weight) >> 8;
        u8::try_from(scaled).unwrap_or(0xFF)
    })
}

/// Mixes the texels top left, top right, bottom left and bottom right. The
/// weights are 1/256 of a texel, from 0 to 255.
fn bilinear(texels: [Colour; 4], right: u8, down: u8) -> Colour {
    let (right, down) = (u64::from(right), u64::from(down));
    let (left, up) = (256 - right, 256 - down);
    let weights = [left * up, right * up, left * down, right * down];
    // Two components share a number, 32 bits apart. The weights add up to
    // 2^16, so a sum has 24 bits and its upper 8 are the component.
    let mut sums = [0; 2];
    for ([alpha, red, green, blue], weight) in texels.into_iter().zip(weights) {
        sums[0] += (u64::from(alpha) | u64::from(green) << 32) * weight;
        sums[1] += (u64::from(red) | u64::from(blue) << 32) * weight;
    }
    let [_, _, alpha, _, _, _, green, _] = sums[0].to_le_bytes();
    let [_, _, red, _, _, _, blue, _] = sums[1].to_le_bytes();
    [alpha, red, green, blue]
}

fn clamped(value: i32) -> u8 {
    u8::try_from(value.clamp(0, 255)).unwrap_or(0xFF)
}

// The three formats below put each component in the upper bits of its byte.
// `repeat` fills the lower bits with the upper ones of the component, and the
// bits stay zero without it (quirk 1).

fn argb1555(word: u32, repeat: bool) -> Colour {
    let upper = (word & 0x7C00) << 9 | (word & 0x03E0) << 6 | (word & 0x001F) << 3;
    let lower = if repeat { upper >> 5 & 0x0007_0707 } else { 0 };
    let alpha = if bit(word, 15) { 0xFF00_0000 } else { 0 };
    (alpha | upper | lower).to_be_bytes()
}

fn rgb565(word: u32, repeat: bool) -> Colour {
    let upper = (word & 0xF800) << 8 | (word & 0x07E0) << 5 | (word & 0x001F) << 3;
    let lower = if repeat {
        upper >> 5 & 0x0007_0007 | upper >> 6 & 0x0000_0300
    } else {
        0
    };
    (0xFF00_0000 | upper | lower).to_be_bytes()
}

fn argb4444(word: u32, repeat: bool) -> Colour {
    let lower = (word & 0xF000) << 12 | (word & 0x0F00) << 8 | (word & 0x00F0) << 4 | word & 0x000F;
    (lower << 4 | if repeat { lower } else { 0 }).to_be_bytes()
}

/// Converts one YUV 4:2:2 sample `(y, u, v)` to opaque ARGB8888 (quirk 2).
#[must_use]
pub fn yuv_to_rgb(y: u8, u: u8, v: u8) -> Colour {
    let y = i32::from(y);
    let u = i32::from(u) - 128;
    let v = i32::from(v) - 128;
    [
        0xFF,
        clamped(y + 11 * v / 8),
        clamped(y - (11 * u + 22 * v) / 32),
        clamped(y + 55 * u / 32),
    ]
}

/// Unpacks the 8-bit polar angles `(S, R)` from a 16-bit bump-map texel word:
/// elevation `S` in bits 15:8 and azimuth `R` in bits 7:0 (quirk 12).
#[must_use]
pub const fn bump_angles(word: u16) -> (u8, u8) {
    let [rotation, elevation] = word.to_le_bytes();
    (elevation, rotation)
}

/// Evaluates the `PowerVR2` bump-map brightness `I` from texel angles
/// `(elevation, rotation)` (`S`, `R`) and offset parameters
/// `[K1, K2, K3, Q]` using deterministic Q15 lookup tables (quirk 12, U-5239).
#[must_use]
pub fn bump_intensity(elevation: u8, rotation: u8, offset: Colour) -> u8 {
    let [k1, k2, k3, azimuth] = offset;
    let sin_elev = i64::from(SIN_ELEV[usize::from(elevation)]);
    let cos_elev = i64::from(SIN_ELEV[usize::from(255 - elevation)]);
    let cos_delta = i64::from(cos_azimuth(rotation.wrapping_sub(azimuth)));
    let sum = (i64::from(k1) << 30)
        + ((i64::from(k2) * sin_elev) << 15)
        + i64::from(k3) * cos_elev * cos_delta;
    if sum <= 0 {
        return 0;
    }
    let rounded = (sum + (1_i64 << 29)) >> 30;
    u8::try_from(rounded).unwrap_or(0xFF)
}

/// Converts a bump-map texel `(elevation, rotation)` and offset parameters
/// `[K1, K2, K3, Q]` to its ARGB8888 texture colour `[I, 255, 255, 255]`
/// (quirk 12).
#[must_use]
pub fn bump_colour(elevation: u8, rotation: u8, offset: Colour) -> Colour {
    [
        bump_intensity(elevation, rotation, offset),
        0xFF,
        0xFF,
        0xFF,
    ]
}

/// `round(sin((pi / 2) * s / 255) * 32768)` for elevation `s` in `0..=255`.
/// `cos` reuses this table in reverse (`255 - s`).
#[rustfmt::skip]
pub const SIN_ELEV: [u16; 256] = [
         0,    202,    404,    606,    807,   1009,   1211,   1413,
      1614,   1816,   2017,   2219,   2420,   2621,   2822,   3023,
      3224,   3425,   3626,   3826,   4027,   4227,   4427,   4627,
      4827,   5026,   5226,   5425,   5624,   5823,   6021,   6219,
      6417,   6615,   6813,   7010,   7207,   7404,   7600,   7797,
      7993,   8188,   8383,   8578,   8773,   8967,   9161,   9355,
      9548,   9741,   9934, 10_126, 10_318, 10_509, 10_700, 10_891,
    11_081, 11_271, 11_460, 11_649, 11_837, 12_025, 12_213, 12_400,
    12_586, 12_773, 12_958, 13_143, 13_328, 13_512, 13_696, 13_879,
    14_061, 14_243, 14_425, 14_606, 14_786, 14_966, 15_145, 15_324,
    15_502, 15_680, 15_857, 16_033, 16_209, 16_384, 16_558, 16_732,
    16_906, 17_078, 17_250, 17_421, 17_592, 17_762, 17_931, 18_100,
    18_268, 18_435, 18_602, 18_767, 18_932, 19_097, 19_261, 19_423,
    19_586, 19_747, 19_908, 20_068, 20_227, 20_385, 20_543, 20_700,
    20_856, 21_011, 21_166, 21_319, 21_472, 21_624, 21_776, 21_926,
    22_076, 22_224, 22_372, 22_519, 22_666, 22_811, 22_955, 23_099,
    23_242, 23_384, 23_525, 23_665, 23_804, 23_942, 24_079, 24_216,
    24_351, 24_486, 24_620, 24_752, 24_884, 25_015, 25_145, 25_274,
    25_402, 25_529, 25_655, 25_780, 25_904, 26_027, 26_149, 26_271,
    26_391, 26_510, 26_628, 26_745, 26_861, 26_976, 27_090, 27_203,
    27_315, 27_426, 27_536, 27_645, 27_753, 27_860, 27_966, 28_070,
    28_174, 28_276, 28_378, 28_478, 28_578, 28_676, 28_773, 28_869,
    28_964, 29_058, 29_151, 29_242, 29_333, 29_422, 29_510, 29_598,
    29_684, 29_769, 29_852, 29_935, 30_017, 30_097, 30_176, 30_254,
    30_331, 30_407, 30_482, 30_555, 30_628, 30_699, 30_769, 30_838,
    30_905, 30_972, 31_037, 31_101, 31_164, 31_226, 31_287, 31_346,
    31_404, 31_461, 31_517, 31_572, 31_625, 31_677, 31_728, 31_778,
    31_827, 31_874, 31_921, 31_966, 32_009, 32_052, 32_093, 32_133,
    32_172, 32_210, 32_247, 32_282, 32_316, 32_349, 32_380, 32_411,
    32_440, 32_468, 32_494, 32_520, 32_544, 32_567, 32_588, 32_609,
    32_628, 32_646, 32_663, 32_679, 32_693, 32_706, 32_718, 32_728,
    32_738, 32_746, 32_752, 32_758, 32_762, 32_766, 32_767, 32_768,
];

/// `round(cos((pi / 2) * i / 64) * 32768)` for quarter-wave azimuth `i` in `0..=64`.
#[rustfmt::skip]
pub const COS_Q64: [u16; 65] = [
    32_768, 32_758, 32_729, 32_679, 32_610, 32_522, 32_413, 32_286,
    32_138, 31_972, 31_786, 31_581, 31_357, 31_114, 30_853, 30_572,
    30_274, 29_957, 29_622, 29_269, 28_899, 28_511, 28_106, 27_684,
    27_246, 26_791, 26_320, 25_833, 25_330, 24_812, 24_279, 23_732,
    23_170, 22_595, 22_006, 21_403, 20_788, 20_160, 19_520, 18_868,
    18_205, 17_531, 16_846, 16_151, 15_447, 14_733, 14_010, 13_279,
    12_540, 11_793, 11_039, 10_279,   9512,   8740,   7962,   7180,
      6393,   5602,   4808,   4011,   3212,   2411,   1608,    804,
         0,
];

/// Signed Q15 cosine of `2 * pi * delta / 256` (`-32768..=32768`).
fn cos_azimuth(delta: u8) -> i32 {
    let index = usize::from(delta);
    match index {
        0..=64 => i32::from(COS_Q64[index]),
        65..=128 => -i32::from(COS_Q64[128 - index]),
        129..=192 => -i32::from(COS_Q64[index - 128]),
        _ => i32::from(COS_Q64[256 - index]),
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;
    use crate::scene::Registers;
    use top_pvr2_format::texture::SIZE;

    /// A component of `width` bits at bit `low`, as 8 bits, one at a time.
    fn component(word: u32, low: u32, width: u32, repeat: bool) -> u8 {
        let value = bits(word, low, width);
        let value = match width {
            1 => value * 0xFF,
            _ if repeat => value << (8 - width) | value >> (2 * width - 8),
            _ => value << (8 - width),
        };
        value.to_le_bytes()[0]
    }

    #[test]
    fn every_word_unpacks_to_its_components() {
        for word in 0..=0xFFFF {
            for repeat in [false, true] {
                let part = |low, width| component(word, low, width, repeat);
                assert_eq!(
                    argb1555(word, repeat),
                    [part(15, 1), part(10, 5), part(5, 5), part(0, 5)],
                    "{word:#06X}"
                );
                assert_eq!(
                    rgb565(word, repeat),
                    [0xFF, part(11, 5), part(5, 6), part(0, 5)],
                    "{word:#06X}"
                );
                assert_eq!(
                    argb4444(word, repeat),
                    [part(12, 4), part(8, 4), part(4, 4), part(0, 4)],
                    "{word:#06X}"
                );
            }
            // A palette entry can have more bits, which have no effect.
            let wide = word | 0xA5C3_0000;
            assert_eq!(argb1555(wide, true), argb1555(word, true));
            assert_eq!(rgb565(wide, true), rgb565(word, true));
            assert_eq!(argb4444(wide, true), argb4444(word, true));
        }
    }

    #[test]
    fn the_filter_weighs_each_component_alone() {
        let sets: [[Colour; 4]; 4] = [
            [[0xFF; 4]; 4],
            [[0; 4], [0xFF; 4], [0xFF; 4], [0; 4]],
            [
                [1, 2, 3, 4],
                [255, 0, 255, 0],
                [0, 255, 0, 255],
                [9, 99, 199, 250],
            ],
            [[255, 1, 0, 254], [0; 4], [128, 127, 64, 63], [255; 4]],
        ];
        for texels in sets {
            for right in 0..=255_u8 {
                for down in 0..=255_u8 {
                    let (across, along) = (u32::from(right), u32::from(down));
                    let weights = [
                        (256 - across) * (256 - along),
                        across * (256 - along),
                        (256 - across) * along,
                        across * along,
                    ];
                    let expected = core::array::from_fn(|n| {
                        let sum: u32 = texels
                            .iter()
                            .zip(weights)
                            .map(|(texel, weight)| u32::from(texel[n]) * weight)
                            .sum();
                        u8::try_from(sum >> 16).expect("a mean of bytes")
                    });
                    assert_eq!(bilinear(texels, right, down), expected);
                }
            }
        }
    }

    /// Compares the two ways to read a texture at positions inside, outside and
    /// on the edges of it, and at some that are not positions.
    fn samples_match(texture: &Texture<'_>) {
        let positions = [
            0.0,
            0.496_093_75,
            0.5,
            3.75,
            8.0,
            31.5,
            -0.01,
            -5.3,
            1000.7,
            -1.0e9,
            1.0e30,
            f32::NAN,
            f32::NEG_INFINITY,
        ]
        .map(|position: f32| Real::from_bits(position.to_bits()));
        for u in positions {
            for v in positions {
                for bilinear_mode in [false, true] {
                    assert_eq!(
                        texture.sample_level_filtered(u, v, bilinear_mode, None, None),
                        texture.sample_texels(u, v, bilinear_mode, None),
                        "{u:?} {v:?} {bilinear_mode} {:?} {:?}",
                        texture.control,
                        texture.layout,
                    );
                }
            }
        }
    }

    #[test]
    fn a_shared_column_and_row_find_the_same_texels() {
        const VQ: u32 = 1 << 30;
        const MIPMAPPED: u32 = 1 << 31;
        const RASTER: u32 = 1 << 26;
        const STRIDE: u32 = 1 << 25;
        let memory: Vec<u8> = (0..SIZE)
            .map(|place| place.wrapping_mul(0x9E37_79B1).to_be_bytes()[0])
            .collect();
        for half_offset in [0, 4] {
            let registers = Registers {
                half_offset,
                texture_control: 3,
                ..Registers::default()
            };
            let snapshot = Snapshot {
                memory: &memory,
                palette: &[0; 1024],
                fog_table: &[0; 128],
                registers,
            };
            // The last address makes the texture go on at the start of memory.
            for address in [0x1235, (SIZE - 64) / 8] {
                for format in 0..8 {
                    for storage in [0, VQ, MIPMAPPED, MIPMAPPED | VQ, RASTER, RASTER | STRIDE] {
                        let control = TextureControl(format << 27 | storage | address);
                        // Clamped, repeated and mirrored, and without alpha.
                        // The sizes are 8 by 8, 16 by 8, 8 by 64 and 32 by 32.
                        for (mode, size) in [(3, 0), (0, 0o10), (0b1_1100, 0o03), (0b0100, 0o22)] {
                            let tsp = TspWord(mode << 15 | size);
                            let texture = Texture::new(&snapshot, tsp, control);
                            for level in 0..texture.levels() {
                                samples_match(&texture.level(level).expect("a stored level"));
                            }
                        }
                    }
                }
            }
        }
    }
}
