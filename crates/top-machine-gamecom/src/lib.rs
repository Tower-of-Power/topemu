// SPDX-License-Identifier: MPL-2.0
//! Tiger Game.com and Game.com Pocket Pro: the assembled console.
//!
//! **Used in** both models of [`top_gamecom::profile::Model`].
//!
//! # Overview
//!
//! [`Machine`] runs the board of [`top_gamecom`] on the time grid of
//! ADR-0052 and sends picture, sound and serial transitions to a [`Sink`].
//! One tick is half a main-oscillator period.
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
//!    In a kernel run the machine stays at the tick where the instruction
//!    would start, and the outcome is unknown hardware.
//! 7. **State.** A cut is exclusive. The instruction that starts before it
//!    runs to its end, so the machine can be ahead of its cut by less than
//!    the longest instruction. Unit paths are those of ADR-0052 §3 and the
//!    layouts are in `schemas/gamecom.lock`. The UART in `GCMC` already
//!    holds the receive level and both shifts in progress. The connector
//!    and the plain ROM cartridges have no additional state.
//! 8. **Power-on.** Internal and video RAM start at zero. The console's
//!    extended RAM starts at zero or with the complete 8 KiB image in
//!    ascending CPU address order, before the first step. It belongs to
//!    the saved state and is independent of cartridge identity. This is
//!    the persistence policy of \[4], subject to U-4451.
//! 9. **Serial connector.** Receive changes apply at the next step
//!    boundary, like the keys. A CPU write drives the transmit pin before
//!    the peripherals advance, at the start of that step (ADR-0052 §4,
//!    U-4421). Each subsequent transition is timed to the timer 0 match
//!    that shifts the bit, even within a single instruction \[3].
//!
//! # Not here yet
//!
//! Debugger stops and bus events.
//!
//! # Known unknowns
//!
//! - U-4421: instruction lengths.
//! - U-4422: instructions without a source.
//! - U-4430: LCD timing.
//! - U-4451: extent of the battery-backed memory on each model.
//! - U-4455: cable wiring and protocols. No accessory is connected.
//!
//! # References
//!
//! 1. `docs/adr/0052-gamecom-family.md`, sections 2, 4 and 5.
//! 2. The specifications of `top-sm85`, `top-sm8521` and `top-gamecom`, with their
//!    citations.
//! 3. Sharp SM8521 UART timing, `crates/top-sm8521/src/lib.rs:189-197`
//!    (`official`).
//! 4. Board quirk 7, `crates/top-gamecom/src/lib.rs:72-81`, and console
//!    file policy, `docs/adr/0070-save-media.md:703,829-835`.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod machine;
mod run;
#[cfg(test)]
mod run_tests;
mod state;
#[cfg(test)]
mod tests;

pub use machine::{LaunchError, Machine, Media, Sink, TICKS_PER_PERIOD, TICKS_PER_SECOND};
pub use run::{Gamecom, GamecomExt, PowerOnError};
pub use state::{Parameters, Scalars};
pub use top_gamecom::{
    MACHINE_TAG,
    board::{EXTENDED_RAM_LEN, FirmwareError, SerialPins, Unsupported},
    cartridge::{Cartridge, CartridgeError},
    input::{Inputs, Key, Pointer, STYLUS_DOWN},
    profile::{FIRMWARE, Firmware, FirmwareRole, Model},
};
pub use top_sm8521::{lcd::ROWS, sound::MAX_LEVEL};

/// Behaviour profile of the console (ADR-0052 §3).
/// Epoch 2 adds the SM8521 MMU0 one-byte internal-ROM prefetch overlap
/// (data sheet p. 46, issue #4345).
/// Epoch 3 keeps an externally driven serial input across a reset.
pub const BEHAVIOUR_EPOCH: u16 = 3;
