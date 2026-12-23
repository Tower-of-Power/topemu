// SPDX-License-Identifier: MPL-2.0
//! Mega LD Sega PAC, modelled at the PD6103A interface (ADR-0017).
//!
//! [`bridge`] is the register bank, [`video`] field acceptance, projection
//! and keying, [`audio`] the disc-sound routing and [`firmware`] the PAC boot
//! ROMs. The `LaserDisc` drive behind the bridge is `top-laseractive`.
//!
//! The PAC contains a Mega CD, so this crate may name `top-mcd`. The machine
//! assembly, its run loop and its state chunk stay in `top-core::mcd`;
//! `top-core::mld` re-exports these items so existing paths keep working.
//! This crate must not depend on `top-core`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
// Moving family-internal items across a crate boundary makes them public.
#![allow(
    clippy::missing_errors_doc,
    clippy::missing_panics_doc,
    clippy::must_use_candidate
)]

extern crate alloc;

pub mod audio;
pub mod bridge;
pub mod firmware;
pub mod video;

pub use audio::Levels;
pub use bridge::{Access, Bridge, VideoInput};
pub use firmware::SegaPacBios;
pub use video::{LdLine, LdMix, LdRun, LdVideo, Tracks};

/// Keep the PAC select distinct from all ordinary 20-bit sub-bus aliases.
#[allow(clippy::inline_always)] // Fold the ordinary board to its 20-bit mask at each decode site.
#[inline(always)]
pub const fn sub_address<const PAC: bool>(addr: u32) -> u32 {
    if PAC && addr & 0x00ff_0000 == 0x00fd_0000 {
        addr & 0x00ff_ffff
    } else {
        addr & 0x000f_ffff
    }
}

/// Sub-bus addresses that select the PAC, after [`sub_address`].
pub const WINDOW: core::ops::RangeInclusive<u32> = 0xfd_0000..=0xfd_ffff;

#[cfg(test)]
mod tests;
