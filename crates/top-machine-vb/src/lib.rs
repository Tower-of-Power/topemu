// SPDX-License-Identifier: MPL-2.0
//! # Nintendo Virtual Boy machine
//!
//! The stepping core: this crate wires the processor to the video chip, the
//! sound chip, the board units and the game pak, and steps them on one clock.
//! The plan is `docs/research/vb/plan.md` (tickets VB-MACH1 and after).
//!
//! ## Overview
//!
//! Every part runs from the processor's 20 MHz, so the machine counts one
//! clock and derives the rest: the sound chip every fourth clock, the
//! board timer every 400th, the display frame every 400,000th. The data
//! bus is 16 bits wide everywhere, so the processor splits each word
//! access into two halfword beats ([`machine::Wiring`]).
//!
//! ## Register and address decode
//!
//! See `top_vb::map` for the regions. [`bus::Parts::apply`] routes one
//! processor beat to its part.
//!
//! ## Behaviour and quirks
//!
//! 1. **Interrupts.** The board units and the video chip present five
//!    request lines; the highest level goes to the processor's interrupt
//!    input before every processor phase.
//! 2. **Bus beats are applied at the request.** The parts first run for the
//!    clocks that [`bus::wait_clocks`] gives for the region and WCR. They are
//!    zero in this revision: the reference emulator charges the 16-bit bus
//!    counts of the processor and no waits, and nobody has measured a console
//!    (U-4121).
//! 3. **The I/O space** of the processor is routed like memory: the board
//!    has one address space.
//! 4. **Byte access to the video chip.** A byte read takes its lane of
//!    the halfword. A byte write to chip memory changes one byte. A byte
//!    write to a chip register reaches both lanes (`top_vip`, behaviour 7).
//!    The chip then takes 16 bits of the processor register, which
//!    `top_v810::Core::store_register` gives.
//! 5. **Board registers** answer on the lowest byte lane of their
//!    four-byte slot; the other lanes read zero. The documentation calls
//!    their value undefined; zero is the project choice.
//! 6. **Kernel.** [`VirtualBoy`] runs the machine on the kernel, on the grid
//!    of ADR-0046 section 2: 1,323 ticks a processor clock. A cut is the first
//!    clock at or after the tick the host asks for, before anything the
//!    processor does at that clock.
//! 7. **State.** The unit paths are those of ADR-0046 section 3 and the
//!    layouts are registered in `schemas/vb.lock` and `schemas/shared.lock`.
//!    Registers 29 and 31 of the processor have their own chunk, because the
//!    processor's layout is shared with the PC-FX (U-4122). The phases of the
//!    sound and video chips are checked against the time of the cut.
//! 8. **Picture.** At the end of each eye's window (8 ms and 18 ms into the
//!    frame) the machine delivers that eye as 224 rows of 384 dots. A dot is
//!    the time its LED was lit, in units of 5 ns (ADR-0046 section 4). A row
//!    is a snapshot: its origin is the end of the window and its period of one
//!    is an index step, not a time. A column that was not lit is dark, so a
//!    frame that is not shown is two dark views. The columns of an open window
//!    are saved with the state, so a cut inside it loses nothing. Column times
//!    go to [`machine::Output::column`].
//! 9. **Sound.** The level of the converter is held between native samples,
//!    averaged over each frame of the 48 kHz grid, and passed through the
//!    output capacitor, a first-order high-pass filter at about 7.2 Hz. One
//!    frame is 416 2/3 processor clocks, and all of it is integer arithmetic.
//!    The output level is a project choice (U-4132).
//! 10. **What drew the picture.** A run can tell a [`Tap`] the origin of each
//!     dot ([`top_vip::origin`]) and the columns of each eye, so that a
//!     presentation can colour the picture. This is a presentation fact only:
//!     nothing in the machine reads it back, and it never reaches a saved
//!     state, a movie, a digest or a comparison of two runs. A run for
//!     nobody draws with code of its own that has none of this.
//!
//! ## What is not written yet
//!
//! - Views of the sound chip, the timer and the pad for the debugger (ticket
//!   VB-DBG2). [`debug`] has the rest.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod bus;
pub mod debug;
pub mod machine;
mod output;
mod run;
mod state;

#[cfg(test)]
mod debug_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod tests;

pub use output::{Eye, EyeColumn, FrameTarget, Sound, Tap};
pub use run::{CLOCK, LaunchError, VirtualBoy, VirtualBoyExt};
pub use state::{Parameters, Scalars};
pub use top_vb::pad::button;

/// Machine tag of the family (ADR-0046 section 3).
pub const MACHINE_TAG: [u8; 4] = *b"VBOY";

/// First behaviour profile of the board (ADR-0046 section 3).
pub const BEHAVIOUR_EPOCH: u16 = 1;
