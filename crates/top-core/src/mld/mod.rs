// SPDX-License-Identifier: MPL-2.0
//! Mega LD Sega PAC, modelled at the PD6103A interface (ADR-0017).
//!
//! The hardware contracts live in the submodule headers: the register
//! bridge in [`bridge`], `LaserDisc` transport and stops in [`transport`],
//! field acceptance/projection/keying in [`video`], and disc-sound routing
//! in [`audio`]. The MMI media format is documented in `top-content`'s
//! `mmi` module.
//!
//! # Unit inventory
//!
//! No unit here touches the scheduler. The machine is
//! `System<MdCd>` with `CdBoard::SegaPac`: the Mega CD composition owns the
//! run loop, state chunk, clocks and Sub bus, and lends this module its PAC
//! window.
//!
//! ```text
//! Physical unit              Module                  Kernel  Neighbours it names
//! PD6103A register window    bridge                  no      mcd (CdTrack)
//! LaserDisc drive, stops     transport               no      none
//! Disc sound routing         audio                   no      none
//! Disc picture identity      picture                 no      none
//! Overlay mix, field tracks  video                   no      none
//! PAC tracks in MD output    output                  no      md (MdOutput)
//! Disc side, both streams    media                   no      mcd (CdMedia, FrameSource, VbiTable)
//! PAC boot ROM               firmware                no      mcd (CdRegion)
//! Sub-bus PAC select         mod (sub_address)       no      none
//! PAC board assembly         mcd (mod, pac, sub)     yes     owned by the Mega CD assembly
//! ```
//!
//! Connectors: the PAC slot is `CdBoard` plus `Option<Bridge>` in `mcd`; the
//! disc tray is `LdSide`. The PC Engine's NEC PAC (`pce::ld`) reuses
//! `transport`, `LdSide` and `manifest_digest`. The player therefore needs a
//! neutral home, together with the CD media types, before it can leave this
//! crate.
mod audio;
pub(crate) use audio::Levels;
mod bridge;
mod firmware;
mod media;
mod output;
mod picture;
pub(crate) mod transport;
mod video;
pub(crate) use bridge::{Access, Bridge, VideoInput};
pub use firmware::SegaPacBios;
pub(crate) use media::manifest_digest;
pub use media::{LdFormat, LdRegions, LdSide};
pub use picture::{LdRegion, PictureKey};
pub(crate) use transport::Transport;
pub(crate) use video::Tracks;
pub use video::{LdLine, LdMix, LdRun, LdVideo};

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
