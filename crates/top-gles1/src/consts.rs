// SPDX-License-Identifier: MPL-2.0
//! Enumerant values used by the state tables. Values are those of the public Khronos `gl.h`
//! for OpenGL ES 1.1; names drop the `GL_` prefix. Only what [`crate::state`]
//! and the implemented commands need is listed.

/// Error codes (`glGetError`).
pub mod error {
    pub const NO_ERROR: u32 = 0;
    pub const INVALID_ENUM: u32 = 0x0500;
    pub const INVALID_VALUE: u32 = 0x0501;
    pub const INVALID_OPERATION: u32 = 0x0502;
    pub const STACK_OVERFLOW: u32 = 0x0503;
    pub const STACK_UNDERFLOW: u32 = 0x0504;
    pub const OUT_OF_MEMORY: u32 = 0x0505;
}

/// Capabilities (`glEnable`, `glDisable`, `glIsEnabled`).
pub mod capability {
    pub const POINT_SMOOTH: u32 = 0x0B10;
    pub const LINE_SMOOTH: u32 = 0x0B20;
    pub const CULL_FACE: u32 = 0x0B44;
    pub const LIGHTING: u32 = 0x0B50;
    pub const COLOR_MATERIAL: u32 = 0x0B57;
    pub const FOG: u32 = 0x0B60;
    pub const DEPTH_TEST: u32 = 0x0B71;
    pub const STENCIL_TEST: u32 = 0x0B90;
    pub const NORMALIZE: u32 = 0x0BA1;
    pub const ALPHA_TEST: u32 = 0x0BC0;
    pub const DITHER: u32 = 0x0BD0;
    pub const BLEND: u32 = 0x0BE2;
    pub const COLOR_LOGIC_OP: u32 = 0x0BF2;
    pub const SCISSOR_TEST: u32 = 0x0C11;
    pub const TEXTURE_2D: u32 = 0x0DE1;
    /// Clip plane `n` is `CLIP_PLANE0 + n`.
    pub const CLIP_PLANE0: u32 = 0x3000;
    /// Light `n` is `LIGHT0 + n`.
    pub const LIGHT0: u32 = 0x4000;
    pub const POLYGON_OFFSET_FILL: u32 = 0x8037;
    pub const RESCALE_NORMAL: u32 = 0x803A;
    pub const MULTISAMPLE: u32 = 0x809D;
    pub const SAMPLE_ALPHA_TO_COVERAGE: u32 = 0x809E;
    pub const SAMPLE_ALPHA_TO_ONE: u32 = 0x809F;
    pub const SAMPLE_COVERAGE: u32 = 0x80A0;
    pub const POINT_SPRITE_OES: u32 = 0x8861;
}

/// Pixel storage parameters (`glPixelStorei`).
pub mod pixel_store {
    pub const UNPACK_ALIGNMENT: u32 = 0x0CF5;
    pub const PACK_ALIGNMENT: u32 = 0x0D05;
}

/// Comparison functions (alpha, depth and stencil tests).
pub mod func {
    pub const NEVER: u32 = 0x0200;
    pub const LESS: u32 = 0x0201;
    pub const EQUAL: u32 = 0x0202;
    pub const LEQUAL: u32 = 0x0203;
    pub const GREATER: u32 = 0x0204;
    pub const NOTEQUAL: u32 = 0x0205;
    pub const GEQUAL: u32 = 0x0206;
    pub const ALWAYS: u32 = 0x0207;
}

/// Buffers named by `glClear`.
pub mod clear_bit {
    pub const DEPTH: u32 = 0x0100;
    pub const STENCIL: u32 = 0x0400;
    pub const COLOR: u32 = 0x4000;
}

/// Blend factors.
pub mod blend {
    pub const ZERO: u32 = 0;
    pub const ONE: u32 = 1;
    pub const SRC_COLOR: u32 = 0x0300;
    pub const ONE_MINUS_SRC_COLOR: u32 = 0x0301;
    pub const SRC_ALPHA: u32 = 0x0302;
    pub const ONE_MINUS_SRC_ALPHA: u32 = 0x0303;
    pub const DST_ALPHA: u32 = 0x0304;
    pub const ONE_MINUS_DST_ALPHA: u32 = 0x0305;
    pub const DST_COLOR: u32 = 0x0306;
    pub const ONE_MINUS_DST_COLOR: u32 = 0x0307;
    pub const SRC_ALPHA_SATURATE: u32 = 0x0308;
}

/// Stencil operations.
pub mod stencil_op {
    pub const ZERO: u32 = 0;
    pub const KEEP: u32 = 0x1E00;
    pub const REPLACE: u32 = 0x1E01;
    pub const INCR: u32 = 0x1E02;
    pub const DECR: u32 = 0x1E03;
    pub const INVERT: u32 = 0x150A;
}

/// Logical operations (`glLogicOp`): `CLEAR` + n for the sixteen operations. The bits of n,
/// from the lowest, are the results for source and stored bits 1 1, 1 0, 0 1 and 0 0.
pub mod logic_op {
    pub const CLEAR: u32 = 0x1500;
    pub const COPY: u32 = 0x1503;
    pub const SET: u32 = 0x150F;
}

/// Matrix modes.
pub mod matrix_mode {
    pub const MODELVIEW: u32 = 0x1700;
    pub const PROJECTION: u32 = 0x1701;
    pub const TEXTURE: u32 = 0x1702;
    pub const MATRIX_PALETTE_OES: u32 = 0x8840;
}

/// Face selection and winding.
pub mod face {
    pub const FRONT: u32 = 0x0404;
    pub const BACK: u32 = 0x0405;
    pub const FRONT_AND_BACK: u32 = 0x0408;
    pub const CW: u32 = 0x0900;
    pub const CCW: u32 = 0x0901;
}

/// Shading models.
pub mod shade {
    pub const FLAT: u32 = 0x1D00;
    pub const SMOOTH: u32 = 0x1D01;
}

/// Fog modes.
pub mod fog {
    pub const EXP: u32 = 0x0800;
    pub const EXP2: u32 = 0x0801;
    pub const LINEAR: u32 = 0x2601;
}

/// Texture environment modes and combiner terms.
pub mod tex_env {
    pub const MODULATE: u32 = 0x2100;
    pub const DECAL: u32 = 0x2101;
    pub const BLEND: u32 = 0x0BE2;
    pub const ADD: u32 = 0x0104;
    pub const REPLACE: u32 = 0x1E01;
    pub const COMBINE: u32 = 0x8570;
    pub const TEXTURE: u32 = 0x1702;
    pub const CONSTANT: u32 = 0x8576;
    pub const PRIMARY_COLOR: u32 = 0x8577;
    pub const PREVIOUS: u32 = 0x8578;
    pub const ADD_SIGNED: u32 = 0x8574;
    pub const INTERPOLATE: u32 = 0x8575;
    pub const SUBTRACT: u32 = 0x84E7;
    pub const DOT3_RGB: u32 = 0x86AE;
    pub const DOT3_RGBA: u32 = 0x86AF;
}

/// Targets and parameter names of `glTexEnv`. Arguments 1 and 2 of the combiners follow
/// argument 0.
pub mod tex_env_name {
    /// The target of all names but the last.
    pub const TEXTURE_ENV: u32 = 0x2300;
    pub const MODE: u32 = 0x2200;
    pub const COLOR: u32 = 0x2201;
    pub const COMBINE_RGB: u32 = 0x8571;
    pub const COMBINE_ALPHA: u32 = 0x8572;
    pub const RGB_SCALE: u32 = 0x8573;
    pub const ALPHA_SCALE: u32 = 0x0D1C;
    pub const SRC0_RGB: u32 = 0x8580;
    pub const SRC0_ALPHA: u32 = 0x8588;
    pub const OPERAND0_RGB: u32 = 0x8590;
    pub const OPERAND0_ALPHA: u32 = 0x8598;
    /// The target of [`COORD_REPLACE_OES`].
    pub const POINT_SPRITE_OES: u32 = 0x8861;
    pub const COORD_REPLACE_OES: u32 = 0x8862;
}

/// Texture filters and wrap modes.
pub mod tex_param {
    pub const NEAREST: u32 = 0x2600;
    pub const LINEAR: u32 = 0x2601;
    pub const NEAREST_MIPMAP_NEAREST: u32 = 0x2700;
    pub const LINEAR_MIPMAP_NEAREST: u32 = 0x2701;
    pub const NEAREST_MIPMAP_LINEAR: u32 = 0x2702;
    pub const LINEAR_MIPMAP_LINEAR: u32 = 0x2703;
    pub const REPEAT: u32 = 0x2901;
    pub const CLAMP_TO_EDGE: u32 = 0x812F;
}

/// Parameter names of `glTexParameter`.
pub mod tex_param_name {
    pub const MAG_FILTER: u32 = 0x2800;
    pub const MIN_FILTER: u32 = 0x2801;
    pub const WRAP_S: u32 = 0x2802;
    pub const WRAP_T: u32 = 0x2803;
    /// Four values; the others have one.
    pub const CROP_RECT_OES: u32 = 0x8B9D;
}

/// Paletted texture formats (`OES_compressed_paletted_texture`). Those with 8-bit indices
/// follow in the same order.
pub mod palette {
    pub const PALETTE4_RGB8: u32 = 0x8B90;
    pub const PALETTE4_RGBA8: u32 = 0x8B91;
    pub const PALETTE4_R5_G6_B5: u32 = 0x8B92;
    pub const PALETTE4_RGBA4: u32 = 0x8B93;
    pub const PALETTE4_RGB5_A1: u32 = 0x8B94;
    pub const PALETTE8_RGB8: u32 = 0x8B95;
    pub const PALETTE8_RGB5_A1: u32 = 0x8B99;
}

/// Primitive modes (`glDrawArrays`, `glDrawElements`).
pub mod primitive {
    pub const POINTS: u32 = 0;
    pub const LINES: u32 = 1;
    pub const LINE_LOOP: u32 = 2;
    pub const LINE_STRIP: u32 = 3;
    pub const TRIANGLES: u32 = 4;
    pub const TRIANGLE_STRIP: u32 = 5;
    pub const TRIANGLE_FAN: u32 = 6;
}

/// Names of `glEnableClientState`.
pub mod client_state {
    pub const VERTEX_ARRAY: u32 = 0x8074;
    pub const NORMAL_ARRAY: u32 = 0x8075;
    pub const COLOR_ARRAY: u32 = 0x8076;
    pub const TEXTURE_COORD_ARRAY: u32 = 0x8078;
    pub const POINT_SIZE_ARRAY_OES: u32 = 0x8B9C;
}

/// Parameter names of `glFog`.
pub mod fog_name {
    pub const DENSITY: u32 = 0x0B62;
    pub const START: u32 = 0x0B63;
    pub const END: u32 = 0x0B64;
    pub const MODE: u32 = 0x0B65;
    pub const COLOR: u32 = 0x0B66;
}

/// Parameter names of `glLight`.
pub mod light_name {
    pub const AMBIENT: u32 = 0x1200;
    pub const DIFFUSE: u32 = 0x1201;
    pub const SPECULAR: u32 = 0x1202;
    pub const POSITION: u32 = 0x1203;
    pub const SPOT_DIRECTION: u32 = 0x1204;
    pub const SPOT_EXPONENT: u32 = 0x1205;
    pub const SPOT_CUTOFF: u32 = 0x1206;
    pub const CONSTANT_ATTENUATION: u32 = 0x1207;
    pub const LINEAR_ATTENUATION: u32 = 0x1208;
    pub const QUADRATIC_ATTENUATION: u32 = 0x1209;
}

/// Parameter names of `glMaterial`.
pub mod material_name {
    pub const AMBIENT: u32 = 0x1200;
    pub const DIFFUSE: u32 = 0x1201;
    pub const SPECULAR: u32 = 0x1202;
    pub const EMISSION: u32 = 0x1600;
    pub const SHININESS: u32 = 0x1601;
    pub const AMBIENT_AND_DIFFUSE: u32 = 0x1602;
}

/// Parameter names of `glLightModel`.
pub mod light_model_name {
    pub const TWO_SIDE: u32 = 0x0B52;
    pub const AMBIENT: u32 = 0x0B53;
}

/// Parameter names of `glPointParameter`.
pub mod point_name {
    pub const SIZE_MIN: u32 = 0x8126;
    pub const SIZE_MAX: u32 = 0x8127;
    pub const FADE_THRESHOLD_SIZE: u32 = 0x8128;
    pub const DISTANCE_ATTENUATION: u32 = 0x8129;
}

/// Targets and usages of buffer objects.
pub mod buffer {
    pub const ARRAY_BUFFER: u32 = 0x8892;
    pub const ELEMENT_ARRAY_BUFFER: u32 = 0x8893;
    pub const STATIC_DRAW: u32 = 0x88E4;
    pub const DYNAMIC_DRAW: u32 = 0x88E8;
}

/// Component data types.
pub mod data_type {
    pub const BYTE: u32 = 0x1400;
    pub const UNSIGNED_BYTE: u32 = 0x1401;
    pub const SHORT: u32 = 0x1402;
    pub const UNSIGNED_SHORT: u32 = 0x1403;
    pub const FLOAT: u32 = 0x1406;
    pub const FIXED: u32 = 0x140C;
    pub const UNSIGNED_SHORT_4_4_4_4: u32 = 0x8033;
    pub const UNSIGNED_SHORT_5_5_5_1: u32 = 0x8034;
    pub const UNSIGNED_SHORT_5_6_5: u32 = 0x8363;
}

/// Pixel formats.
pub mod format {
    pub const ALPHA: u32 = 0x1906;
    pub const RGB: u32 = 0x1907;
    pub const RGBA: u32 = 0x1908;
    pub const LUMINANCE: u32 = 0x1909;
    pub const LUMINANCE_ALPHA: u32 = 0x190A;
}

/// Hint values.
pub mod hint {
    pub const DONT_CARE: u32 = 0x1100;
    pub const FASTEST: u32 = 0x1101;
    pub const NICEST: u32 = 0x1102;
}

/// Hint targets.
pub mod hint_target {
    pub const PERSPECTIVE_CORRECTION_HINT: u32 = 0x0C50;
    pub const POINT_SMOOTH_HINT: u32 = 0x0C51;
    pub const LINE_SMOOTH_HINT: u32 = 0x0C52;
    pub const FOG_HINT: u32 = 0x0C54;
    pub const GENERATE_MIPMAP_HINT: u32 = 0x8192;
}

/// First texture unit selector (`GL_TEXTURE0`); unit `n` is `TEXTURE0 + n`.
pub const TEXTURE0: u32 = 0x84C0;
