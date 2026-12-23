// SPDX-License-Identifier: MPL-2.0
//! # Nintendo Virtual Boy machine
//!
//! **Skeleton, first cut.** This crate wires the processor to the video
//! chip, the sound chip, the board units and the game pak, and steps them
//! on one clock. Nothing here has been compiled or run. The plan is
//! `docs/research/vb/plan.md` (ticket VB-MACH1 and after).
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
//!    has one address space (`doc-recalled`, to confirm in VB-BOARD).
//! 4. **Byte access to the video chip.** A byte read takes its lane of
//!    the halfword. A byte write to chip memory changes one byte. A byte
//!    write to a chip register is applied as a halfword with the other
//!    lane zero when the address is even and is dropped when it is odd;
//!    the hardware behaviour is described as odd and not detailed in the
//!    documentation read (ticket VB-VIP1).
//! 5. **Board registers** answer on the lowest byte lane of their
//!    four-byte slot; the other lanes read zero (`doc-recalled`).
//!
//! ## What is not written yet
//!
//! - The processor profile. `top-v810` is the PC-FX profile today: its
//!   identification register and the six instructions this console adds
//!   are missing (plan K5, tickets VB-CPU1 and VB-CPU2). Until then this
//!   machine cannot run console software.
//! - The drawing pass and the scan-out of the video chip, and with them
//!   the picture output (plan D3, K1, K2; tickets VB-VIP2 to VB-VIP6 and
//!   VB-MACH2). A game frame that enables drawing leaves the pass busy.
//! - The sound generator beyond wave stepping (U-4131) and the sound
//!   output.
//! - The kernel interface: the scheduler entry, state chunks, the session
//!   entry and the debugger. These need the numbers the integration step
//!   assigns (plan K4) and are tickets VB-MACH1, VB-STATE and VB-SESS.

#![no_std]
#![forbid(unsafe_code)]

pub mod bus;
pub mod machine;
