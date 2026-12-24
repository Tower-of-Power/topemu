// SPDX-License-Identifier: MPL-2.0
//! The state of one OpenGL ES 1.x context, table by table of the specification's chapter 6,
//! with the initial values the tables give. Enumerated state is stored as the enumerant
//! value ([`crate::consts`]); scalar state as [`F`] (crate header, rule 1).
//!
//! Not here yet: texture objects' images, buffer objects' contents, client array pointers'
//! targets (they live in guest memory), the framebuffer. Those arrive with tickets G-04,
//! G-17 and G-33.

use top_state::Pod;

use crate::consts::{TEXTURE0, stencil_op, tex_env, tex_param};
use crate::consts::{blend, error, face, fog, func, hint, logic_op, matrix_mode, shade};
use crate::limits::{
    CLIP_PLANES, LIGHTS, MODELVIEW_STACK_DEPTH, PROJECTION_STACK_DEPTH, SURFACE_HEIGHT,
    SURFACE_WIDTH, TEXTURE_STACK_DEPTH, TEXTURE_UNITS,
};

/// A state scalar: the bit pattern of an IEEE 754 single.
pub type F = u32;

/// `0.0`.
pub const F_ZERO: F = 0x0000_0000;
/// `1.0`.
pub const F_ONE: F = 0x3F80_0000;
/// `-1.0`.
pub const F_MINUS_ONE: F = 0xBF80_0000;
/// `0.2`, rounded to nearest.
pub const F_0_2: F = 0x3E4C_CCCD;
/// `0.8`, rounded to nearest.
pub const F_0_8: F = 0x3F4C_CCCD;
/// `180.0`.
pub const F_180: F = 0x4334_0000;

/// Largest point size, [`crate::limits::MAX_WIDTH`].
pub const MAX_POINT_SIZE: F = 0x4480_0000;

/// A 4 × 4 matrix in the column-major order of the specification.
pub type Matrix = [F; 16];

/// The identity matrix.
pub const IDENTITY: Matrix = [
    F_ONE, F_ZERO, F_ZERO, F_ZERO, F_ZERO, F_ONE, F_ZERO, F_ZERO, F_ZERO, F_ZERO, F_ONE, F_ZERO,
    F_ZERO, F_ZERO, F_ZERO, F_ONE,
];

/// Matrix stacks and the matrix mode, and the user clip plane (specification table 6.7;
/// the specification's minimum of one plane, table 6.20).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Matrices {
    #[id(1)]
    pub mode: u32,
    #[id(2)]
    pub modelview: [Matrix; MODELVIEW_STACK_DEPTH],
    /// Index of the top of the model-view stack.
    #[id(3)]
    pub modelview_top: u8,
    #[id(4)]
    pub projection: [Matrix; PROJECTION_STACK_DEPTH],
    #[id(5)]
    pub projection_top: u8,
    #[id(6)]
    pub texture: [[Matrix; TEXTURE_STACK_DEPTH]; TEXTURE_UNITS],
    #[id(7)]
    pub texture_top: [u8; TEXTURE_UNITS],
    #[id(8)]
    pub clip_enabled: [bool; CLIP_PLANES],
    /// Plane coefficients in eye coordinates, as transformed when they were set.
    #[id(9)]
    pub clip_planes: [[F; 4]; CLIP_PLANES],
}

impl Matrices {
    /// Initial state: every stack holds one identity matrix; mode is model-view.
    #[must_use]
    pub const fn initial() -> Self {
        Self {
            mode: matrix_mode::MODELVIEW,
            modelview: [IDENTITY; MODELVIEW_STACK_DEPTH],
            modelview_top: 0,
            projection: [IDENTITY; PROJECTION_STACK_DEPTH],
            projection_top: 0,
            texture: [[IDENTITY; TEXTURE_STACK_DEPTH]; TEXTURE_UNITS],
            texture_top: [0; TEXTURE_UNITS],
            clip_enabled: [false; CLIP_PLANES],
            clip_planes: [[F_ZERO; 4]; CLIP_PLANES],
        }
    }
}

/// One light source (table 6.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Light {
    #[id(1)]
    pub enabled: bool,
    #[id(2)]
    pub ambient: [F; 4],
    #[id(3)]
    pub diffuse: [F; 4],
    #[id(4)]
    pub specular: [F; 4],
    /// Position in eye coordinates, as transformed when it was set.
    #[id(5)]
    pub position: [F; 4],
    #[id(6)]
    pub spot_direction: [F; 3],
    #[id(7)]
    pub spot_exponent: F,
    #[id(8)]
    pub spot_cutoff: F,
    /// Constant, linear and quadratic attenuation.
    #[id(9)]
    pub attenuation: [F; 3],
}

impl Light {
    /// Initial state of light `index`: only light 0 has non-black diffuse and specular.
    #[must_use]
    pub const fn initial(index: usize) -> Self {
        let lit = if index == 0 { F_ONE } else { F_ZERO };
        Self {
            enabled: false,
            ambient: [F_ZERO, F_ZERO, F_ZERO, F_ONE],
            diffuse: [lit, lit, lit, F_ONE],
            specular: [lit, lit, lit, F_ONE],
            position: [F_ZERO, F_ZERO, F_ONE, F_ZERO],
            spot_direction: [F_ZERO, F_ZERO, F_MINUS_ONE],
            spot_exponent: F_ZERO,
            spot_cutoff: F_180,
            attenuation: [F_ONE, F_ZERO, F_ZERO],
        }
    }
}

/// Lighting, material and colour state (tables 6.8 to 6.10; `normalize` and
/// `rescale_normal` are in table 6.7). OpenGL ES has one material
/// for both faces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Lighting {
    #[id(1)]
    pub enabled: bool,
    #[id(2)]
    pub color_material: bool,
    #[id(3)]
    pub two_side: bool,
    #[id(4)]
    pub shade_model: u32,
    #[id(5)]
    pub model_ambient: [F; 4],
    #[id(6)]
    pub material_ambient: [F; 4],
    #[id(7)]
    pub material_diffuse: [F; 4],
    #[id(8)]
    pub material_specular: [F; 4],
    #[id(9)]
    pub material_emission: [F; 4],
    #[id(10)]
    pub material_shininess: F,
    #[id(11)]
    pub lights: [Light; LIGHTS],
    #[id(12)]
    pub normalize: bool,
    #[id(13)]
    pub rescale_normal: bool,
}

impl Lighting {
    /// Initial state.
    #[must_use]
    pub const fn initial() -> Self {
        Self {
            enabled: false,
            color_material: false,
            two_side: false,
            shade_model: shade::SMOOTH,
            model_ambient: [F_0_2, F_0_2, F_0_2, F_ONE],
            material_ambient: [F_0_2, F_0_2, F_0_2, F_ONE],
            material_diffuse: [F_0_8, F_0_8, F_0_8, F_ONE],
            material_specular: [F_ZERO, F_ZERO, F_ZERO, F_ONE],
            material_emission: [F_ZERO, F_ZERO, F_ZERO, F_ONE],
            material_shininess: F_ZERO,
            lights: [
                Light::initial(0),
                Light::initial(1),
                Light::initial(2),
                Light::initial(3),
                Light::initial(4),
                Light::initial(5),
                Light::initial(6),
                Light::initial(7),
            ],
            normalize: false,
            rescale_normal: false,
        }
    }
}

/// Current vertex attributes (table 6.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Current {
    #[id(1)]
    pub color: [F; 4],
    #[id(2)]
    pub normal: [F; 3],
    #[id(3)]
    pub tex_coord: [[F; 4]; TEXTURE_UNITS],
}

impl Current {
    /// Initial state: white, normal along +z, texture coordinates (0, 0, 0, 1).
    #[must_use]
    pub const fn initial() -> Self {
        Self {
            color: [F_ONE; 4],
            normal: [F_ZERO, F_ZERO, F_ONE],
            tex_coord: [[F_ZERO, F_ZERO, F_ZERO, F_ONE]; TEXTURE_UNITS],
        }
    }
}

/// Fog (table 6.8). Evaluated per vertex on this machine (crate header, rule 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Fog {
    #[id(1)]
    pub enabled: bool,
    #[id(2)]
    pub mode: u32,
    #[id(3)]
    pub density: F,
    #[id(4)]
    pub start: F,
    #[id(5)]
    pub end: F,
    #[id(6)]
    pub color: [F; 4],
}

impl Fog {
    /// Initial state: exponential, density 1, range 0..1, transparent black.
    #[must_use]
    pub const fn initial() -> Self {
        Self {
            enabled: false,
            mode: fog::EXP,
            density: F_ONE,
            start: F_ZERO,
            end: F_ONE,
            color: [F_ZERO; 4],
        }
    }
}

/// Texture environment and binding of one unit (tables 6.13 and 6.15).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct TextureUnit {
    #[id(1)]
    pub enabled: bool,
    /// Name of the bound two-dimensional texture; 0 is the default object.
    #[id(2)]
    pub binding: u32,
    #[id(3)]
    pub env_mode: u32,
    #[id(4)]
    pub env_color: [F; 4],
    #[id(5)]
    pub combine_rgb: u32,
    #[id(6)]
    pub combine_alpha: u32,
    #[id(7)]
    pub source_rgb: [u32; 3],
    #[id(8)]
    pub source_alpha: [u32; 3],
    #[id(9)]
    pub operand_rgb: [u32; 3],
    #[id(10)]
    pub operand_alpha: [u32; 3],
    #[id(11)]
    pub scale_rgb: F,
    #[id(12)]
    pub scale_alpha: F,
    /// Point-sprite coordinate replacement (`OES_point_sprite`).
    #[id(13)]
    pub coord_replace: bool,
}

impl TextureUnit {
    /// Initial state: modulate; combiner arguments texture, previous, constant.
    #[must_use]
    pub const fn initial() -> Self {
        Self {
            enabled: false,
            binding: 0,
            env_mode: tex_env::MODULATE,
            env_color: [F_ZERO; 4],
            combine_rgb: tex_env::MODULATE,
            combine_alpha: tex_env::MODULATE,
            source_rgb: [tex_env::TEXTURE, tex_env::PREVIOUS, tex_env::CONSTANT],
            source_alpha: [tex_env::TEXTURE, tex_env::PREVIOUS, tex_env::CONSTANT],
            operand_rgb: [blend::SRC_COLOR, blend::SRC_COLOR, blend::SRC_ALPHA],
            operand_alpha: [blend::SRC_ALPHA; 3],
            scale_rgb: F_ONE,
            scale_alpha: F_ONE,
            coord_replace: false,
        }
    }
}

/// Sampling parameters of one texture object (table 6.14).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct TextureParams {
    #[id(1)]
    pub min_filter: u32,
    #[id(2)]
    pub mag_filter: u32,
    #[id(3)]
    pub wrap_s: u32,
    #[id(4)]
    pub wrap_t: u32,
    #[id(5)]
    pub generate_mipmap: bool,
    /// Left, bottom, width and height of the part that `OES_draw_texture` draws, in texels.
    #[id(6)]
    pub crop: [i32; 4],
}

impl TextureParams {
    /// Initial state of a new texture object.
    #[must_use]
    pub const fn initial() -> Self {
        Self {
            min_filter: tex_param::NEAREST_MIPMAP_LINEAR,
            mag_filter: tex_param::LINEAR,
            wrap_s: tex_param::REPEAT,
            wrap_t: tex_param::REPEAT,
            generate_mipmap: false,
            crop: [0; 4],
        }
    }
}

/// Rasterisation state (table 6.11) and the viewport transform (table 6.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Raster {
    /// Viewport x, y, width, height.
    #[id(1)]
    pub viewport: [i32; 4],
    /// Depth range near, far.
    #[id(2)]
    pub depth_range: [F; 2],
    #[id(3)]
    pub point_size: F,
    #[id(4)]
    pub point_smooth: bool,
    #[id(5)]
    pub point_sprite: bool,
    #[id(6)]
    pub line_width: F,
    #[id(7)]
    pub line_smooth: bool,
    #[id(8)]
    pub cull_enabled: bool,
    #[id(9)]
    pub cull_face: u32,
    #[id(10)]
    pub front_face: u32,
    #[id(11)]
    pub polygon_offset_fill: bool,
    #[id(12)]
    pub polygon_offset_factor: F,
    #[id(13)]
    pub polygon_offset_units: F,
    /// Bounds of the point size after distance attenuation.
    #[id(14)]
    pub point_size_min: F,
    #[id(15)]
    pub point_size_max: F,
    #[id(16)]
    pub point_fade_threshold: F,
    /// Distance attenuation coefficients a, b, c.
    #[id(17)]
    pub point_attenuation: [F; 3],
}

impl Raster {
    /// Initial state for the default surface size.
    #[must_use]
    pub const fn initial() -> Self {
        Self {
            viewport: [0, 0, SURFACE_WIDTH as i32, SURFACE_HEIGHT as i32],
            depth_range: [F_ZERO, F_ONE],
            point_size: F_ONE,
            point_smooth: false,
            point_sprite: false,
            line_width: F_ONE,
            line_smooth: false,
            cull_enabled: false,
            cull_face: face::BACK,
            front_face: face::CCW,
            polygon_offset_fill: false,
            polygon_offset_factor: F_ZERO,
            polygon_offset_units: F_ZERO,
            point_size_min: F_ZERO,
            point_size_max: MAX_POINT_SIZE,
            point_fade_threshold: F_ONE,
            point_attenuation: [F_ONE, F_ZERO, F_ZERO],
        }
    }
}

/// Multisample state (table 6.12). The surface has no sample buffers, so none of it changes
/// a pixel; it exists because it can be set and read back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Multisample {
    #[id(1)]
    pub enabled: bool,
    #[id(2)]
    pub alpha_to_coverage: bool,
    #[id(3)]
    pub alpha_to_one: bool,
    #[id(4)]
    pub coverage: bool,
    #[id(5)]
    pub coverage_value: F,
    #[id(6)]
    pub coverage_invert: bool,
}

impl Multisample {
    /// Initial state: the general enable is the one that starts set.
    #[must_use]
    pub const fn initial() -> Self {
        Self {
            enabled: true,
            alpha_to_coverage: false,
            alpha_to_one: false,
            coverage: false,
            coverage_value: F_ONE,
            coverage_invert: false,
        }
    }
}

/// Per-fragment operations and framebuffer control (tables 6.16 and 6.17).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Fragment {
    #[id(1)]
    pub scissor_enabled: bool,
    /// Scissor x, y, width, height.
    #[id(2)]
    pub scissor: [i32; 4],
    #[id(3)]
    pub alpha_test: bool,
    #[id(4)]
    pub alpha_func: u32,
    #[id(5)]
    pub alpha_ref: F,
    #[id(6)]
    pub stencil_test: bool,
    #[id(7)]
    pub stencil_func: u32,
    #[id(8)]
    pub stencil_ref: i32,
    #[id(9)]
    pub stencil_value_mask: u32,
    /// Operations on stencil fail, depth fail, depth pass.
    #[id(10)]
    pub stencil_ops: [u32; 3],
    #[id(11)]
    pub stencil_write_mask: u32,
    #[id(12)]
    pub depth_test: bool,
    #[id(13)]
    pub depth_func: u32,
    #[id(14)]
    pub depth_mask: bool,
    #[id(15)]
    pub blend: bool,
    #[id(16)]
    pub blend_src: u32,
    #[id(17)]
    pub blend_dst: u32,
    #[id(18)]
    pub dither: bool,
    #[id(19)]
    pub logic_op_enabled: bool,
    #[id(20)]
    pub logic_op: u32,
    /// Write mask for red, green, blue, alpha.
    #[id(21)]
    pub color_mask: [bool; 4],
    #[id(22)]
    pub clear_color: [F; 4],
    #[id(23)]
    pub clear_depth: F,
    #[id(24)]
    pub clear_stencil: i32,
}

impl Fragment {
    /// Initial state. Dithering starts enabled; every other test starts disabled. The stencil
    /// masks start as all ones, as the specification writes them; only the low
    /// [`crate::limits::STENCIL_BITS`] bits take part in a test.
    #[must_use]
    pub const fn initial() -> Self {
        Self {
            scissor_enabled: false,
            scissor: [0, 0, SURFACE_WIDTH as i32, SURFACE_HEIGHT as i32],
            alpha_test: false,
            alpha_func: func::ALWAYS,
            alpha_ref: F_ZERO,
            stencil_test: false,
            stencil_func: func::ALWAYS,
            stencil_ref: 0,
            stencil_value_mask: u32::MAX,
            stencil_ops: [stencil_op::KEEP; 3],
            stencil_write_mask: u32::MAX,
            depth_test: false,
            depth_func: func::LESS,
            depth_mask: true,
            blend: false,
            blend_src: blend::ONE,
            blend_dst: blend::ZERO,
            dither: true,
            logic_op_enabled: false,
            logic_op: logic_op::COPY,
            color_mask: [true; 4],
            clear_color: [F_ZERO; 4],
            clear_depth: F_ONE,
            clear_stencil: 0,
        }
    }
}

/// Selectors, pixel storage, hints and the error flag (tables 6.4, 6.15, 6.18, 6.19, 6.24).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Misc {
    /// Server-side active unit (`glActiveTexture`).
    #[id(1)]
    pub active_texture: u32,
    /// Client-side active unit (`glClientActiveTexture`).
    #[id(2)]
    pub client_active_texture: u32,
    #[id(3)]
    pub unpack_alignment: u8,
    #[id(4)]
    pub pack_alignment: u8,
    /// Hints: perspective correction, point smooth, line smooth, fog, generate mipmap.
    #[id(5)]
    pub hints: [u32; 5],
    /// The recorded error; [`Context::get_error`] reads and clears it.
    #[id(6)]
    pub error: u32,
}

impl Misc {
    /// Initial state.
    #[must_use]
    pub const fn initial() -> Self {
        Self {
            active_texture: TEXTURE0,
            client_active_texture: TEXTURE0,
            unpack_alignment: 4,
            pack_alignment: 4,
            hints: [hint::DONT_CARE; 5],
            error: error::NO_ERROR,
        }
    }
}

/// The server state of one context.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Context {
    #[id(1)]
    pub matrices: Matrices,
    #[id(2)]
    pub current: Current,
    #[id(3)]
    pub lighting: Lighting,
    #[id(4)]
    pub fog: Fog,
    #[id(5)]
    pub units: [TextureUnit; TEXTURE_UNITS],
    #[id(6)]
    pub raster: Raster,
    #[id(7)]
    pub fragment: Fragment,
    #[id(8)]
    pub misc: Misc,
    #[id(9)]
    pub multisample: Multisample,
}

impl Context {
    /// The state of a newly created context bound to the default surface.
    #[must_use]
    pub const fn initial() -> Self {
        Self {
            matrices: Matrices::initial(),
            current: Current::initial(),
            lighting: Lighting::initial(),
            fog: Fog::initial(),
            units: [TextureUnit::initial(); TEXTURE_UNITS],
            raster: Raster::initial(),
            fragment: Fragment::initial(),
            misc: Misc::initial(),
            multisample: Multisample::initial(),
        }
    }
}
