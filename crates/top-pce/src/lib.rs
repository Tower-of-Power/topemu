// SPDX-License-Identifier: MPL-2.0
//! PC Engine, `TurboGrafx`-16 and SuperGrafx hardware modules (ADR-0033).
//!
//! Each module is one physical unit or connector of the family. Cards and
//! their mappers are in `top_cart::pce::card`. The machine that joins the
//! units, its run loop and its state wiring are in `top_core::pce`, which
//! re-exports the public items of this crate. The board specification is the
//! header of `crates/top-core/src/pce/board.rs`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
// Moving family-internal items across a crate boundary makes them public.
#![allow(
    clippy::missing_errors_doc,
    clippy::missing_panics_doc,
    clippy::must_use_candidate,
    clippy::new_without_default
)]

extern crate alloc;

pub mod cd;
pub mod clock;
pub mod decode;
mod error;
pub mod expansion;
pub mod input;
pub mod ld;
pub mod port;
pub mod profile;
pub mod sound;
pub mod tennokoe2;
pub mod video;

pub use error::PceError;
