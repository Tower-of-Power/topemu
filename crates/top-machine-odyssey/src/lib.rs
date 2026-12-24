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
//! memory and no sound, so the assembly is small. This crate puts the board
//! on the TopEmu kernel: time, stops, save states and host access.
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
//! | Card slot, 44 contacts | A game card: links only, no parts | [`Config::links`] |
//! | Player unit 1 and 2 | Three knobs and RESET each | [`OdysseyExt::odyssey_set_knob`], [`OdysseyExt::odyssey_set_reset`] |
//! | Console panel | SPEED and CENTER | [`OdysseyExt::odyssey_set_speed`], [`OdysseyExt::odyssey_set_center`] |
//! | Accessory jack | The rifle | [`Config::rifle`], [`OdysseyExt::odyssey_rifle_trigger`], [`OdysseyExt::odyssey_rifle_pump`] |
//! | Antenna output | Composite video, three levels | [`OdysseyExt::run_odyssey_with_output`] |
//!
//! ## Behavior and quirks
//!
//! 1. **The card is the power switch.** With no card the board sends no
//!    signal; the machine still counts time. The two flip-flops may come up
//!    in either state (U-4246), so [`Config::power`] decides.
//! 2. **A card is not a file.** The medium is a set of links between the
//!    contacts of the slot. The twelve printed cards are constants in
//!    `top-odyssey`; a custom set of links is accepted too. The order of
//!    the nets does not matter.
//! 3. **The master is nominal.** The kernel moves time by the steps of a
//!    bus master, and this console has none. [`LINE_STEPPER`] stands in for
//!    one: its step is one scan line, and it uses no resource of the board
//!    (ADR-0047 §4).
//! 4. **A line is evaluated whole, when it starts.** A change of a knob or
//!    of RESET acts on the first line that starts at or after it. A stop
//!    inside a line cuts nothing: the line stays in the state until it ends
//!    (ADR-0047 §5). The knobs are absolute positions (plan decision D9).
//! 5. **The rifle sees light, not a position.** The caller supplies the
//!    brightness in front of the barrel when the trigger is pulled. Which
//!    stretch of time the cell integrates is U-4248.
//! 6. **A 50 Hz unit does not start.** No schematic of one was found, so it
//!    has no parameters and is refused with
//!    [`LaunchError::RunNotCharacterised`] (U-4249).
//! 7. **State.** One instance per physical unit on the paths of ADR-0047 §3,
//!    with the layouts registered in `schemas/odyssey.lock`. The card and
//!    the rifle belong to the launch identity: a state loads only on a
//!    console with the same ones.
//! 8. **Picture.** One span per stretch of constant level, as amounts of
//!    light tagged `SourceId::OdysseySummer`: blank for sync, 1 for the
//!    background and 2 for a spot (ADR-0047 §6). Every row starts at its
//!    horizontal sync. In the free profile a field edge cuts a line, which
//!    then ends one field and opens the next. The host chooses how bright a
//!    level is (U-4250).
//!
//! ## Not yet in this crate
//!
//! - The card as a library entry and the picture's light as the rifle's input.
//!   Each waits for the shared architecture (plan section 5: K1, K6).
//!
//! ## Known unknowns
//!
//! - U-4246 — The flip-flops at power-on and with both buttons held.
//! - U-4248 — The rifle's light window.
//! - U-4249 — The 50 Hz export model and the differences between runs.
//!
//! ## References
//!
//! 0. `docs/adr/0047-magnavox-odyssey-family.md`.
//! 1. `docs/research/odyssey/plan.md`, decisions D2, D4, D7 to D10 and
//!    section 5.
//! 2. `docs/research/odyssey/README.md`, sections 5 and 6 (game cards,
//!    controls and rifle), with the service manual citations.
//! 3. `crates/top-odyssey/src/lib.rs`, the hardware specification.

#![no_std]
#![forbid(unsafe_code)]

mod input;
mod machine;
mod output;
#[cfg(test)]
mod output_tests;
mod run;
#[cfg(test)]
mod run_tests;
mod state;

pub use input::{Control, Player};
pub use machine::{Config, LaunchError, Machine, OdysseyExt};
pub use output::{FieldTarget, MAX_ROWS, MAX_SPANS};
pub use run::{LINE_STEPPER, Odyssey, PowerOnError};
pub use state::{Parameters, Scalars, card_bytes, card_digest, card_from_bytes};
pub use top_odyssey::{
    MACHINE_TAG,
    card::{Card, LinkSet},
    logic::coincidence,
    profile::BoardRun,
    spot::SpotId,
    timing::{Beam, TICKS_PER_SECOND, VerticalLock},
    video::{Edge, Level, LineVideo},
};
/// How the two flip-flops come up, a part of [`Config`].
pub use top_state::file::{FillProfile, PowerOn};

/// First Odyssey board behaviour profile (ADR-0047).
pub const BEHAVIOUR_EPOCH: u16 = 1;
