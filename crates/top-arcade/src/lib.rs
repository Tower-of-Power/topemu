// SPDX-License-Identifier: MPL-2.0
//! Arcade declarations and deterministic ROM assembly (ADR-0075).
//! The host supplies members by content. This crate has no archive or file I/O.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
pub mod cabinet;
pub mod driver;
pub mod nvram;
pub mod romset;
pub mod video;
pub use cabinet::*;
pub use driver::*;
pub use nvram::*;
pub use romset::*;
pub use video::*;

#[cfg(test)]
mod tests;
