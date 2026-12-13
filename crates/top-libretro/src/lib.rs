// SPDX-License-Identifier: MPL-2.0
//! The software libretro core for `TopEmu`. The published ABI permits one
//! session per library image. All data below the adapter is host-independent.
#![deny(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]
#![allow(clippy::missing_safety_doc)] // Entry points implement the libretro.h contract.

#[allow(unsafe_code)]
mod ffi;
pub use ffi::*;
