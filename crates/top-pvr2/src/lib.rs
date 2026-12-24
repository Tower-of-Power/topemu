// SPDX-License-Identifier: MPL-2.0
//! # `PowerVR2` renderer
//!
//! **Used in:** the Holly chip of the Sega Dreamcast. The part of the chip that
//! the processor sees (registers, tile accelerator, video output) is
//! `top-holly`.
//!
//! **Status:** the reader of the display list, and the depth and shading stages
//! for the background and opaque polygons. No punch-through or translucent
//! polygons, modifier volumes or frame buffer yet.
//!
//! ## Overview
//!
//! A render starts with a write to `STARTRENDER`. The renderer then walks the
//! region array, one entry per tile of 32 by 32 pixels, and draws the object
//! lists that the entry names. (official \[1] §3.7, confidence high)
//!
//! This crate gets the whole input as a [`scene::Snapshot`]: the texture memory
//! and the registers of that moment. It keeps nothing between renders, so a
//! render can run on another thread, and a GPU renderer can take the same input
//! and be compared with this one.
//!
//! | Module | Content |
//! |---|---|
//! | [`scene`] | the snapshot, the region array walk, the object lists |
//! | [`number`] | arithmetic with the same result on every host |
//! | [`params`] | triangles, quads and their attributes from the stored parameters |
//! | [`setup`] | plane equations, culling and coverage |
//! | [`isp`] | depth and visible primitive of each pixel of a tile |
//! | [`texture`] | texel formats and filters |
//! | [`shade`] | colours, fog and the blend unit |
//!
//! ## Known unknowns
//!
//! U-5223 (precision), U-5239 (mip-map level and bump maps), U-5225 (object code `110`), U-5227 (sort, fog, dither,
//! scaler), U-5237 (lists without an end) and U-5238 (coverage of edges).
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*, developer
//!    documentation, 2 September 1999.

#![no_std]
#![forbid(unsafe_code)]

pub mod isp;
pub mod number;
pub mod params;
pub mod scene;
pub mod setup;
pub mod shade;
pub mod texture;
