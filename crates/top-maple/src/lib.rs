// SPDX-License-Identifier: MPL-2.0
//! # Sega Maple bus: frames and peripheral devices
//!
//! Skeleton of the Dreamcast plan (`docs/research/dc/plan.md`, tickets
//! MPL-01, MPL-03 and the data half of MPL-04). Never compiled when it was
//! written: the crate is not a workspace member yet.
//!
//! ## Overview
//!
//! Maple is the serial peripheral bus of the Dreamcast. The console has four
//! ports. Each port takes one main device (a controller, a keyboard, a
//! gun), and a main device may offer up to five expansion sockets for
//! sub-devices (memory unit, vibration pack, microphone). Official \[1]\[2].
//!
//! The host never talks to the wire itself. A program builds a table of
//! frames in main memory and the system chip sends each frame and stores the
//! reply by DMA, started by software or at vertical blank. Official \[1].
//! That transport (table walk, timing, timeouts, interrupts) belongs to the
//! system chip crate; this crate holds what travels: the table entry and
//! frame codec ([`frame`]), the function codes and the device status block
//! ([`function`]), the device contract with the controller condition
//! ([`device`]), and the standard controller ([`controller`]).
//!
//! ## Frame format
//!
//! A frame is a sequence of 32-bit words, little-endian in memory. The first
//! word is the header. Official \[2], recalled.
//!
//! | Byte | Field |
//! |---|---|
//! | 0 | Command (signed: negative values are error replies) |
//! | 1 | Recipient address |
//! | 2 | Sender address |
//! | 3 | Number of additional words (0 to 255) |
//!
//! An address has the port number in bits 7..6, the main-device bit in bit 5
//! and one bit per expansion socket in bits 4..0. The host's address is the
//! port number with bits 5..0 clear. Official \[2], recalled.
//!
//! ## Quirks
//!
//! 1. In its reply a main device sets, in its own sender address, the socket
//!    bits of the sub-devices that are connected. This is how a program
//!    finds them without polling each socket. Consensus \[3]\[4].
//! 2. Function codes and function definition words are stored most
//!    significant byte first inside the little-endian frame, so the
//!    controller function (bit 0 in the specification) reads as
//!    `0x0100_0000` when the word is loaded as a little-endian integer.
//!    Consensus \[3]\[4]. [`function::FunctionSet::to_wire`] does the swap.
//! 3. Button bits of the controller condition are active low: 1 means
//!    released. Official \[5] §4.1.
//! 4. A port with nothing connected gives no reply; the transport stores the
//!    no-response code (`0xFFFF_FFFF`) in the receive buffer. After a parity
//!    error it stores `0xFFFF_FF00`. Official \[1] §5.1.1.
//! 5. The light gun does not report a position. A special table entry
//!    pattern puts the port into gun mode and the system chip latches the
//!    beam position when the gun's sensor fires. Official \[1] §5.1.
//!
//! ## Known unknowns
//!
//! - U-5270: whether a protocol-level memory unit is indistinguishable from
//!   the real unit, whose replies may come from its own firmware.
//! - U-5271: frame duration on the wire, reply latency, and what happens
//!   when a transfer started at vertical blank runs past the next one.
//! - U-5272: the condition formats of the special controllers (fishing
//!   controller, maracas controller, twin stick).
//! - U-5274: byte order of two status fields, the free status, and replies
//!   to malformed requests.
//!
//! ## References
//!
//! 1. Sega, *Dreamcast / Dev.Box System Architecture*, chapter 5 (Maple
//!    interface: command table, trigger, registers; control pad) and
//!    §8.4.1.2 (registers).
//! 2. Sega, *Maple Bus Specification* and the function specifications
//!    (FT0 controller, FT1 storage, FT2 LCD, FT3 timer, FT6 keyboard, FT7
//!    gun, FT8 vibration, FT9 pointing), developer documentation.
//! 3. Marcus Comstedt, "Dreamcast Programming: Maple bus",
//!    <https://mc.pp.se/dc/maplebus.html> and the controller page
//!    <https://mc.pp.se/dc/controller.html>.
//! 4. KOS homebrew system library documentation, Maple driver notes.
//! 5. Sega, *Function Type Specifications FT0: Controller Function*,
//!    revision 0.90, developer documentation.
//! 6. Sega, *Maple Bus 1.0 Peripheral Hardware Specifications: Dreamcast
//!    Controller*, revision 1.00, 21 May 1998, developer documentation.
//!
//! Claims marked "recalled" were written from memory of the cited document
//! in the run that created this crate and must be re-read against it
//! (plan ticket R-06) before behaviour depends on them.
//!
//! Checked against \[3] after the crate was written, with no difference:
//! the header byte order, the address bits, command codes 1 to 12 and 14
//! and the five error replies, the ten function codes, the 112-byte device
//! status layout and the controller condition bytes and button bits.
//! \[3] does not list command 13, which stays "recalled". The command table
//! entry was checked against \[1] §5.1.1.

#![no_std]
#![forbid(unsafe_code)]

pub mod controller;
pub mod device;
pub mod frame;
pub mod function;

pub use controller::Controller;
pub use device::{ControllerCondition, Device, Reply};
pub use frame::{Address, Command, Header, MAX_PAYLOAD_WORDS, TableEntry, TablePattern};
pub use function::{DeviceInfo, FunctionSet};
