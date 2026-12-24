// SPDX-License-Identifier: MPL-2.0
//! `top-zeebo` — the Zeebo console profile.
//!
//! # Overview
//!
//! The Zeebo (2009, Brazil and Mexico) is a Qualcomm MSM7201A phone chipset in a console
//! box: an ARM11 application processor at 528 MHz, an Adreno 130 graphics core, 128 MB +
//! 32 MB of RAM, 1 GB of NAND flash, composite video out, USB gamepads, and a 3G modem
//! that was the only way content reached it. It runs BREW 4.0.2; games are BREW modules
//! (`docs/research/zeebo/README.md`).
//!
//! The machine built on this crate does not emulate the chipset (plan D1): it runs a
//! game's ARM code and re-implements the operating environment and OpenGL ES. This crate
//! holds the hardware side as a *profile*: the numbers and names that are properties of the
//! console. It does not name the operating environment; only the machine crate names both
//! and checks the limits of one against the other.
//!
//! - [`hardware`]: the inventory, for the debugger and the documentation of the machine.
//! - [`timing`]: clocks as exact rationals; the field grid a posted frame lands on.
//! - [`video`]: the surface a game draws and how it reaches the screen.
//! - [`pad`]: the gamepad as a USB HID part.
//!
//! # Memory map
//!
//! There is none at this boundary. A game sees a heap, a stack and interface objects; the
//! physical map of the chipset is not public and no game addresses it (research note
//! §2.2, §2.8). The guest address-space layout is a model decided with ticket L-05.
//!
//! # Numbered quirks
//!
//! 1. Both regions output 525 lines at 60000/1001 fields per second; Brazil encodes colour
//!    as PAL-M, Mexico as NTSC. A game cannot tell them apart through video.
//! 2. Games are asked to stay at or below 35 frames per second, because the picture
//!    flickers above that; there is no documented vertical-sync event (U-5430).
//! 3. Floating point is not hardware accelerated: the processor has no VFP and games use
//!    s15.16 fixed point or software floating point.
//! 4. A surface smaller or larger than 640 × 480 is scaled when it is posted
//!    (`QUALCOMM_surface_scale`); the scale rectangles are part of the frame.
//! 5. The gamepad's Home button is not a game button: briefly pressed it pauses, held it
//!    leaves the game.
//!
//! # Known unknowns
//!
//! U-5401 (core revision), U-5402 (clock chain), U-5430 (frame post), U-5431
//! (rasterisation rules), U-5434 and U-5435 (scaled posts), U-5440 (audio synthesis), U-5451
//! (system software identities), U-5470 (motion controller). None blocks this crate: every value here is either sourced
//! or marked as a model.
//!
//! # References
//!
//! - Zeebo Inc., *Zeebo Developer Guide* 0.97: §2.1 (technical specifications), §3.1
//!   (hardware architecture), §3.1.6 (display), §5.1 (memory), §6.1 (gamepad), §7.1
//!   (frame buffer), §8.3 (surface scaling), §11.2 (TV output), §11.9
//!   (known issues).
//! - ITU-R BT.470 / BT.1700: System M line and field rates, NTSC and PAL-M subcarriers.
//! - `docs/research/zeebo/README.md` §1, §2; `docs/research/zeebo/plan.md` D1, D5, D9, D13.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    reason = "pixel fields are masked or shifted into range before they are narrowed"
)]

pub mod hardware;
pub mod pad;
pub mod timing;
pub mod video;

#[cfg(test)]
mod tests;

/// The family machine tag for chunked state files. Provisional: the guardian assigns the
/// registered value at integration.
pub const MACHINE_TAG: [u8; 4] = *b"ZEBO";

/// Sales region. It selects the colour encoding of the composite output and nothing a game
/// can observe (quirk 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Region {
    /// Brazil: PAL-M.
    Brazil,
    /// Mexico: NTSC.
    Mexico,
}
