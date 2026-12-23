// SPDX-License-Identifier: MPL-2.0
//! Pioneer `LaserActive` player: the `LaserDisc` drive that every PAC plugs into.
//!
//! The player is hardware of its own, not part of a console. The Sega PAC
//! (`top-mld`) and the NEC PAC (`top-pce::ld`) both drive it.
//!
//! - [`transport`]: pickup position, seeks, playback modes and stops.
//! - [`media`]: one disc side with its digital, analog and field-code streams,
//!   and the digest of an admitted set.
//! - [`vbi`]: the resident field codes of a side.
//! - [`picture`]: identity of one stored disc picture.
//!
//! The CD media types come from `top-disc`. Registers, mix and sound routing
//! belong to each PAC. This crate knows no console and must not depend on
//! `top-core` or a family crate.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
// Moving formerly crate-internal items across a crate boundary makes them public.
#![allow(
    clippy::missing_errors_doc,
    clippy::missing_panics_doc,
    clippy::must_use_candidate
)]

extern crate alloc;

pub mod media;
pub mod picture;
#[cfg(test)]
mod test_media;
pub mod transport;
pub mod vbi;

pub use media::{LdFormat, LdRegions, LdSide, manifest_digest};
pub use picture::{LdRegion, PictureKey};
pub use transport::Transport;
pub use vbi::{PictureVbi, VbiEntry, VbiField, VbiTable};
