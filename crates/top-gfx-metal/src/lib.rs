// SPDX-License-Identifier: MPL-2.0
//! `PowerVR2` pictures drawn by a Metal device, equal to `top-pvr2`.
//!
//! [`MetalRenderer`] takes the same [`Snapshot`] as [`top_pvr2::frame::render`]
//! and writes the same bytes. It has no window and no layer. The crate is empty
//! on systems other than macOS.
//!
//! ## Overview
//!
//! 1. The host walks the region array with the model's own
//!    [`Series`](top_pvr2::series::Series) and
//!    lists the primitives of each tile (`plan`).
//! 2. A compute kernel sets up every primitive for its tile: culling, limits,
//!    edges and depth plane.
//! 3. A second kernel runs once per pixel of each tile. It goes through the
//!    passes of the tile in the order of the hardware and keeps depth, tag and
//!    both accumulation buffers in its own registers.
//! 4. The host gives the accumulation buffers to the model's scaler, which
//!    filters, dithers and packs them into the frame buffer.
//!
//! [`open`] gives the renderer to a machine as a
//! [`FrameRenderer`](top_pvr2::renderer::FrameRenderer). The Dreamcast session
//! owns it, and the machine calls it when `STARTRENDER` is written.
//!
//! ## Why compute and not the raster stages
//!
//! The model is defined per pixel: an edge is inclusive on every side, plane
//! equations are relative to the tile and rounded at every step, and depth ties
//! follow the order of the list. The fixed raster stage of a device has its own
//! coverage rule, vertex precision and interpolation, so it cannot give the same
//! bytes. A kernel does the model's operations in the model's order.
//!
//! ## Fast path
//!
//! This is a fast path in the sense of `docs/process/FAST-PATHS.md`.
//!
//! * **It replaces** `top_pvr2::{setup, isp, passes, shade, texture}`. The region
//!   walk, the scaler and the packer stay the model's.
//! * **Guard, per tile.** Metal rounds addition, subtraction, multiplication and
//!   division like IEEE 754, but may treat numbers under 2^-126 as zero (Metal
//!   Shading Language Specification 4.1, §8.1 and table 8.1). The kernels notice
//!   each operand or result in that range that could change the picture. The host
//!   then draws that tile with `top_pvr2::series::Canvas`.
//! * **Guard, per frame.** [`MetalRenderer::render`] refuses what it does not
//!   cover ([`Refusal`]) and leaves the memory as it was. The caller then uses
//!   `top_pvr2::frame::render`.
//! * **Guard, per device.** [`MetalRenderer::new`] compares the arithmetic of the
//!   device with [`top_pvr2::number::Real`] and refuses a device that disagrees.
//! * **Check.** `tests/parity.rs` compares all of the frame memory with the model
//!   for the parity corpus and for generated scenes, and the order of the
//!   stores.
//!
//! ## Known limits
//!
//! 1. Only the 8 MiB memory of the Dreamcast. The 16 MiB of NAOMI is refused.
//! 2. [`MetalRenderer::render_parts`] draws a finer picture for the host to show,
//!    up to [`MAX_SCALE`] times as wide and as high. It is the picture of the
//!    model for each part of a pixel, so the guards and the check are the same.
//!    A frame has a limited number of tiles for that ([`Refusal::TooManyRegions`]).
//!
//! ## References
//!
//! 1. `docs/adr/0096-gpu-3d-draw-path-and-frame-comparison.md`
//! 2. `docs/research/dc/plan.md`, decision D8
//! 3. Apple, "Metal Shading Language Specification", version 4.1

#![deny(unsafe_code)]
#![cfg(target_os = "macos")]

mod device;
mod lent;
mod plan;
mod probe;
mod renderer;

use core::fmt;

pub use lent::open;
pub use probe::SystemMetalProbe;
pub use renderer::MetalRenderer;

#[cfg(doc)]
use top_pvr2::scene::Snapshot;

/// The finest picture is this many times as wide and as high as the native one.
pub const MAX_SCALE: u32 = 4;

/// Why there is no renderer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MetalError {
    /// The system has no Metal device.
    NoDevice,
    /// The kernels did not compile.
    Compile(String),
    /// The device does not calculate like the model.
    Arithmetic,
    /// The device reported an error.
    Device(String),
}

impl fmt::Display for MetalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoDevice => f.write_str("no Metal device"),
            Self::Compile(error) => write!(f, "the Metal kernels did not compile: {error}"),
            Self::Arithmetic => f.write_str("the Metal device does not round like the model"),
            Self::Device(error) => write!(f, "Metal device error: {error}"),
        }
    }
}

impl std::error::Error for MetalError {}

/// Why a frame has to be drawn in software. The memory is as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A memory is not the 8 MiB of the Dreamcast, or there is not one for each
    /// part of a pixel.
    Memory,
    /// The background depth is under 2^-126.
    BackgroundDepth,
    /// The lists of all tiles together have more primitives than the buffers
    /// take.
    TooManyPrimitives,
    /// The region array has more entries than the buffers take, or its tiles
    /// write more pictures.
    TooManyRegions,
    /// The scale is not from 1 to [`MAX_SCALE`].
    Scale,
    /// The device failed during the frame.
    Device(MetalError),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Memory => f.write_str("the memory is not 8 MiB"),
            Self::BackgroundDepth => f.write_str("the background depth is subnormal"),
            Self::TooManyPrimitives => f.write_str("the frame has too many primitives"),
            Self::TooManyRegions => f.write_str("the frame has too many regions"),
            Self::Scale => f.write_str("the scale is out of range"),
            Self::Device(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Refusal {}

impl From<MetalError> for Refusal {
    fn from(error: MetalError) -> Self {
        Self::Device(error)
    }
}

/// What it took to draw a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameReport {
    /// Tiles of the frame.
    pub tiles: usize,
    /// Tiles that the guard gave back to the model.
    pub software_tiles: usize,
    /// Primitives, counted once in each tile that lists them.
    pub primitives: usize,
}
