// SPDX-License-Identifier: MPL-2.0
//! NES, Famicom and Dendy hardware modules (ADR-0029).

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
// Moving family-internal items across a crate boundary makes them public.
#![allow(clippy::missing_panics_doc, clippy::must_use_candidate)]

extern crate alloc;

pub mod family_basic;
pub mod joy;
pub mod profile;
