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
//! 2. **Bus beats are applied at the request**, with no wait states. The
//!    waits of WCR and the per-region access times are U-4121.
//! 3. **The I/O space** of the processor is routed like memory: the board
//!    has one address space.
//! 4. **Byte access to the video chip.** A byte read takes its lane of
//!    the halfword. A byte write to chip memory changes one byte. A byte
//!    write to a chip register reaches both lanes (`top_vip`, behaviour 7).
//!    The chip then takes 16 bits of the processor register, and `top-v810`
//!    hands out 8 of them, so the high half is zero here (plan K5).
//! 5. **Board registers** answer on the lowest byte lane of their
//!    four-byte slot; the other lanes read zero. The documentation calls
//!    their value undefined; zero is the project choice.
//!
//! ## What is not written yet
//!
//! - The processor profile. `top-v810` is the PC-FX profile today: its
//!   identification register and the six instructions this console adds
//!   are missing (plan K5, tickets VB-CPU1 and VB-CPU2). Until then this
//!   machine cannot run console software.
//! - The picture as a kernel output (plan D3, K1, K2; ticket VB-MACH2).
//!   The machine hands out the columns and the sound samples of the chips
//!   through [`machine::Output`].
//! - The kernel interface: the scheduler entry, state chunks, the session
//!   entry and the debugger. These need the numbers the integration step
//!   assigns (plan K4) and are tickets VB-MACH1, VB-STATE and VB-SESS.

#![no_std]
#![forbid(unsafe_code)]

pub mod bus;
pub mod machine;
#[cfg(test)]
mod tests;

extern crate alloc;
