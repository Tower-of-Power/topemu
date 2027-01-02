// SPDX-License-Identifier: MPL-2.0
//! # Shading stage
//!
//! ## Overview
//!
//! After the depth stage every pixel of a tile has the tag of its primitive.
//! The texture and shading processor then gives it a colour (official \[1]
//! §3.3, confidence high), in this order:
//!
//! 1. base and offset colour, and the texture position, from planes like that
//!    of the depth;
//! 2. the texture colour, from `texture.rs`;
//! 3. the shading instruction, which joins the three;
//! 4. colour clamp and fog;
//! 5. the blend unit, which writes one of two accumulation buffers.
//!
//! [`Shader`] does the first four for one primitive, [`blend`] the last one,
//! and [`Tile::shade`] all of them for the tags of a tile.
//!
//! ## Behaviour and quirks
//!
//! 1. Colours and texture positions are linear in space. Their planes hold the
//!    value times 1/W, and the result is divided by the 1/W of the pixel.
//!    (official \[1] §3.1.1.2 for the texture position; the colours from \[2],
//!    confidence medium)
//! 2. Bit 1 of `HALF_OFFSET` selects the centre of the pixel for this stage.
//!    (official \[1] §8.4.2, confidence high)
//! 3. An interpolated component is rounded to the nearest whole number. Cutting
//!    it off, as \[2] does, would darken a polygon whose corners have the same
//!    colour. (confidence low, U-5223)
//! 4. A flat polygon has the colours of its third vertex. (official \[1]
//!    §3.7.9.1, confidence high)
//! 5. A factor of 255 is exactly one and 0 is nothing: 255 is called 1.0
//!    throughout \[1]. Here a factor `f` stands for `f + (f >> 7)` parts of 256,
//!    so that `f` and `255 - f` always add up to one. \[2] uses `f` parts of 256.
//!    (confidence low, U-5223)
//! 6. Without the "use alpha" bit the alpha of the base colour is 255. (official
//!    \[1] §3.7.9.2, confidence high)
//! 7. The shading instruction does not apply without a texture. (official \[1]
//!    §3.7.9.2, confidence high) The offset colour is added with saturation.
//!    (\[2], confidence medium)
//! 8. In area 1 of a modifier volume a polygon uses its second set of
//!    parameters. In intensity volume mode it uses its only set, with base and
//!    offset colour multiplied by the scale factor of `FPU_SHAD_SCALE` over 256.
//!    (official \[1] §3.4.5.2, §8.4.2, confidence high) That includes the alpha
//!    of the base colour but not that of the offset colour. (\[2], confidence
//!    low)
//! 9. The colour clamp covers all four components and comes before the fog.
//!    (official \[1] §3.7.9.2, §8.4.2, confidence high)
//! 10. Fog by table: 1/W times `FOG_DENSITY`, held between 1 and just below 256,
//!     gives the entry from the low three bits of its exponent and the high four
//!     of its mantissa. The next eight bits mix the two halves of the entry.
//!     (official \[1] §3.4.8.1; the mix from \[2], confidence medium)
//! 11. In mode 2 the colour becomes the fog colour and alpha the coefficient.
//!     (official \[1] §3.4.8.1, confidence high)
//! 12. Fog by vertex uses the alpha of the offset colour, and nothing without
//!     one. (official \[1] §3.4.8.2, confidence high)
//! 13. The blend unit adds source and destination, each times its factor, and
//!     clamps the sum. (official \[1] §3.7.9.2, confidence high)
//! 14. When the secondary buffer is the source, the colour of the polygon does
//!     not count at all. (official \[1] §3.7.9.2, confidence high)
//! 15. A visible punch-through pixel has alpha 255. (official \[1] §3.4.3,
//!     confidence high)
//! 16. When a primitive's texture has [`PixelFormat::BumpMap`], its offset
//!     colour carries the bump-lighting parameters `[K1, K2, K3, Q]` instead
//!     of a specular RGB term and vertex fog factor. The offset parameters are
//!     passed unscaled by `FPU_SHAD_SCALE` into the bump-map sampler (or zeroed
//!     when the offset bit is clear), specular RGB addition is suppressed, and
//!     per-vertex fog is skipped. Table fog, colour clamping, and blending
//!     proceed normally on the resulting shaded colour. (official \[1]
//!     §3.4.7.3.1 for offset repurposing; single-source \[3] for offset/fog
//!     suppression; U-5239, U-5246)
//! 17. For mip-mapped textures, the shading stage derives per-pixel
//!     perspective-correct UV partial derivatives `(∂u/∂x, ∂u/∂y, ∂v/∂x, ∂v/∂y)`
//!     from the `u/W`, `v/W`, and `1/W` plane equations via the quotient rule
//!     `(plane.d - coord * depth.d) / depth` and passes the resulting
//!     [`MipSelection`] (controlled by `ISP/TSP.dcalc_ctrl` and
//!     `TSP.mipmap_d_adjust`) into texture sampling. Non-mip-mapped textures
//!     keep [`MipSelection::BASE`]. (official \[1] §§3.4.7.1, 3.7.9.1,
//!     3.7.9.2; provisional silicon equations in U-5239, U-5247)
//!
//! ## Known unknowns
//!
//! U-5223 (the chip's own precision), U-5239 (mip-map level and bump-map
//! precision), U-5246 (bump-map `FPU_SHAD_SCALE`, `ignore_texture_alpha`, and
//! filter ordering), and U-5247 (`SuperSample`, `mipmap_d_adjust = 0`, and
//! trilinear pass weighting edges).
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*.
//! 2. `refsw-offline`, `src/refsw_pixel.cpp` and `src/refsw_tile.h`.
//!    <https://github.com/skmp/refsw-offline>
//! 3. `Flycast` (`6c97987589022eb883dcdc02c02ed69f1c44d247`),
//!    `core/rend/gles/gles.cpp` (`pp_BumpMap` offset and vertex-fog rules).
//!    <https://github.com/flyinghead/flycast>

use top_pvr2_format::bits;
use top_pvr2_format::param::{BlendFactor, FogMode, ShadeMode, TspWord};
use top_pvr2_format::region::TILE_PIXELS;

use crate::cache::TextureCache;
use crate::isp::{PIXELS, Tile};
use crate::number::Real;
use crate::params::{Primitive, Tag};
use crate::scene::{Registers, Snapshot};
use crate::setup::Plane;
use crate::texture::{Colour, MipSelection, PixelFormat, Texture, UvJacobian};

/// The two accumulation buffers at one pixel: primary, then secondary.
pub type Accumulators = [Colour; 2];

/// `value` times `factor`, in 1/256 (quirk 5).
fn scaled(value: u8, factor: u8) -> u32 {
    let factor = u32::from(factor);
    u32::from(value) * (factor + (factor >> 7))
}

/// The lowest 8 bits of a value that fits, or 255.
fn saturated(value: u32) -> u8 {
    u8::try_from(value).unwrap_or(0xFF)
}

/// `one` where `factor` is 255 and `other` where it is 0.
fn mix(one: u8, other: u8, factor: u8) -> u8 {
    saturated((scaled(one, factor) + scaled(other, !factor)) >> 8)
}

/// [`mix`] for every component.
fn mixed(one: Colour, other: Colour, factor: u8) -> Colour {
    const EVEN: u32 = 0x00FF_00FF;
    // The two factors of `mix` add up to 256, so a component needs 16 bits and
    // two of them share a number.
    let share = scaled(1, factor);
    let sum = |one: u32, other: u32| one * share + other * (256 - share);
    let [one, other] = [one, other].map(u32::from_be_bytes);
    let low = (sum(one & EVEN, other & EVEN) >> 8) & EVEN;
    let high = sum((one >> 8) & EVEN, (other >> 8) & EVEN) & !EVEN;
    (high | low).to_be_bytes()
}

fn product(value: u8, factor: u8) -> u8 {
    saturated(scaled(value, factor) >> 8)
}

/// A colour over a primitive.
#[derive(Clone, Copy, Debug)]
enum Shades {
    Flat(Colour),
    Planes(ColourPlanes),
}

/// One plane for every component times 1/W.
#[derive(Clone, Copy, Debug)]
struct ColourPlanes {
    dx: [Real; 4],
    dy: [Real; 4],
    origin: [Real; 4],
}

impl ColourPlanes {
    fn through(corners: [[Real; 2]; 3], depths: [Real; 3], colours: [Colour; 3]) -> Self {
        let planes: [Plane; 4] = core::array::from_fn(|component| {
            let value = |n: usize| Real::from_whole(u32::from(colours[n][component])) * depths[n];
            Plane::through(corners, [value(0), value(1), value(2)])
        });
        Self {
            dx: planes.map(|plane| plane.dx),
            dy: planes.map(|plane| plane.dy),
            origin: planes.map(|plane| plane.origin),
        }
    }

    /// The nearest colour. Each step takes all components, which lets the
    /// compiler work on them together.
    fn at(&self, [x, y]: [Real; 2], depth: Real) -> Colour {
        let largest = Real::from_whole(255);
        let values: [Real; 4] =
            core::array::from_fn(|n| self.dx[n] * x + self.dy[n] * y + self.origin[n]);
        let rounded = values.map(|value| value / depth + Real::HALF);
        // What is not a number compares as unequal and becomes 0 here.
        let inside = rounded.map(|value| Real::ZERO.max(value).min(largest));
        inside.map(|value| value.truncated().to_le_bytes()[0])
    }
}

impl Shades {
    fn new(corners: [[Real; 2]; 3], depths: [Real; 3], colours: [u32; 3], gouraud: bool) -> Self {
        if !gouraud {
            return Self::Flat(colours[2].to_be_bytes());
        }
        // A component that is 0 at every corner is 0, or not a number, in all of
        // the steps, and both give 0 for any depth.
        if colours == [0; 3] {
            return Self::Flat([0; 4]);
        }
        Self::Planes(ColourPlanes::through(
            corners,
            depths,
            colours.map(u32::to_be_bytes),
        ))
    }

    fn at(&self, point: [Real; 2], depth: Real) -> Colour {
        match self {
            Self::Flat(colour) => *colour,
            Self::Planes(planes) => planes.at(point, depth),
        }
    }
}

/// What a primitive needs in one area of a modifier volume.
#[derive(Clone, Copy, Debug)]
struct Area<'a> {
    tsp: TspWord,
    /// The texture and its position in texels times 1/W.
    texture: Option<(Texture<'a>, [Plane; 2])>,
    base: Shades,
    offset: Option<Shades>,
    /// Factor for the colours, in 1/256.
    intensity: u32,
}

/// Gives colours to the pixels of one primitive.
#[derive(Clone, Copy, Debug)]
pub struct Shader<'a> {
    snapshot: &'a Snapshot<'a>,
    depth: Plane,
    areas: [Area<'a>; 2],
    /// Where a pixel is sampled.
    sample: [Real; 2],
    /// `ISP/TSP.dcalc_ctrl`: accurate mip-map `D` equation for oblique polygons.
    dcalc_exact: bool,
    fog_density: Real,
}

impl<'a> Shader<'a> {
    /// Prepares `primitive` for the tile whose corner is at pixel `tile`.
    #[must_use]
    pub fn new(snapshot: &'a Snapshot<'a>, primitive: &Primitive, tile: [u32; 2]) -> Self {
        let registers = &snapshot.registers;
        let [a, b, c, _] = primitive.corners(tile);
        let corners = [a, b, c];
        let [v0, v1, v2, _] = primitive.vertices;
        let vertices = [v0, v1, v2];
        let depths = vertices.map(|vertex| vertex.position[2]);
        let isp = primitive.material.isp;
        let area = |n: usize| {
            let sets = vertices.map(|vertex| vertex.areas[n]);
            let tsp = primitive.material.tsp[n];
            let texture = isp.texture().then(|| {
                let texture = Texture::new(snapshot, tsp, primitive.material.texture[n]);
                let plane = |axis: usize| {
                    let size = Real::from_whole(texture.size()[axis]);
                    let value = |n: usize| sets[n].uv[axis] * size * depths[n];
                    Plane::through(corners, [value(0), value(1), value(2)])
                };
                (texture, [plane(0), plane(1)])
            });
            let shades = |colours: [u32; 3]| Shades::new(corners, depths, colours, isp.gouraud());
            Area {
                tsp,
                texture,
                base: shades(sets.map(|set| set.base)),
                offset: (isp.texture() && isp.offset()).then(|| shades(sets.map(|set| set.offset))),
                intensity: if n == 1 { registers.intensity() } else { 256 },
            }
        };
        let first = area(0);
        Self {
            snapshot,
            depth: Plane::through(corners, depths),
            // Area 1 is the same for a polygon that ignores modifier volumes.
            areas: [first, if primitive.shadow { area(1) } else { first }],
            sample: registers.shading_sample(),
            dcalc_exact: isp.dcalc_ctrl(),
            fog_density: registers.fog_density(),
        }
    }

    fn point(&self, column: u32, row: u32) -> [Real; 2] {
        [
            Real::from_whole(column) + self.sample[0],
            Real::from_whole(row) + self.sample[1],
        ]
    }

    /// Mip-map level and trilinear blend weight selected at a pixel of the
    /// tile, or `None` when the primitive is untextured (quirk 17).
    #[must_use]
    pub fn mip_selection(&self, column: u32, row: u32, inside: bool) -> Option<MipSelection> {
        let area = &self.areas[usize::from(inside)];
        let (texture, position) = area.texture.as_ref()?;
        if !texture.is_mipmapped() {
            return Some(MipSelection::BASE);
        }
        let point = self.point(column, row);
        let depth = self.depth.at(point[0], point[1]);
        let uv = position.map(|plane| plane.at(point[0], point[1]) / depth);
        let jacobian = uv_jacobian(*position, self.depth, uv, depth);
        Some(MipSelection::from_jacobian(
            jacobian,
            self.dcalc_exact,
            area.tsp.mipmap_d_adjust(),
            texture.levels(),
        ))
    }

    /// Colour of a pixel of the tile, before the blend unit. `inside` selects
    /// area 1. The second part is the instruction word for [`blend`].
    #[must_use]
    pub fn pixel(&self, column: u32, row: u32, inside: bool) -> (Colour, TspWord) {
        self.pixel_with_cache(column, row, inside, None)
    }

    /// Like [`Self::pixel`], serving decoded texture levels through `cache`.
    #[must_use]
    pub fn pixel_cached(
        &self,
        column: u32,
        row: u32,
        inside: bool,
        cache: &mut TextureCache,
    ) -> (Colour, TspWord) {
        self.pixel_with_cache(column, row, inside, Some(cache))
    }

    pub(crate) fn pixel_with_cache(
        &self,
        column: u32,
        row: u32,
        inside: bool,
        cache: Option<&mut TextureCache>,
    ) -> (Colour, TspWord) {
        let area = &self.areas[usize::from(inside)];
        let point = self.point(column, row);
        let depth = self.depth.at(point[0], point[1]);
        let darker = |colour: Colour| match area.intensity {
            256 => colour,
            intensity => colour.map(|part| saturated((u32::from(part) * intensity) >> 8)),
        };
        let is_bump = area
            .texture
            .is_some_and(|(texture, _)| texture.format() == PixelFormat::BumpMap);

        let mut base = darker(area.base.at(point, depth));
        if !area.tsp.use_alpha() {
            base[0] = 0xFF;
        }
        let offset = area.offset.map(|shades| {
            let colour = shades.at(point, depth);
            if is_bump {
                colour
            } else {
                let [_, red, green, blue] = darker(colour);
                [colour[0], red, green, blue]
            }
        });
        let colour = match &area.texture {
            None => base,
            Some((texture, position)) => {
                let [u, v] = position.map(|plane| plane.at(point[0], point[1]) / depth);
                let selection = if texture.is_mipmapped() {
                    let jacobian = uv_jacobian(*position, self.depth, [u, v], depth);
                    MipSelection::from_jacobian(
                        jacobian,
                        self.dcalc_exact,
                        area.tsp.mipmap_d_adjust(),
                        texture.levels(),
                    )
                } else {
                    MipSelection::BASE
                };
                let (texel, specular) = if is_bump {
                    let bump_offset = offset.unwrap_or_default();
                    (
                        texture.sample_mip_inner(u, v, selection, Some(bump_offset), cache),
                        [0; 4],
                    )
                } else {
                    (
                        texture.sample_mip_inner(u, v, selection, None, cache),
                        offset.unwrap_or_default(),
                    )
                };
                combine(area.tsp.shade(), base, texel, specular)
            }
        };
        let registers = &self.snapshot.registers;
        let colour = if area.tsp.colour_clamp() {
            let (low, high) = (
                registers.clamp_min.to_be_bytes(),
                registers.clamp_max.to_be_bytes(),
            );
            // The lower limit wins when they are the wrong way round.
            core::array::from_fn(|n| colour[n].min(high[n]).max(low[n]))
        } else {
            colour
        };
        let alpha = if is_bump {
            None
        } else {
            offset.map(|offset| offset[0])
        };
        (self.fog(area.tsp.fog(), colour, depth, alpha), area.tsp)
    }

    fn fog(&self, mode: FogMode, colour: Colour, depth: Real, offset_alpha: Option<u8>) -> Colour {
        let registers = &self.snapshot.registers;
        let towards = |fog: u32, factor: u8| {
            let [_, red, green, blue] = mixed(fog.to_be_bytes(), colour, factor);
            [colour[0], red, green, blue]
        };
        let from_table = || self.snapshot.fog_with(self.fog_density, depth);
        match (mode, offset_alpha) {
            (FogMode::NoFog, _) | (FogMode::PerVertex, None) => colour,
            (FogMode::PerVertex, Some(alpha)) => towards(registers.fog_vertex_colour, alpha),
            (FogMode::LookUpTable, _) => towards(registers.fog_table_colour, from_table()),
            (FogMode::LookUpTable2, _) => {
                let [_, red, green, blue] = registers.fog_table_colour.to_be_bytes();
                [from_table(), red, green, blue]
            }
        }
    }
}

/// Perspective-correct partial derivatives of `(u, v) = (U / Z, V / Z)` at
/// a pixel with evaluated coordinates `uv` and reciprocal depth `depth`
/// (quirk 17).
fn uv_jacobian(position: [Plane; 2], depth_plane: Plane, uv: [Real; 2], depth: Real) -> UvJacobian {
    if depth == Real::ZERO || depth.is_nan() {
        return UvJacobian::default();
    }
    let axis = |plane: Plane, coord: Real| {
        [
            (plane.dx - coord * depth_plane.dx) / depth,
            (plane.dy - coord * depth_plane.dy) / depth,
        ]
    };
    UvJacobian {
        du: axis(position[0], uv[0]),
        dv: axis(position[1], uv[1]),
    }
}

/// The shading instruction (quirk 7).
fn combine(mode: ShadeMode, base: Colour, texel: Colour, offset: Colour) -> Colour {
    let alpha = match mode {
        ShadeMode::Decal | ShadeMode::Modulate => texel[0],
        ShadeMode::DecalAlpha => base[0],
        ShadeMode::ModulateAlpha => product(texel[0], base[0]),
    };
    let colour = match mode {
        ShadeMode::Decal => texel,
        ShadeMode::Modulate | ShadeMode::ModulateAlpha => {
            core::array::from_fn(|n| product(texel[n], base[n]))
        }
        ShadeMode::DecalAlpha => mixed(texel, base, texel[0]),
    };
    let [_, red, green, blue]: Colour =
        core::array::from_fn(|n| colour[n].saturating_add(offset[n]));
    [alpha, red, green, blue]
}

/// Blends `colour` into the buffers of a pixel as `tsp` says (quirks 13 and
/// 14).
pub fn blend(tsp: TspWord, colour: Colour, buffers: &mut Accumulators) {
    let source = if tsp.src_select() { buffers[1] } else { colour };
    let target = &mut buffers[usize::from(tsp.dst_select())];
    let destination = *target;
    let kinds = (tsp.src_factor(), tsp.dst_factor());
    match kinds {
        // The sum below gives the source back: factor 255 counts as 256/256.
        (BlendFactor::One, BlendFactor::Zero) => {
            *target = source;
            return;
        }
        (BlendFactor::SrcAlpha, BlendFactor::InverseSrcAlpha) => {
            *target = mixed(source, destination, source[0]);
            return;
        }
        _ => {}
    }
    let factor = |kind: BlendFactor, other: Colour| match kind {
        BlendFactor::Zero => [0; 4],
        BlendFactor::One => [0xFF; 4],
        BlendFactor::OtherColour => other,
        BlendFactor::InverseOtherColour => other.map(|part| !part),
        BlendFactor::SrcAlpha => [source[0]; 4],
        BlendFactor::InverseSrcAlpha => [!source[0]; 4],
        BlendFactor::DstAlpha => [destination[0]; 4],
        BlendFactor::InverseDstAlpha => [!destination[0]; 4],
    };
    let (new, old) = (factor(kinds.0, destination), factor(kinds.1, source));
    *target = core::array::from_fn(|n| {
        saturated((scaled(source[n], new[n]) + scaled(destination[n], old[n])) >> 8)
    });
}

impl Registers {
    /// Factor for the colours in area 1, in 1/256 (quirk 8).
    #[must_use]
    pub const fn intensity(&self) -> u32 {
        if self.two_volumes() {
            256
        } else {
            bits(self.shadow_scale, 0, 8)
        }
    }

    /// `FOG_DENSITY` as a number (quirk 10).
    #[must_use]
    pub fn fog_density(&self) -> Real {
        let [exponent, mantissa, ..] = self.fog_density.to_le_bytes();
        let exponent = i32::from(i8::from_le_bytes([exponent]));
        // Two factors, because the exponent alone can leave the range.
        Real::from_whole(u32::from(mantissa))
            * Real::power_of_two(-7)
            * Real::power_of_two(exponent)
    }
}

impl Snapshot<'_> {
    /// Fog coefficient for a pixel with this 1/W (quirk 10).
    #[must_use]
    pub fn fog(&self, depth: Real) -> u8 {
        self.fog_with(self.registers.fog_density(), depth)
    }

    /// Like [`Self::fog`], with the value of `FOG_DENSITY`.
    fn fog_with(&self, density: Real, depth: Real) -> u8 {
        let below_256 = Real::from_bits(0x437F_FFFF);
        let word = Real::ONE.max(depth * density).min(below_256).bits();
        // The exponent of 1.0 is 127, whose low bits are all ones.
        let index = ((bits(word, 23, 3) + 1) & 7) << 4 | bits(word, 19, 4);
        let [next, this, ..] = self.fog_table[index as usize].to_le_bytes();
        mix(next, this, bits(word, 11, 8).to_le_bytes()[0])
    }
}

/// Places for the shaders of a tile. Neighbours in a row often belong to a few
/// primitives that come again in the next row.
const KEPT: usize = 16;

/// The place of a tag among them. A multiplication by an odd constant spreads
/// the address in the tag over the upper bits.
const fn kept_place(tag: Tag) -> usize {
    (tag.0.wrapping_mul(0x9E37_79B1) >> 28) as usize % KEPT
}

/// Makes the shaders of a tile and keeps some of them.
pub(crate) struct Shaders<'a> {
    snapshot: &'a Snapshot<'a>,
    corner: [u32; 2],
    kept: [Option<(Tag, Shader<'a>)>; KEPT],
}

impl<'a> Shaders<'a> {
    pub(crate) const fn new(snapshot: &'a Snapshot<'a>, corner: [u32; 2]) -> Self {
        Self {
            snapshot,
            corner,
            kept: [None; KEPT],
        }
    }

    /// Colour and instruction word at a place of the tile, for the primitive
    /// that `tag` names.
    pub(crate) fn pixel_with_cache(
        &mut self,
        tag: Tag,
        place: usize,
        inside: bool,
        cache: Option<&mut TextureCache>,
    ) -> (Colour, TspWord) {
        let kept = &mut self.kept[kept_place(tag)];
        if kept.as_ref().is_some_and(|(known, _)| *known != tag) {
            *kept = None;
        }
        let (snapshot, corner) = (self.snapshot, self.corner);
        let (_, shader) =
            kept.get_or_insert_with(|| (tag, Shader::new(snapshot, &snapshot.tagged(tag), corner)));
        let width = TILE_PIXELS as usize;
        let [column, row] =
            [place % width, place / width].map(|part| u32::try_from(part).unwrap_or(0));
        shader.pixel_with_cache(column, row, inside, cache)
    }
}

impl Tile {
    /// Shades the pixels that have a tag and marks them as done. The buffers
    /// are those of the tile, row by row.
    ///
    /// # Panics
    ///
    /// When there are fewer than 1024 buffers.
    pub fn shade(&mut self, snapshot: &Snapshot<'_>, buffers: &mut [Accumulators]) {
        self.shade_inner(snapshot, buffers, None);
    }

    /// Like [`Self::shade`], serving decoded texture levels through `cache`.
    ///
    /// # Panics
    ///
    /// When there are fewer than 1024 buffers.
    pub fn shade_cached(
        &mut self,
        snapshot: &Snapshot<'_>,
        buffers: &mut [Accumulators],
        cache: &mut TextureCache,
    ) {
        self.shade_inner(snapshot, buffers, Some(cache));
    }

    pub(crate) fn shade_inner(
        &mut self,
        snapshot: &Snapshot<'_>,
        buffers: &mut [Accumulators],
        mut cache: Option<&mut TextureCache>,
    ) {
        let buffers = &mut buffers[..PIXELS];
        let mut shaders = Shaders::new(snapshot, self.corner);
        for (place, (pixel, buffer)) in self.pixels.iter_mut().zip(buffers).enumerate() {
            let Some(tag) = pixel.tag.take() else {
                continue;
            };
            let (mut colour, tsp) =
                shaders.pixel_with_cache(tag, place, pixel.inside, cache.as_deref_mut());
            if pixel.punched {
                colour[0] = 0xFF;
            }
            blend(tsp, colour, buffer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ordinary numbers, and some at the limits of the format.
    fn numbers() -> [Real; 14] {
        [
            0.0,
            -0.0,
            0.25,
            1.0,
            -1.5,
            0.003,
            127.5,
            254.499,
            300.0,
            1.0e-40,
            1.0e38,
            -1.0e38,
            f32::INFINITY,
            f32::NAN,
        ]
        .map(|number: f32| Real::from_bits(number.to_bits()))
    }

    /// One component of a colour, without the others.
    fn component(plane: Plane, [x, y]: [Real; 2], depth: Real) -> u8 {
        saturated((plane.at(x, y) / depth + Real::HALF).whole())
    }

    #[test]
    fn the_components_of_a_colour_do_not_mix() {
        let numbers = numbers();
        let point = [Real::from_whole(3), Real::from_whole(17) + Real::HALF];
        for (first, dx) in numbers.into_iter().enumerate() {
            for (second, dy) in numbers.into_iter().enumerate() {
                let planes: [Plane; 4] = core::array::from_fn(|n| Plane {
                    dx: if n % 2 == 0 { dx } else { dy },
                    dy: numbers[(second + n) % numbers.len()],
                    origin: numbers[(first + 3 * n) % numbers.len()],
                });
                let together = ColourPlanes {
                    dx: planes.map(|plane| plane.dx),
                    dy: planes.map(|plane| plane.dy),
                    origin: planes.map(|plane| plane.origin),
                };
                for depth in numbers {
                    assert_eq!(
                        together.at(point, depth),
                        planes.map(|plane| component(plane, point, depth)),
                        "{planes:?} {depth:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_colour_of_zeros_stays_zero() {
        let numbers = numbers();
        let whole = |x: u32, y: u32| [Real::from_whole(x), Real::from_whole(y)];
        let strange = [Real::INFINITY, numbers[13]];
        // The second shape is a line, which has no planes.
        for corners in [
            [whole(1, 2), whole(30, 4), whole(7, 29)],
            [whole(1, 1), whole(2, 2), whole(3, 3)],
            [whole(1, 2), strange, whole(7, 29)],
        ] {
            for first in numbers {
                for second in numbers {
                    let depths = [first, second, Real::ONE];
                    let planes = ColourPlanes::through(corners, depths, [[0; 4]; 3]);
                    for depth in numbers {
                        assert_eq!(planes.at(whole(5, 9), depth), [0; 4]);
                    }
                }
            }
        }
    }

    #[test]
    fn a_mixed_colour_has_the_mix_of_each_component() {
        for factor in 0..=255_u8 {
            for value in 0..=255_u8 {
                let one = [value, !value, value / 3, 0xFF];
                let other = [value.wrapping_mul(7), 0xFF, !value, value];
                let expected = core::array::from_fn(|n| mix(one[n], other[n], factor));
                assert_eq!(mixed(one, other, factor), expected, "{value} {factor}");
            }
        }
    }
}
