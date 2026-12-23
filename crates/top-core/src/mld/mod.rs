// SPDX-License-Identifier: MPL-2.0
//! Mega LD assembly glue and re-exports (ADR-0017).
//!
//! The hardware lives in two crates. `top-laseractive` is the player that the
//! Sega PAC and the NEC PAC share; `top-mld` is the Sega PAC. Their module
//! headers hold the contracts. The MMI media format is documented in
//! `top-content`'s `mmi` module.
//!
//! # Unit inventory
//!
//! No unit here touches the scheduler. The machine is
//! `System<MdCd>` with `CdBoard::SegaPac`: the Mega CD composition owns the
//! run loop, state chunk, clocks and Sub bus, and lends the PAC its window.
//!
//! ```text
//! Physical unit              Where                        Kernel  Neighbours it names
//! LaserDisc drive, stops     top_laseractive::transport   no      none
//! Disc side, both streams    top_laseractive::media       no      top-disc
//! Disc field codes           top_laseractive::vbi         no      none
//! Disc picture identity      top_laseractive::picture     no      none
//! PD6103A register window    top_mld::bridge              no      top-laseractive, top-disc
//! Disc sound routing         top_mld::audio               no      top-audio
//! Overlay mix, field tracks  top_mld::video               no      top-laseractive
//! PAC boot ROM               top_mld::firmware            no      top-mcd (CdRegion)
//! Sub-bus PAC select         top_mld (sub_address)        no      none
//! PAC tracks in MD output    output                       no      md (MdOutput)
//! PAC board assembly         mcd (mod, pac, sub)          yes     owned by the Mega CD assembly
//! ```
//!
//! Connectors: the PAC slot is `CdBoard` plus `Option<Bridge>` in `mcd`; the
//! disc tray is `LdSide`. The PC Engine's NEC PAC (`pce::ld`) reuses
//! `transport`, `LdSide` and `manifest_digest` through this module.
mod output;

#[cfg(test)]
pub(crate) use top_laseractive::Transport;
pub use top_laseractive::{LdFormat, LdRegion, LdRegions, LdSide, PictureKey};
pub(crate) use top_laseractive::{manifest_digest, transport};
pub(crate) use top_mld::{Access, Bridge, Levels, Tracks, VideoInput, WINDOW, sub_address};
pub use top_mld::{LdLine, LdMix, LdRun, LdVideo, SegaPacBios};

pub(crate) const PROFILE: &str = "mld-sega-pac-ntsc-c4";
