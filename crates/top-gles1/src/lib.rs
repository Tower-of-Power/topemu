// SPDX-License-Identifier: MPL-2.0
//! `top-gles1` — the OpenGL ES 1.x fixed-function pipeline as a machine component.
//!
//! # Overview
//!
//! Zeebo games draw through OpenGL ES 1.0 Common profile plus most of 1.1 exposed as
//! extensions (`docs/research/zeebo/README.md` §2.5). Plan decision D8 makes that pipeline a
//! component of its own: the state machine as the specification writes it, an exact
//! software rasteriser that is the truth, and draw-list emission for a GPU renderer later.
//! What there is:
//!
//! - State: [`state`] (every table of the specification's state chapter as a savestate
//!   structure with its initial value), [`client`] (vertex arrays and buffer bindings), [`egl`]
//!   (display, surface, context and post, with rules of its own), [`consts`] (enumerant
//!   values) and [`limits`] (what this machine's implementation offered).
//! - Commands: [`set`] (those that only check and store, and the error flag), [`matrix`],
//!   [`array`] (vertex arrays and draw checks), [`buffer`], [`light`] and
//!   [`texture`] (objects, images and completeness). [`parameter`] converts the
//!   argument types of the fixed-point and float forms.
//! - Memory: [`heap`] is the one arena of the driver, for textures, buffer objects and the
//!   surface, and [`objects`] joins it with the first two. It is state, in two
//!   blocks of fixed size, with a check for a saved table.
//! - [`pipeline`] is all of it as one component with the savestate chunk `GLS1`.
//! - The vertex stage: [`transform`] takes a vertex to clip coordinates, with its colours from
//!   the lighting equation ([`light`]) and its fog factor. [`assembly`] groups vertices
//!   into points, lines and triangles, [`clip`] cuts them to the view volume, and [`window`]
//!   gives window coordinates, facing and culling.
//! - Rasterisation: [`raster`] finds the pixels of a polygon, [`line`] and [`point`] those of the
//!   other primitives, and [`interpolate`] the values at each of them. [`sample`] filters a texture and [`environment`] combines it with the
//!   fragment's colour.
//! - Fragments to pixels: [`output`] tests a fragment and writes it to the [`framebuffer`],
//!   through [`blend`] when that is enabled. [`fixed`] has the integer formats of a fragment.
//! - [`draw`] joins all of these into the draw commands, those of `OES_draw_texture` included.
//! - [`read`] gives the colours of the framebuffer back to the program, and [`texture::copy`] to
//!   a texture.
//! - [`atitc`], the vendor's compressed texture blocks.
//!
//! # Numbered rules (choices the specification leaves to the implementation)
//!
//! 1. State scalars are held as the bit pattern of an IEEE 754 single ([`state::F`]). A
//!    fixed-point entry point stores `value / 65536` (specification §2.3).
//! 2. Stack depths are the specification minimums ([`limits`]): the depths of the console's
//!    driver are not documented.
//! 3. Colour buffer 5:6:5, depth 16 bits, stencil 4 bits, two texture units, textures up to
//!    1024 × 1024, 10 mipmap levels, two matrices per vertex in the matrix palette: from the
//!    platform's developer guide (research note §2.4, §2.5).
//! 4. Fog is evaluated per vertex (same source). The specification allows either.
//! 5. The guide lists user clip planes, point parameters and automatic mipmap generation as
//!    absent on this console (§7.2). Their state is held at the initial values of the
//!    specification, so that this crate stays a complete OpenGL ES 1.1 state; the console's
//!    entry points must not reach it.
//! 6. The guide's 10 mipmap levels are one short of a full chain for a 1024-texel edge,
//!    which has 11. What the driver did with the last level is not documented.
//! 7. The viewport is at most 4096 × 4096 pixels ([`limits::MAX_VIEWPORT`]); a larger side is
//!    cut to that, as §2.10.1 describes. The specification asks for a maximum at least as large
//!    as the display. The console's is not documented; this one is more than six times the
//!    width of its display. It bounds every triangle and line, so that the coverage and the
//!    interpolation of a fragment fit 64-bit integers (rule 40). The place of the viewport has
//!    no limit.
//! 8. A NaN given to a clamped argument is stored as 0, and one given where the
//!    specification asks for a positive or non-negative number is `INVALID_VALUE`. The
//!    specification does not define either case.
//! 9. One error flag (§2.5 allows several).
//! 10. Arithmetic is IEEE 754 in software (`top-softfloat`), rounded to nearest, so every host
//!     gets the same bits. The specification asks for about one part in 10^5 (§2.1.1) and
//!     leaves the rest open. State is binary32 and a matrix product rounds after each step. A
//!     command that computes a matrix (rotation, frustum, orthographic) works in binary64 and
//!     rounds each element once. Angles are reduced exactly, so quarter turns are exact.
//! 11. A rotation about an axis of zero length changes nothing. The specification divides by
//!     that length and does not say what follows.
//! 12. A draw with a negative first element is `INVALID_VALUE`, as §2.8 recommends.
//! 13. Array data needs no alignment. The specification puts that duty on the program and does
//!     not say what follows when it fails.
//! 14. A buffer object created without data holds zeros; the specification leaves its
//!     contents undefined.
//! 15. New names are the lowest unused ones. The specification asks only for unused. A name takes
//!     a record of the driver's memory ([`heap::SLOTS`]); without one the command is
//!     `OUT_OF_MEMORY`.
//! 16. Normals go through the inverse of the upper 3 × 3 of the model-view matrix, one of the
//!     two forms §2.10.3 allows, and are rescaled by the factor of that matrix, not one per
//!     normal. A singular matrix has no inverse; its cofactors stand in, which keep the
//!     direction of the normal of a flattened surface.
//! 17. The colour of a vertex and its fog factor are computed in binary64 and rounded once.
//!     Powers and exponentials come from integer series, so they too are the same on every
//!     host. A vector of zero length has no direction and stays zero, and 0 to the power 0
//!     is 1.
//! 18. The fog distance is the distance to the eye, as §3.8 defines it, and not the `|z|` it
//!     allows as an approximation. Linear fog with equal start and end, which the
//!     specification leaves undefined, is clear before that distance and solid from it on.
//! 19. Clipping is against the six planes of the view volume, in the order left, right,
//!     bottom, top, near, far. A crossing is computed from the inner end of the edge, in
//!     binary64 and rounded once, so two triangles with a common edge get the same point.
//!     A primitive with a coordinate that is not finite, or with a corner in the eye itself
//!     (`w` = 0: it is seen edge-on), is not drawn.
//! 20. Window x and y have 4 fraction bits ([`limits::SUBPIXEL_BITS`]), rounded to nearest.
//!     Facing uses these rounded coordinates, the ones that are rasterised.
//! 21. A polygon covers a pixel when the pixel's centre is inside it, computed exactly in
//!     integers of 64 bits. A centre on an edge belongs to the polygon when that edge is a left edge or
//!     a horizontal top edge, with y upwards. Of two polygons with a common edge one alone
//!     has it as such, so the pixel is drawn once.
//! 22. Colours, fog and texture coordinates are interpolated with the division by `w`
//!     (equation 3.6), depth without it, as §3.5.1 demands. For each triangle the values of
//!     the corners become integers: 1 / w, s with t, and q each in the unit that gives the
//!     largest of them 29 bits. A fragment gives each corner a share with 30 fraction bits;
//!     the first corner takes what the other two, rounded down, leave of 1, so a constant
//!     stays what it is. s, t and q take part in this alone, and s and t are divided by q
//!     afterwards. A `q` of zero, where the specification leaves the result undefined, counts as
//!     the smallest number above zero, and one below zero goes through the same division.
//! 23. A texture keeps the component widths it was given: a 5:6:5 image stays 5:6:5, and a
//!     sub-image of another type is rounded to them. An image without data holds zeros. Images,
//!     buffer objects and the surface share one memory ([`heap`]), for this console the 8 MB that
//!     its software sets aside for 3D graphics ([`limits::GRAPHICS_BYTES`], from the guide).
//!     What does not fit is `OUT_OF_MEMORY` and changes nothing. An image takes the bytes it was
//!     given, without the fill of its rows; a paletted one those of its texels in the format of
//!     its palette. A pixel of the surface takes 5: colour, depth, and one for the stencil
//!     value. How the console's driver used this memory, and so where it failed, is U-5433.
//! 24. The level of detail is the ideal one of equation 3.14, from the derivatives at the centre
//!     of each pixel and not from differences between pixels. Its logarithms have 12 fraction
//!     bits and it is rounded to 8. A texel position is rounded to 1/256 of a texel before the
//!     filter, for the nearest texel too, so that a position on the border of two texels is
//!     there on every triangle. The weights of the filters, between texels and between levels,
//!     are these 8 bits.
//! 25. The result of each texture unit is clamped to [0, 1] and rounded to 16 fraction bits before
//!     the next unit; products, sums and scales inside a unit are exact. `DECAL` with a base
//!     format of alpha or luminance, which the specification leaves undefined, passes the
//!     incoming colour through. So does a unit whose combiner names, through the crossbar, a
//!     unit without a usable texture.
//! 26. A colour has 8 bits per component on its way to the framebuffer, and so has the alpha
//!     test: the developer guide says that the graphics core's pixel path is 32 bits wide.
//!     Depth is rounded to the 16 bits of its buffer before the test.
//! 27. Blending is computed exactly, from the 8 bits of the fragment and the 5 or 6 bits of the
//!     pixel, and rounded once to 8 bits. The pixel has no alpha, so its alpha is 1.
//! 28. Dithering compares the fraction with 1/8, 5/8, 7/8 and 3/8 in a square of two pixels. Four
//!     levels are the most that leave a 5:6:5 image unchanged when it is drawn with dithering,
//!     which is on at the start.
//! 29. The first contents of every buffer are zeros.
//! 30. A draw reads its vertices as the primitives need them, in order. When an array reaches
//!     outside its memory, the draw ends there and the primitives before it stay drawn. Vertices
//!     left over at the end are not read. A draw without a vertex array draws nothing.
//! 31. A draw leaves the current colour, normal and texture coordinates as they were. The
//!     specification makes them undefined when their array is enabled (§2.8).
//! 32. Points and lines are 1 to 1024 pixels wide ([`limits::MAX_WIDTH`]), and smooth lines,
//!     smooth points and point sprites have any width in steps of 1/16 pixel. The console's
//!     limits are not documented. A limit below them would spoil pictures; one above them
//!     only shows in a program that asks for more than the console had. When the
//!     minimum of the point parameters is above the maximum, the maximum decides.
//! 33. The coverage of a pixel by a smooth point or line is the share of its 16 × 16 sub-pixel
//!     squares whose centre is inside the shape. A pixel without one gets no fragment.
//! 34. A plain line draws the pixels of the diamond-exit rule itself, computed exactly in
//!     integers, with the ends moved as §3.4.1 describes. The copies that make a line wide have
//!     the values of the lowest one. Values along a line are held between those of its ends:
//!     the centre of the first or last pixel can be a little beyond them.
//! 35. The polygon offset takes the slope of equation 3.7, from the rounded corners of the
//!     clipped polygon, and counts units of 1/65535, one step of the depth buffer. It is rounded
//!     to the 13 fraction bits of a fragment's depth. Depth is clamped after it is added.
//! 36. Besides `RGBA` in bytes, pixels are read as `RGB` in 5:6:5, which is what the colour buffer
//!     holds. The specification lets the implementation choose this second format (§4.3.1); the
//!     console's is not documented.
//! 37. A pixel outside the surface is read as black, by `glReadPixels` and by the copies to a
//!     texture. A read of more bytes than the machine has is `OUT_OF_MEMORY`.
//! 38. A copied image keeps the 5:6:5 of the framebuffer, and a luminance the 5 bits of red.
//! 39. `OES_draw_texture` draws every pixel that its rectangle touches, as the extension says, so
//!     rectangles with a common edge inside a pixel both draw that pixel. The numbers of a crop
//!     rectangle are whole texels in every form of `glTexParameter`: those of the fixed-point
//!     form are not divided by 65536, and those of the float form are rounded.
//! 40. The fragment stage computes in signed 64-bit integers alone, so that a GPU can do the same
//!     (ADR-0068 §6.2). No value reaches 2^63. Rounding is to the nearest and of two to the
//!     upper one, unless a rule says otherwise. The formats are those of [`fixed`]:
//!     - an edge or the weight of a corner is at most 2^32 in a triangle and 2^33 in a line, in
//!       squares of 1/16 pixel;
//!     - a colour component and a fog factor have 16 fraction bits, 1 included;
//!     - a texture coordinate has 32 fraction bits and stops at 2^30 images from the origin;
//!     - a depth counts steps of the depth buffer, with 13 fraction bits.
//!
//!     What does not change from fragment to fragment comes from binary64 (rule 10), rounded
//!     once to these formats.
//!
//! # Open rules
//!
//! None. Every choice that the specification leaves to the implementation, for what is
//! implemented here, is one of the numbered rules above. What the console does for each is
//! U-5431.
//!
//! # Known unknowns
//!
//! - U-5431: what the console's graphics core does for each open rule above. Nothing in this
//!   cut depends on it.
//! - U-5433: how the console's driver divided its memory, and where it ran out of it.
//! - The vendor's compressed texture formats are decoded as the vendor's own tool does
//!   ([`atitc`]). Whether the graphics core rounds in the same way is part of U-5431.
//! - The console's maximum viewport size (rule 7) and its largest points and lines (rule 32) are
//!   not documented.
//! - Which state queries the console answers ("some", per the guide) is not listed.
//!
//! # References
//!
//! - Khronos Group, *OpenGL ES Common/Common-Lite Profile Specification* 1.1.12, chapter 2
//!   (operation), chapter 3 (rasterisation), chapter 4 (per-fragment operations), chapter 6
//!   (state tables 6.3 to 6.24: initial values).
//! - Khronos Group, `gl.h` for OpenGL ES 1.1 (public header: enumerant values).
//! - Khronos Group, *Native Platform Graphics Interface* (EGL) 1.1.02: §3.1 (errors).
//! - Khronos extension registry: `OES_draw_texture`, `OES_matrix_palette`,
//!   `OES_point_sprite`, `OES_point_size_array`, `AMD_compressed_ATC_texture`.
//! - `docs/research/zeebo/README.md` §2.4, §2.5; `docs/research/zeebo/plan.md` D8, phase G.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::struct_excessive_bools,
    reason = "each enable flag of the specification is its own boolean state variable"
)]
#![allow(
    clippy::cast_possible_wrap,
    reason = "surface dimensions are small positive constants stored in the signed fields of the specification"
)]

extern crate alloc;

pub mod array;
pub mod assembly;
pub mod atitc;
pub mod blend;
pub mod buffer;
pub mod client;
pub mod clip;
pub mod consts;
pub mod draw;
pub mod egl;
pub mod environment;
pub mod fixed;
mod fog;
pub mod framebuffer;
pub mod heap;
pub mod interpolate;
pub mod light;
pub mod limits;
pub mod line;
pub mod matrix;
mod names;
pub mod objects;
pub mod output;
pub mod parameter;
pub mod pipeline;
pub mod point;
pub mod raster;
pub mod read;
mod real;
mod replay;
pub mod sample;
pub mod set;
pub mod state;
pub mod texture;
pub mod transform;
pub mod window;

#[cfg(test)]
mod tests;
