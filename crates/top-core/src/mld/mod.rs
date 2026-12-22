// SPDX-License-Identifier: MPL-2.0
//! Mega LD Sega PAC, modelled at the PD6103A interface (ADR-0017).
//!
//! The hardware contracts live in the submodule headers: the register
//! bridge in [`bridge`], `LaserDisc` transport and stops in [`transport`],
//! field acceptance/projection/keying in [`video`], and disc-sound routing
//! in [`audio`]. The MMI media format is documented in `top-content`'s
//! `mmi` module.
mod audio;
pub(crate) use audio::Levels;
mod bridge;
mod firmware;
mod media;
pub(crate) mod transport;
mod video;
pub(crate) use bridge::{Access, Bridge, VideoInput};
pub use firmware::SegaPacBios;
pub(crate) use media::manifest_digest;
pub use media::{LdFormat, LdRegions, LdSide};
pub(crate) use transport::Transport;
pub(crate) use video::Tracks;
pub use video::{LdLine, LdMix, LdRegion, LdRun, LdVideo, PictureKey};

pub(crate) const PROFILE: &str = "mld-sega-pac-ntsc-c4";

/// Keep the PAC select distinct from all ordinary 20-bit sub-bus aliases.
#[allow(clippy::inline_always)] // Fold the ordinary board to its 20-bit mask at each decode site.
#[inline(always)]
pub(crate) const fn sub_address<const PAC: bool>(addr: u32) -> u32 {
    if PAC && addr & 0x00ff_0000 == 0x00fd_0000 {
        addr & 0x00ff_ffff
    } else {
        addr & 0x000f_ffff
    }
}

pub(crate) const WINDOW: core::ops::RangeInclusive<u32> = 0xfd_0000..=0xfd_ffff;

#[cfg(test)]
mod tests;
