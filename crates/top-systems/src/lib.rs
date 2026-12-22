// SPDX-License-Identifier: MPL-2.0
//! Public assembly facade for TopEmu consumers.
//! It re-exports the emulation kernel and its current machine API.
//! The family descriptor catalog arrives with the first external machine.

#![no_std]
#![forbid(unsafe_code)]

pub use top_core::*;
