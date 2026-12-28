// SPDX-License-Identifier: MPL-2.0
//! # `ColecoVision` machine assembly
//!
//! ## Overview
//!
//! Joins the board units of `top-coleco` with the existing chips: the Z80A
//! of `top-z80`, the TMS9928A or TMS9929A of `top-vdp`, the SN76489AN of
//! `top-psg` and, with a Super Game Module fitted, the AY-3-8910 of
//! `top-ay`. The board specification (address map, port map, numbered
//! quirks, references) is the header of `top-coleco/src/lib.rs`.
//!
//! ## State of this crate
//!
//! [`Board`] owns every unit except the processor and answers its bus
//! cycles. [`Machine`] adds the processor, the outstanding cycle and the two
//! interrupt lines, and [`Coleco`] runs it on the kernel. One Exact profile,
//! with saved states, a native raster, 48 kHz sound and timed host input.
//! The Activision board can carry a serial EEPROM.
//!
//! ## Behaviour and quirks
//!
//! 1. **Order at one tick.** Video chip, then controller changes and encoder
//!    steps, then the reset button, then the effect of the bus cycle,
//!    then the interrupt lines, then the processor. A processor sample sees
//!    the lines as they were before any change of its own tick. The sound
//!    chips are taken to a tick only when a write or a cut needs them.
//! 2. **Non-maskable interrupt.** The level is the video chip's interrupt
//!    output. The processor detects its rising edge; only a status read
//!    releases the line.
//! 3. **Maskable interrupt.** Each connector has a one-shot fired by the
//!    falling edge of its encoder. D7 of that connector stays high for
//!    [`board::ONE_SHOT_TICKS`] and the interrupt line is pulled for
//!    [`board::INT_PULSE_TICKS`]. Both lengths come from one emulator
//!    that marks them as not measured (`single-source`, U-4009). Edges of
//!    both connectors share the interrupt line.
//! 4. **Undriven reads.** A read that no device answers returns `$FF`, for
//!    memory and for ports (`consensus`, U-4008 and U-4003). An interrupt
//!    acknowledge reads `$FF` too, which is `RST $38` in mode 0.
//! 5. **Wait states** (ADR-0045 §4, U-4001). The board sets the length of
//!    each bus cycle. An opcode fetch takes [`FETCH_CLOCKS`], prefixes and
//!    the dummy fetches of HALT included. A sound chip write lasts
//!    [`SOUND_HOLD_CLOCKS`] more, after the chip takes the byte. An
//!    interrupt acknowledge keeps its normal length.
//! 6. **Time base.** Ticks of 1/161,079,525 s on `DomainId::Md`, as the
//!    SG-1000 and the Atari XEGS assemblies do on the same rate.
//! 7. **State.** Unit paths are those of ADR-0045 §3 and the layouts are
//!    registered in `schemas/coleco.lock`. A cut is exclusive: every event
//!    at its tick is still due.
//!
//! 8. **Picture.** The 192 active lines with their horizontal borders, as
//!    palette indices tagged `SourceId::DiscreteTiVdp`, the source of the
//!    SG-1000. Fields start at whole multiples of the field length from
//!    power on, because nothing resets the video chip while it runs.
//! 9. **Sound.** The SN76489AN on both sides, averaged over each interval of
//!    the 48 kHz grid. The AY-3-8910 clocks on every second PSG input
//!    edge. Its three unipolar outputs join the mono sum before integration.
//!    A peak channel contributes 1000 milli-units on either chip. Full
//!    scale is 4000, or 7000 with the three AY channels fitted. These
//!    digital gains are project choices (ADR-0045 §2, U-4002).
//!
//! 10. **Controller input.** Each change is queued with its tick and is part
//!     of the state until it is made. A set speed turns an encoder one
//!     quadrature step at a time, at ticks that do not depend on where the
//!     run is cut. Which rotation is forward on hardware is U-4009.
//!
//! 11. **Reset button.** It drives the processor's reset input and the reset
//!     signal of the expansion connector, and nothing else. The processor
//!     stops for as long as the button is held, and starts at `$0000` when
//!     the line falls, [`RESET_RELEASE_TICKS`] after the release (U-4014). A
//!     bus cycle under way still ends. The video chip, the sound chip, both
//!     RAMs, the controller latch and the cartridge bank keep their state
//!     (schematic redraw, issue #3651). A Super Game Module returns to its
//!     power-on mapping and its sound chip is reset; its RAM stays (as the
//!     reference emulator maps it, U-4005).
//!
//! 12. **Cartridge EEPROM.** The line latches drive the serial memory at
//!     the write effect tick. Completed pages survive power loss. A state
//!     also retains the shift register, staged page and deadline (U-4006).
//! 13. **Debugger.** Module [`debug`] has the events and the stops.
//! 14. **Expansion Module #1.** [`em1`] selects the adapter's processor,
//!     cartridge, jacks and A/V outputs for the whole power cycle (U-4013).
//!
//! ## Known unknowns
//!
//! - U-4001 — exact length of the sound chip stall.
//! - U-4002 — Super Game Module sound chip clock and mix level.
//! - U-4006 — Activision board pin assignment and fitted part.
//! - U-4008 — hardware check of undriven reads and the latch at power-on.
//! - U-4009 — encoder interrupt pulse lengths.
//! - U-4014 — time the processor stays in reset after the button is released.
//!
//! ## References
//!
//! 0. `docs/research/coleco/README.md` and `docs/research/coleco/plan.md`.
//! 1. The headers of `top-coleco` and of the chip crates named above.
//! 2. `crates/top-ay/src/chip.rs:9-24` (channel levels),
//!    `crates/top-audio/src/psg.rs:32-152` (board gain and PCM integration).

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod board;
pub mod debug;
#[cfg(test)]
mod debug_tests;
pub mod em1;
mod input;
mod machine;
mod output;
#[cfg(test)]
mod output_tests;
#[cfg(test)]
mod program_tests;
mod reset;
mod run;
#[cfg(test)]
mod run_tests;
mod state;
#[cfg(test)]
mod tests;

pub use board::{Board, Config, Expansion};
pub use input::{
    ControllerChange, ControllerInput, ControllerKind, ControllerLevels, INPUT_CAPACITY, InputError,
};
pub use machine::{ColecoExt, Firmware, Machine};
pub use output::{BoardSink, FieldTarget};
pub use reset::{RESET_CAPACITY, RESET_RELEASE_TICKS};
pub use run::{Coleco, FETCH_CLOCKS, PowerOnError, SOUND_HOLD_CLOCKS};
pub use state::{Parameters, Scalars};
pub use top_coleco::{
    MACHINE_TAG,
    cart::{BoardChoice, BoardKind, Cartridge, CartridgeError, EepromPart},
    controller::{
        ControllerBay, Direction, DrivingModule, HandController, Key, PortDevice, Roller,
        RollerSwitch, SuperAction,
    },
    io::{ControllerMode, ControllerPort},
    profile::{BoardProfile, LaunchError, Model, VideoStandard},
};

/// Epoch 3 normalizes PSG output to the fitted board.
pub const BEHAVIOUR_EPOCH: u16 = 3;
