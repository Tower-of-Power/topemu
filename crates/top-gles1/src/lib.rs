// SPDX-License-Identifier: MPL-2.0
//! `top-gles1` — the OpenGL ES 1.x fixed-function pipeline as a machine component.
//!
//! # Overview
//!
//! Zeebo games draw through OpenGL ES 1.0 Common profile plus most of 1.1 exposed as
//! extensions (`docs/research/zeebo/README.md` §2.5). Plan decision D8 makes that pipeline a
//! component of its own: the state machine as the specification writes it, an exact
//! software rasteriser that is the truth, and draw-list emission for a GPU renderer later.
//! This cut holds the state only: [`consts`] (the enumerant values used by the state),
//! [`limits`] (what this machine's implementation offered) and [`state`] (every table of
//! the specification's state chapter as a savestate structure with its initial value).
//! [`client`] holds the vertex array state and [`egl`] the surface and context state.
//! There is no entry point, no transform and no rasteriser yet (phase G of the plan).
//!
//! # Numbered rules (choices the specification leaves to the implementation)
//!
//! 1. State scalars are held as the bit pattern of an IEEE 754 single ([`state::F`]). A
//!    fixed-point entry point stores `value / 65536` (specification §2.3). Whether the
//!    pipeline then computes in software floating point or host floating point is ticket
//!    G-03; no arithmetic on [`state::F`] exists in this cut.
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
//!
//! # Known unknowns
//!
//! - U-5431: rasterisation rules below the specification (sub-pixel bits, dither matrix,
//!   level-of-detail rounding, blend and truncation order). Nothing in this cut depends on
//!   them; the rasteriser tickets must number each choice here.
//! - The vendor compressed texture format is named in the guide but its bit layout was not
//!   sourced in this session; no constant for it is defined (ticket R-17).
//! - Which state queries the console answers ("some", per the guide) is not listed.
//!
//! # References
//!
//! - Khronos Group, *OpenGL ES Common/Common-Lite Profile Specification* 1.1.12, chapter 2
//!   (operation), chapter 3 (rasterisation), chapter 4 (per-fragment operations), chapter 6
//!   (state tables 6.3 to 6.24: initial values).
//! - Khronos Group, `gl.h` for OpenGL ES 1.1 (public header: enumerant values).
//! - Khronos extension registry: `OES_draw_texture`, `OES_matrix_palette`,
//!   `OES_point_sprite`, `OES_point_size_array`.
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

pub mod client;
pub mod consts;
pub mod egl;
pub mod limits;
pub mod state;

#[cfg(test)]
mod tests;
