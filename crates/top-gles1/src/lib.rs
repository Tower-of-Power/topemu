// SPDX-License-Identifier: MPL-2.0
//! `top-gles1` — the OpenGL ES 1.x fixed-function pipeline as a machine component.
//!
//! # Overview
//!
//! Zeebo games draw through OpenGL ES 1.0 Common profile plus most of 1.1 exposed as
//! extensions (`docs/research/zeebo/README.md` §2.5). Plan decision D8 makes that pipeline a
//! component of its own: the state machine as the specification writes it, an exact
//! software rasteriser that is the truth, and draw-list emission for a GPU renderer later.
//! Points, lines and the draw command that joins the stages do not exist yet (phase G of the
//! plan). What there is:
//!
//! - State: [`state`] (every table of the specification's state chapter as a savestate
//!   structure with its initial value), [`client`] (vertex arrays and buffer bindings), [`egl`]
//!   (display, surface, context and post, with rules of its own), [`consts`] (enumerant
//!   values) and [`limits`] (what this machine's implementation offered).
//! - Commands: [`set`] (those that only check and store, and the error flag), [`matrix`],
//!   [`array`] (vertex arrays and draw checks), [`buffer`], [`light`] and
//!   [`texture`] (objects, images and completeness). [`parameter`] converts the
//!   argument types of the fixed-point and float forms.
//! - The vertex stage: [`transform`] takes a vertex to clip coordinates, with its colours from
//!   the lighting equation ([`light`]) and its fog factor. [`assembly`] groups vertices
//!   into points, lines and triangles, [`clip`] cuts them to the view volume, and [`window`]
//!   gives window coordinates, facing and culling.
//! - Rasterisation: [`raster`] finds the pixels of a polygon and [`interpolate`] the values at
//!   each of them. [`sample`] filters a texture and [`environment`] combines it with the
//!   fragment's colour.
//! - Fragments to pixels: [`output`] tests a fragment and writes it to the [`framebuffer`],
//!   through [`blend`] when that is enabled.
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
//! 7. No maximum is applied to the viewport size. The specification asks for one at least
//!    as large as the display (§2.10.1); the console's is not documented, and a wrong limit
//!    would change pictures that no limit leaves right.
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
//!     contents undefined. All buffers together are limited to the machine's memory
//!     ([`limits::BUFFER_BYTES`]), so that the result does not depend on the host.
//! 15. New buffer names are the lowest unused ones. The specification asks only for unused.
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
//!     integers. A centre on an edge belongs to the polygon when that edge is a left edge or
//!     a horizontal top edge, with y upwards. Of two polygons with a common edge one alone
//!     has it as such, so the pixel is drawn once.
//! 22. Colours, fog and texture coordinates are interpolated with the division by `w`
//!     (equation 3.6), depth without it, as §3.5.1 demands. The weights are computed in
//!     binary64 and each value is rounded once. A texture coordinate `q` of zero or less,
//!     which the specification leaves undefined, goes through the same division.
//! 23. A texture keeps the component widths it was given: a 5:6:5 image stays 5:6:5, and a
//!     sub-image of another type is rounded to them. An image without data holds zeros. All
//!     images together are limited to the machine's memory, counted as the program gave them,
//!     and apart from the buffer objects ([`limits::BUFFER_BYTES`]).
//! 24. The level of detail is the ideal one of equation 3.14, from exact derivatives at the
//!     centre of each pixel, with 48 fraction bits. Filter weights are not reduced: a sample
//!     is computed in binary64 and rounded once.
//! 25. The result of each texture unit is clamped to [0, 1] and rounded to binary32 before the
//!     next unit. `DECAL` with a base format of alpha or luminance, which the specification
//!     leaves undefined, passes the incoming colour through. So does a unit whose combiner
//!     names, through the crossbar, a unit without a usable texture.
//! 26. A colour has 8 bits per component on its way to the framebuffer, and so has the alpha
//!     test: the developer guide says that the graphics core's pixel path is 32 bits wide.
//!     Depth is rounded to the 16 bits of its buffer before the test.
//! 27. Blending is computed exactly, from the 8 bits of the fragment and the 5 or 6 bits of the
//!     pixel, and rounded once to 8 bits. The pixel has no alpha, so its alpha is 1.
//! 28. Dithering compares the fraction with 1/8, 5/8, 7/8 and 3/8 in a square of two pixels. Four
//!     levels are the most that leave a 5:6:5 image unchanged when it is drawn with dithering,
//!     which is on at the start.
//! 29. The first contents of every buffer are zeros.
//!
//! # Open rules (what the specification leaves to the implementation)
//!
//! Section numbers are those of the OpenGL ES 1.1.12 specification. No choice is made
//! here: the ticket that implements a stage picks one, moves it to the numbered rules above
//! and says why. What the console does for each is U-5431.
//!
//! - O1. Closed: rule 20.
//! - O2. Closed: rule 21.
//! - O3. Lines: any algorithm within one unit and one fragment of the diamond-exit rule, with
//!   one fragment per major-axis step and no gap or double at a shared end (§3.4.1).
//! - O4. Points and lines: the size and width ranges, and the gradations of the smooth ones
//!   (§3.3, §3.4.2, table 6.21); how coverage of smooth primitives is computed (§3.2).
//! - O5. Closed: rule 22.
//! - O6. Depth: the smallest resolvable difference `r` used by the polygon offset (§3.5.2).
//! - O7. Closed: rule 24. Lines (equation 3.15) come with the lines.
//! - O8. Closed: rule 24. Mipmap generation has no filter here, because the console has none
//!   (rule 5).
//! - O9. Closed: rule 23.
//! - O10. Closed: rules 4 and 18.
//! - O11. Closed: rule 26.
//! - O12. Closed: rule 28. Without dithering the component is truncated, which is not open.
//! - O13. Results the specification calls undefined: an attenuated point size with minimum
//!   above maximum (§3.3) and pixels read from outside the framebuffer (§4.3.1). For the first
//!   contents of the buffers, rule 29.
//!
//! # Known unknowns
//!
//! - U-5431: what the console's graphics core does for each open rule above. Nothing in this
//!   cut depends on it.
//! - The vendor's compressed texture formats are decoded as the vendor's own tool does
//!   ([`atitc`]). Whether the graphics core rounds in the same way is part of U-5431.
//! - The console's maximum viewport size (rule 7) is not documented.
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
pub mod egl;
pub mod environment;
mod fog;
pub mod framebuffer;
pub mod interpolate;
pub mod light;
pub mod limits;
pub mod matrix;
mod names;
pub mod output;
pub mod parameter;
pub mod raster;
mod real;
pub mod sample;
pub mod set;
pub mod state;
pub mod texture;
pub mod transform;
pub mod window;

#[cfg(test)]
mod tests;
