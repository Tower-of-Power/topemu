// SPDX-License-Identifier: MPL-2.0
//! Sony PlayStation board: bus decode, memory control, interrupt controller,
//! DMA, timers, the clock tree, and the wiring between them and the chips.
//!
//! # Used in
//!
//! - The first PlayStation, boards PU-7 to PU-23, and the PSone (PM-41), in
//!   the three regions. A [`clock::ConsoleProfile`] names the differences.
//! - Arcade boards with the same chips.
//!
//! # Overview
//!
//! This crate holds the parts of the main board that are not a chip with a
//! crate of its own. [`CommonBoard`] joins them to the graphics chip, the
//! sound chip and the motion decoder, and answers the processor's bus. What
//! only one design has stands behind [`Endpoint`]. The machine crate owns the
//! board, the processor and its geometry engine, and brings the devices of
//! the endpoint, such as the CD controller.
//!
//! | Module | Hardware |
//! |---|---|
//! | [`board`] | the common board: bus, waits, and the order in which time passes |
//! | [`endpoint`] | what a design adds to it |
//! | [`transfer`] | service of the DMA channels |
//! | [`beam`] | the position of the display in its field |
//! | [`output`] | picture lines and sound frames on their way out |
//! | [`inspect`] | the memories as a debugger sees them |
//! | [`map`] | address segments, the physical memory map and the bus decode |
//! | [`memctl`] | memory control registers and the RAM size register |
//! | [`memory`] | the RAM and the program ROM that a board fits |
//! | [`irq`] | `I_STAT` and `I_MASK` |
//! | [`dma`] | the seven DMA channels with their control and interrupt registers |
//! | [`timers`] | the three 16-bit timers |
//! | [`sio0`] | the controller and memory card port |
//! | [`sio0_pins`] | the clock and data lines of that port, edge by edge |
//! | [`sockets`] | the two controller ports and card slots, joined to that port |
//! | [`pad`] | the digital pad |
//! | [`card`] | the memory card |
//! | [`card_files`] | the files on a memory card, for a host |
//! | [`sio1`] | the serial port |
//! | [`link`] | the two-console serial link cable (`SCPH-1040`) |
//! | [`expansion`] | parallel port, boot status register, debug serial chip |
//! | [`firmware`] | the known firmware images |
//! | [`clock`] | oscillators, dividers, line and frame lengths, console profiles |
//!
//! Every module starts with its own specification. The research note and the
//! plan are in `docs/research/psx/`.
//!
//! # Known unknowns
//!
//! - U-4501: bus wait cycles per region ([`memctl`]).
//! - U-4570: phase between the two oscillators ([`clock`]).
//! - U-4580 to U-4586: listed in the modules that raise them.
//!
//! # References
//!
//! 1. `psx-spx`, the community PlayStation specification,
//!    <https://psx-spx.consoledev.net/>. Each module names the pages it uses.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    reason = "register fields are explicit fixed-width bit patterns"
)]
#![allow(clippy::doc_markdown, reason = "product and signal names in prose")]
#![allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "register blocks are `Copy` for the state codec and are still used through references"
)]

extern crate alloc;

pub mod beam;
pub mod board;
pub mod card;
pub mod card_files;
pub mod clock;
pub mod dma;
pub mod endpoint;
pub mod expansion;
pub mod firmware;
pub mod inspect;
pub mod irq;
pub mod link;
pub mod map;
pub mod memctl;
pub mod memory;
pub mod output;
pub mod pad;
pub mod sio0;
pub mod sio0_pins;
pub mod sio1;
pub mod sockets;
pub mod state;
pub mod timers;
pub mod transfer;

#[cfg(test)]
mod endpoint_tests;

pub use beam::Beam;
pub use board::CommonBoard;
pub use card::MemoryCard;
pub use clock::{Board, ConsoleProfile, ConsoleRegion, GpuGeneration, Ratio, VideoStandard};
pub use dma::{Channel, Device, Direction, Dma, Plan, SyncMode};
pub use endpoint::Endpoint;
pub use expansion::{Expansion2, ParallelPort};
pub use firmware::{Firmware, FirmwareError};
pub use irq::{InterruptController, Source};
pub use link::SerialPins;
pub use map::{Access, Region, Segment, decode, segment, translate};
pub use memctl::{AccessTime, CommonDelay, DelaySize, MemoryControl, RamBanks, Register};
pub use memory::MemoryProfile;
pub use pad::DigitalPad;
pub use sio0::ControllerPort;
pub use sio0_pins::{ByteShift, ClockEdge};
pub use sio1::{SerialPort, SerialTransceiver};
pub use sockets::{FrontLines, FrontSockets};
pub use state::BoardState;
pub use timers::{ClockSource, Gate, Hits, Timer, Timers, Which};
