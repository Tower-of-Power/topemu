// SPDX-License-Identifier: MPL-2.0
//! Magnavox Odyssey², Philips Videopac G7000 and C52, and Brazilian
//! Philips Odyssey: the assembled console.
//!
//! **Used in** the four models of [`top_odyssey2::profile::Model`].
//!
//! ## Overview
//!
//! [`Machine`] wires an 8048 ([`top_mcs48`]) to an 8244 or 8245
//! ([`top_i8244`]) through the board units of [`top_odyssey2`]. One crystal
//! clocks both chips. Time is counted in ticks of the family grid
//! (ADR-0048), from power-on.
//!
//! ## Behaviour
//!
//! 1. **Order inside a machine cycle.** The processor drives. Before each
//!    access the video chip runs to the position of that access in the
//!    cycle, and at the end of the cycle it runs to the end. The positions
//!    are those of the processor's manual (`top-mcs48` note 13): the pins
//!    are sampled after two states, `MOVX` acts at the end of its strobe,
//!    and port changes come at their state. A state is 12 ticks on NTSC and
//!    18 on PAL. A `MOVX` strobe that ends on the tick of the sample comes
//!    first, so the sample sees its effect. A half dot that starts on the tick of an access is drawn
//!    before the access (U-4191).
//! 2. **Undriven lines.** T0 is low without The Voice (reference, see
//!    `top-odyssey2`). An external read that nothing answers gives `$FF`.
//! 3. **Luminance.** Port 1 b7 low makes every colour bright, from the
//!    half dot after the change (`top-odyssey2` note 7).
//! 4. **RESET.** The key resets the processor only. The video chip, the RAM
//!    and the bank latch keep their contents.
//! 5. **Power-on.** Both RAMs and the video chip start at zero, so that a
//!    run is reproducible.
//!
//! ## Not here yet
//!
//! The kernel composition: state adapters and `schemas/odyssey2.lock`,
//! frame and audio sinks, input events and launch. This crate's run loop is
//! the reference they are checked against.
//!
//! ## Known unknowns
//!
//! - U-4191 — latency of a video register write.
//! - U-4203 — sample point of T1 and length of interrupt entry.
//!
//! ## References
//!
//! 1. `docs/adr/0048-odyssey2-family.md`, sections 2 to 5.
//! 2. The specifications of the three crates named above, with their
//!    citations.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod machine;

#[cfg(test)]
mod tests;

pub use machine::{Cartridge, Firmware, LaunchError, Machine, Sink};
pub use top_i8244::CharacterRom;
pub use top_odyssey2::{
    MACHINE_TAG,
    cartridge::Board,
    controls::{Key, stick},
    profile::Model,
};
