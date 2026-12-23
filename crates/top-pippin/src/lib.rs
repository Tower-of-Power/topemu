// SPDX-License-Identifier: MPL-2.0
//! # Apple Pippin board (Bandai Pippin Atmark, Pippin @WORLD, Katz Media KMP 2000)
//!
//! **State of this crate: skeleton.** It is not a workspace member yet and
//! has never been compiled or tested. It holds what the research note
//! (`docs/research/pippin/README.md`) establishes: the models, the RAM and
//! ROM placement, a bus over RAM and ROM for the `top-ppc` core, and the
//! frame-buffer pixel formats. Every device behind the I/O controller is
//! absent, and an access to it is reported, not guessed.
//!
//! ## Overview
//!
//! A `PowerPC` 603 at 66 MHz on a cut-down PCI-generation Macintosh board:
//! a host bridge and memory controller, one I/O controller (interrupts,
//! descriptor-based DMA, chip selects for SCSI, serial, the Cuda
//! microcontroller, audio and floppy) and on-board video that scans a
//! frame buffer out of main memory. 6 MB of RAM on the first model, a
//! 4 MB ROM on a plug-in board, 128 KB of flash storage \[1] (secondary
//! and recalled; see the research note for the confidence of each fact).
//!
//! ## Memory map
//!
//! ```text
//! range                     unit                      confidence
//! 0x00000000 .. RAM size    RAM (shared with video)   recalled
//! RAM size  .. 0xFFBFFFFF   I/O, expansion, holes     unknown: U-5021
//! 0xFFC00000 .. 0xFFFFFFFF  ROM, 4 MiB                recalled; the reset
//!                                                     vector 0xFFF00100 is
//!                                                     inside it (manual)
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Unmapped accesses.** What the board does for an address no device
//!    answers (transfer error, or a floating read) is U-5025. This crate
//!    ends the transfer with an error, which the processor turns into a
//!    machine check, and counts it so that the machine can report it.
//! 2. **Writes to ROM.** Ignored and counted (U-5025).
//! 3. **RAM sizing.** How the ROM sizes memory and what the memory
//!    controller registers hold is part of U-5021 and U-5022. Only the
//!    6 MB of the first model is recorded.
//! 4. **Video.** 640×480 in 8-bit indexed or 16-bit direct colour \[1].
//!    The registers that hold the frame-buffer address, the row length and
//!    the mode are U-5043; the scan-out functions take them as arguments.
//!    Timing per output is U-5040, the convolution filter U-5041, the
//!    colour table width U-5042.
//!
//! ## Known unknowns
//!
//! - U-5020: clock tree. U-5021: memory map. U-5022: RAM per model.
//! - U-5025: unmapped accesses and writes to ROM.
//! - U-5040: video timing. U-5041: convolution filter. U-5042: colour
//!   table. U-5043: frame-buffer registers.
//!
//! ## References
//!
//! - \[1] `docs/research/pippin/README.md` and the sources it cites.
//!
//! Savestate identity (machine tag, chunk ids, memory block ids, schema
//! rows) is not defined here: integration assigns the numbers.

#![no_std]
#![forbid(unsafe_code)]
#![allow(
    clippy::cast_possible_truncation,
    reason = "pixel components and sizes bounded by the 32 MiB RAM limit are narrowed on purpose"
)]

extern crate alloc;

pub mod map;
pub mod memory;
pub mod model;
pub mod video;
