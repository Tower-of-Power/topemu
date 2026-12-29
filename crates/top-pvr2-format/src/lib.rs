// SPDX-License-Identifier: MPL-2.0
//! # `PowerVR2` memory and parameter formats
//!
//! **Used in:** the graphics block of the Sega Dreamcast (8 MiB VRAM), Sega
//! NAOMI / NAOMI 2 (16 MiB VRAM per CLX2), and Sammy Atomiswave (8 MiB VRAM).
//! (Dreamcast: official; NAOMI 16 MiB population: single-source via
//! `docs/research/naomi/README.md`, `docs/research/naomi/plan.md` §2.2, and
//! `docs/unknowns/U-5841-naomi-vram-banks.md`)
//!
//! ## Overview
//!
//! The tile accelerator writes display lists into texture memory and the
//! renderer reads them back. Both need the same formats, and neither may
//! depend on the other. This library holds those formats and nothing else:
//! types, field access and address arithmetic. It has no clock, no bus and
//! no memory.
//!
//! | Module | Content |
//! |---|---|
//! | [`geometry`] | Physical VRAM capacity (8 MiB / 16 MiB) and wide/narrow bank translation |
//! | [`param`] | Tile accelerator input: control word, global and vertex parameters |
//! | [`region`] | Region array and object lists |
//! | [`texture`] | The two views of texture memory, texture formats, twiddled order |
//!
//! ## Known unknowns
//!
//! - U-5222: mip-map level offsets and texture format code 7 (resolved by
//!   Sega's *System Architecture* §§3.6.2.4, 3.7.9.3).
//! - U-5225: object-list entry code 110.
//! - U-5841: bank and page bit assignment in the 16 MiB NAOMI narrow VRAM
//!   view.
//!
//! ## References
//!
//! Each module lists its own.

#![no_std]
#![forbid(unsafe_code)]

pub mod geometry;
pub mod param;
pub mod region;
pub mod texture;

pub use geometry::VramGeometry;

/// Extracts `width` bits (1 to 31) of `word` starting at bit `lo`.
#[must_use]
pub const fn bits(word: u32, lo: u32, width: u32) -> u32 {
    (word >> lo) & ((1 << width) - 1)
}

/// Tests bit `n` of `word`.
#[must_use]
pub const fn bit(word: u32, n: u32) -> bool {
    word & (1 << n) != 0
}
