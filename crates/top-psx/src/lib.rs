// SPDX-License-Identifier: MPL-2.0
//! Sony PlayStation board units: bus decode, memory control, interrupt
//! controller, DMA, timers and the clock tree.
//!
//! # Used in
//!
//! - The first PlayStation, boards PU-7 to PU-23, and the PSone (PM-41), in
//!   the three regions. A [`clock::ConsoleProfile`] names the differences.
//!
//! # Overview
//!
//! This crate holds the parts of the main board that are not a chip with a
//! crate of its own. It depends on no processor and on no other chip: the
//! machine crate wires the CPU, the geometry engine, the graphics, sound,
//! motion-decoder and CD-ROM chips to the structures defined here.
//!
//! | Module | Hardware |
//! |---|---|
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
#![allow(
    clippy::cast_possible_truncation,
    reason = "register fields are explicit fixed-width bit patterns"
)]
#![allow(clippy::doc_markdown, reason = "product and signal names in prose")]
#![allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "register blocks are `Copy` for the state codec and are still used through references"
)]

pub mod card;
pub mod card_files;
pub mod clock;
pub mod dma;
pub mod expansion;
pub mod firmware;
pub mod irq;
pub mod link;
pub mod map;
pub mod memctl;
pub mod memory;
pub mod pad;
pub mod sio0;
pub mod sio0_pins;
pub mod sio1;
pub mod sockets;
pub mod timers;

pub use card::MemoryCard;
pub use clock::{Board, ConsoleProfile, ConsoleRegion, GpuGeneration, Ratio, VideoStandard};
pub use dma::{Channel, Device, Direction, Dma, Plan, SyncMode};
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
pub use timers::{ClockSource, Gate, Hits, Timer, Timers, Which};
