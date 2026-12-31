// SPDX-License-Identifier: MPL-2.0
//! # `PowerVR2` renderer
//!
//! **Used in:** the Holly / CLX2 chip of the Sega Dreamcast (8 MiB VRAM),
//! Sega NAOMI and NAOMI 2 (16 MiB VRAM per CLX2), and Sammy Atomiswave (8 MiB
//! VRAM). The part of the chip that the processor sees (registers, tile
//! accelerator, video output) is `top-holly`. (Dreamcast: official \[1]; NAOMI
//! 16 MiB population: single-source \[2], U-5841)
//!
//! **Status:** draws all lists of a display list into the frame buffer. What
//! is missing is listed in the module headers.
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
//! | [`passes`] | punch-through and translucent polygons, modifier volumes |
//! | [`texture`] | texel formats and filters |
//! | [`cache`] | decoded texture cache with VRAM page and palette invalidation |
//! | [`shade`] | colours, fog and the blend unit |
//! | [`series`] | a render as jobs of one tile each |
//! | `scale` | horizontal averaging, vertical filtering and interlace |
//! | [`frame`] | the whole render, and the frame buffer formats |
//! | [`readout`] | frame buffer pixels to 24-bit colours |
//! | [`renderer`] | the place of a renderer that draws the same frames on a device |
//!
//! ## Known unknowns
//!
//! U-5223 (precision), U-5239 (mip-map level and bump maps), U-5225 (object
//! code `110`), U-5227 (sort, fog, dither, scaler), U-5237 (lists without an
//! end), U-5238 (coverage of edges), U-5242 (`fb_concat` for green), U-5243
//! (buffers at the start of a tile), U-5246 (bump-map and `YUV422` pipeline
//! edge cases), U-5247 (`SuperSample`, `mipmap_d_adjust = 0`, and trilinear
//! pass weighting edge cases), and U-5841 (bank and page bit assignment in the
//! 16 MiB NAOMI narrow VRAM view).
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*, developer
//!    documentation, 2 September 1999.
//! 2. `docs/research/naomi/README.md` §§1, 3, `docs/research/naomi/plan.md`
//!    §2.2, and `docs/unknowns/U-5841-naomi-vram-banks.md` (16 MiB CLX2 VRAM
//!    geometry, citing MAME `src/mame/sega/naomi.cpp:1313–1320,1532–1537` and
//!    Flycast `core/hw/pvr/pvr_mem.h:21–34`).

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub use top_pvr2_format::VramGeometry;

pub mod cache;
pub mod frame;
pub mod isp;
pub mod number;
pub mod params;
pub mod passes;
pub mod readout;
pub mod renderer;
mod scale;
pub mod scene;
pub mod series;
pub mod setup;
pub mod shade;
pub mod texture;

pub use cache::{CacheStats, TextureCache};
