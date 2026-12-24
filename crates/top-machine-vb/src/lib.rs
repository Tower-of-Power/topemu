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
//!
//! ## What is not written yet
//!
//! - Picture and sound as kernel outputs (ADR-0046 section 4, ticket
//!   VB-MACH2): a kernel run drops both. The two views need the frame
//!   contract of ADR-0063. The chunk on path `[8, 0, 0, 0]` comes with them.
//!   Until then the machine hands out columns and samples through
//!   [`machine::Output`].
//! - Loading and saving battery RAM, the session entry and the debugger
//!   (tickets VB-SESS, VB-DBG1 and VB-DBG2).

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod bus;
pub mod machine;
mod run;
mod state;

#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod tests;

pub use run::{CLOCK, LaunchError, VirtualBoy, VirtualBoyExt};
pub use state::{Parameters, Scalars};
pub use top_vb::pad::button;

/// Machine tag of the family (ADR-0046 section 3).
pub const MACHINE_TAG: [u8; 4] = *b"VBOY";

/// First behaviour profile of the board (ADR-0046 section 3).
pub const BEHAVIOUR_EPOCH: u16 = 1;
