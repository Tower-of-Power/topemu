// SPDX-License-Identifier: MPL-2.0
//! Tiger Game.com and Game.com Pocket Pro: the assembled console.
//!
//! **Used in** both models of [`top_gamecom::profile::Model`].
//!
//! # Overview
//!
//! [`Machine`] runs the board of [`top_gamecom`] on the time grid of
//! ADR-0052 and turns what the LCD controller and the sound generator do
//! into a stream for a [`Sink`]. One tick is half a main-oscillator period.
//!
//! # Behaviour
//!
//! 1. **Order inside a step.** The processor runs one instruction, then the
//!    peripherals advance by its length. A sound register or the D/A
//!    register is heard at the end of the instruction that wrote it. No
//!    source gives the time of an access inside an instruction (U-4421).
//! 2. **Picture.** The panel is driven one column at a time. A column shows
//!    video RAM and the LCD registers as they are when its line starts,
//!    seen after the instruction in which that happens (`inferred`,
//!    U-4430). A picture is complete when the vertical blank starts, or
//!    with no blank lines when the first line starts again.
//! 3. **Short pictures.** With the vertical size set to 100 or 160 lines
//!    the other columns are not driven and are not given.
//! 4. **Oscillator off.** While the main oscillator stands still the LCD
//!    controller and the sound generator do too, so there is no column and
//!    no wave. A write to the D/A register is still heard.
//! 5. **Runs.** A run ends at the first step boundary at or after its
//!    target. Where a run is cut does not change what comes out.
//! 6. **Unknown instruction.** The console stops at an instruction that no
//!    source explains and reports it (U-4422).
//!
//! # Not here yet
//!
//! The kernel composition: state adapters and `schemas/gamecom.lock`, the
//! kernel's picture and sound streams, input events and launch by digest.
//! This crate's run loop is the reference they are checked against.
//!
//! # Known unknowns
//!
//! - U-4421: instruction lengths.
//! - U-4422: instructions without a source.
//! - U-4430: LCD timing.
//!
//! # References
//!
//! 1. `docs/adr/0052-gamecom-family.md`, sections 2, 4 and 5.
//! 2. The specifications of `top-sm85`, `top-sm8521` and `top-gamecom`, with their
//!    citations.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod machine;

#[cfg(test)]
mod tests;

pub use machine::{LaunchError, Machine, Media, Sink, TICKS_PER_PERIOD, TICKS_PER_SECOND};
pub use top_gamecom::{
    board::{FirmwareError, Unsupported},
    cartridge::{Cartridge, CartridgeError},
    input::{Inputs, Key, Pointer, STYLUS_DOWN},
    profile::{FIRMWARE, Model},
};
pub use top_sm8521::{lcd::ROWS, sound::MAX_LEVEL};
