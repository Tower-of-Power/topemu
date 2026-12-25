// SPDX-License-Identifier: MPL-2.0
//! Implementation limits. Stack depths and counts are the minimums of the OpenGL ES 1.1
//! specification (tables 6.20 to 6.22) because the console's own values are not documented (crate
//! header, rule 2). Buffer and texture figures are from the platform's developer guide
//! (rule 3).

/// Model-view matrix stack depth (specification minimum).
pub const MODELVIEW_STACK_DEPTH: usize = 16;
/// Projection matrix stack depth (specification minimum).
pub const PROJECTION_STACK_DEPTH: usize = 2;
/// Texture matrix stack depth per unit (specification minimum).
pub const TEXTURE_STACK_DEPTH: usize = 2;
/// Light count (the specification fixes eight as the minimum).
pub const LIGHTS: usize = 8;
/// User clip planes (specification minimum).
pub const CLIP_PLANES: usize = 1;
/// Texture units (developer guide: two).
pub const TEXTURE_UNITS: usize = 2;
/// Largest texture edge in texels (developer guide).
pub const MAX_TEXTURE_SIZE: u32 = 1024;
/// Mipmap levels per texture (developer guide).
pub const MIPMAP_LEVELS: usize = 10;
/// Matrices blended per vertex by the matrix palette extension (developer guide).
pub const PALETTE_MATRICES_PER_VERTEX: usize = 2;
/// Colour buffer bits per component: red, green, blue, alpha.
pub const COLOR_BITS: [u8; 4] = [5, 6, 5, 0];
/// Depth buffer bits.
pub const DEPTH_BITS: u8 = 16;
/// Stencil buffer bits.
pub const STENCIL_BITS: u8 = 4;
/// Stencil value mask for [`STENCIL_BITS`].
pub const STENCIL_MASK: u32 = (1 << STENCIL_BITS) - 1;
/// Fraction bits of window coordinates: the specification minimum of table 6.20, because the
/// console's own precision is not documented (crate header, rule 2).
pub const SUBPIXEL_BITS: u32 = 4;
/// The largest width and height of the viewport in pixels. The console's is not documented; this
/// one keeps the coverage and the interpolation of a fragment within 64-bit integers (crate
/// header, rules 7 and 40).
pub const MAX_VIEWPORT: i32 = 4096;
/// The largest point size and line width in pixels, the edge of the largest texture. The
/// console's limits are not documented (crate header, rule 32).
pub const MAX_WIDTH: i64 = 1024;
/// Bytes of memory in the whole machine: 128 MB and 32 MB (developer guide).
pub const MACHINE_BYTES: usize = 160 << 20;
/// Bytes that the console's software sets aside for 3D graphics: 2 MB of the memory inside the
/// chip's package and 6 MB of the main memory (developer guide; crate header, rule 23).
pub const GRAPHICS_BYTES: usize = 8 << 20;
/// Default surface width in pixels (the display size; a scaled surface may differ).
pub const SURFACE_WIDTH: u32 = 640;
/// Default surface height in pixels.
pub const SURFACE_HEIGHT: u32 = 480;
/// Fraction bits of the `GLfixed` type (s15.16).
pub const FIXED_FRACTION_BITS: u32 = 16;
