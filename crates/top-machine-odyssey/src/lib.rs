// SPDX-License-Identifier: MPL-2.0
//! # Magnavox Odyssey (1972) machine
//!
//! Used in: Magnavox Odyssey, model 1TL200 (board runs BLAK and BK12).
//!
//! ## Overview
//!
//! The machine is the master board of `top-odyssey` with the things a
//! person plugs into it: a game card in the slot, two player units, the
//! console panel and, when asked for, the rifle. It has no processor, no
//! memory and no sound, so the assembly is small. This crate runs the
//! board through time, hands each scan line of video to a sink and takes
//! the positions of the controls.
//!
//! Time is counted in ticks of the project reference grid (161,079,525
//! per second; plan decision D4). The board model is closed-form per scan
//! line (plan decision D2), so the machine advances one whole line at a
//! time: 10,238 ticks.
//!
//! ## Connections
//!
//! | Connection | What plugs in | In this crate |
//! |---|---|---|
//! | Card slot, 44 contacts | A game card: links only, no parts | [`Machine::insert`], [`Machine::remove`] |
//! | Player unit 1 and 2 | Three knobs and RESET each | [`Machine::set_knob`], [`Machine::set_reset`] |
//! | Console panel | SPEED and CENTER | [`Machine::set_speed`], [`Machine::set_center`] |
//! | Accessory jack | The rifle | [`Config::rifle`], [`Machine::rifle_trigger`], [`Machine::rifle_pump`] |
//! | Antenna output | Composite video, three levels | [`LineSink`] |
//!
//! ## Behavior and quirks
//!
//! 1. **The card is the power switch.** With no card the board sends no
//!    signal; the machine still counts time, and the sink receives lines
//!    with no edges. Putting a card in applies the power-on state of the
//!    two flip-flops, which the caller chose in [`Config::power`] (on the
//!    console it may be either: U-4246).
//! 2. **A card is not a file.** The medium is a set of links between the
//!    contacts of the slot. The twelve printed cards are constants in
//!    `top-odyssey`; a custom set of links is accepted too. How the library
//!    lists such an entry is an open foundation (plan section 5, K1).
//! 3. **Controls act at a line boundary.** A change of a knob or of RESET
//!    is seen by the next line the machine evaluates. The knobs are stored
//!    as absolute positions (plan decision D9): a knob has no neutral
//!    position to return to.
//! 4. **A line is evaluated whole.** [`Machine::run_until`] stops at the
//!    first line boundary at or after the target, so it may pass the
//!    target by less than one line. An exact cut inside a line is owed with
//!    the kernel integration (plan ticket T9).
//! 5. **The rifle sees light, not a position.** The caller supplies the
//!    brightness in front of the barrel when the trigger is pulled. Which
//!    stretch of time the cell integrates is U-4248.
//! 6. **A 50 Hz unit does not start.** No schematic of one was found, so it
//!    has no parameters and is refused with
//!    [`LaunchError::RunNotCharacterised`] (U-4249).
//!
//! ## Not yet in this crate
//!
//! The machine does not implement the kernel's composition contract, has
//! no savestate identity and emits no spans to the shared frame sink. Each
//! of these waits for a decision of the shared architecture (plan section
//! 5): a composition with no bus master (K2), a video source that is spans
//! of analogue level (K4), analogue inputs with three axes per player
//! (K3), the light probe (K6), and the integration numbers of plan ticket
//! K0 (machine tag, source and domain identity, schema lock, workspace
//! membership). The state that a savestate will carry is exactly
//! [`top_odyssey::board::Board`], which already has the state derive.
//!
//! ## Known unknowns
//!
//! - U-4246 — The flip-flops at power-on and with both buttons held.
//! - U-4248 — The rifle's light window.
//! - U-4249 — The 50 Hz export model and the differences between runs.
//!
//! ## References
//!
//! 0. `docs/research/odyssey/plan.md`, decisions D2, D4, D7 to D10 and
//!    section 5.
//! 1. `docs/research/odyssey/README.md`, sections 5 and 6 (game cards,
//!    controls and rifle), with the service manual citations.
//! 2. `crates/top-odyssey/src/lib.rs`, the hardware specification.

#![no_std]
#![forbid(unsafe_code)]

mod input;
mod machine;

pub use input::{Control, Player};
pub use machine::{Config, LaunchError, LineSink, Machine};
pub use top_odyssey::{
    MACHINE_TAG,
    board::PowerOn,
    card::{Card, LinkSet},
    profile::BoardRun,
    timing::VerticalLock,
    video::{Edge, Level, LineVideo},
};
