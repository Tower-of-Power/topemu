// SPDX-License-Identifier: MPL-2.0
//! # `PowerVR2` memory and parameter formats
//!
//! **Used in:** the graphics block of the Sega Dreamcast system chip.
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
//! | [`param`] | Tile accelerator input: control word, global and vertex parameters |
//! | [`region`] | Region array and object lists |
//! | [`texture`] | The two views of texture memory, texture formats, twiddled order |
//!
//! ## Known unknowns
//!
//! - U-5222: mip-map level offsets and texture format code 7 (resolved by
//!   Sega's *System Architecture* §§3.6.2.4, 3.7.9.3).
//! - U-5225: object-list entry code 110.
//!
//! ## References
//!
//! Each module lists its own.

#![no_std]
#![forbid(unsafe_code)]

pub mod param;
pub mod region;
pub mod texture;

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
