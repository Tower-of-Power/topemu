// SPDX-License-Identifier: MPL-2.0
//! `ColecoVision` main logic board: units, connectors and peripherals.
//!
//! # Used in
//!
//! The `ColecoVision` console in its 60 Hz and 50 Hz versions. The machine
//! assembly that schedules these units with the processor and the video and
//! sound chips is `top-machine-coleco` (plan ticket M1).
//!
//! # Overview
//!
//! A Z80A at 3.579545 MHz, a TMS9928A (60 Hz) or TMS9929A (50 Hz) video chip
//! with 16 KiB of its own RAM, an SN76489AN sound chip, 8 KiB of firmware
//! ROM and 1 KiB of static RAM. One 7.15909 MHz crystal clocks everything:
//! it is halved for the processor and the sound chip, and the video chip
//! takes the third harmonic of the processor clock, so the two are locked at
//! 1:3 and a line of 342 dots is exactly 228 processor clocks. \[1]
//!
//! The processor, video and sound chips are the existing `top-z80`,
//! `top-vdp` (TI part) and `top-psg` crates; the Super Game Module's sound
//! chip is `top-ay`. This crate holds what is particular to the board.
//!
//! # Register / port map
//!
//! ```text
//! Address       | Select             | Contents
//! $0000-$1FFF   | internal           | firmware ROM, 8 KiB
//! $2000-$5FFF   | expansion          | nothing on the stock console
//! $6000-$7FFF   | internal           | 1 KiB RAM, eight mirrors ($7000 nominal)
//! $8000-$9FFF   | cartridge select 1 | cartridge
//! $A000-$BFFF   | cartridge select 2 | cartridge
//! $C000-$DFFF   | cartridge select 3 | cartridge
//! $E000-$FFFF   | cartridge select 4 | cartridge
//! ```
//!
//! ```text
//! Port      | Write                       | Read
//! $00-$7F   | not decoded (expansion)     | not decoded (expansion)
//! $80-$9F   | controllers to keypad mode  | not connected
//! $A0-$BF   | video chip, A0 = MODE       | video chip, A0 = MODE
//! $C0-$DF   | controllers to joystick mode| not connected
//! $E0-$FF   | sound chip                  | controllers, A1 selects the port
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Memory decode.** A 74LS138 on A15–A13, gated by /MREQ and /RFSH,
//!    makes eight 8 KiB selects. The RAM chips see A9–A0 only. An expansion
//!    unit can disable the internal selects and answer in their place.
//!    \[1] (`official`), \[2] (`single-source` for the gating and the
//!    override). See [`memory`].
//! 2. **Port decode.** A 74LS138 on A6, A5 and /WR, enabled by A7 high and
//!    /IORQ low. /RD and /M1 are not part of it. \[2]\[3] (`consensus` of
//!    two community documents). See [`io`].
//! 3. **Interrupts.** The video chip's interrupt output drives the
//!    processor's non-maskable input, once per field while the chip's enable
//!    bit is set. The maskable input is driven by the controllers' rotary
//!    encoders through a one-shot per connector, and by the expansion
//!    connector. \[1] (`official`), \[2] (`single-source` for the pulse).
//! 4. **Wait states.** The sound chip's READY output is tied to the
//!    processor's /WAIT, so a sound write stalls the processor while the
//!    chip takes the byte. \[1] (`official`.) A community schematic redraw
//!    also shows a flip-flop that adds one wait state to every opcode fetch,
//!    and two emulators charge the same. \[2] (`consensus`.) Neither is
//!    modelled in this crate: the lengths belong to the machine assembly
//!    and their evidence is in U-4001.
//! 5. **Field rate.** Both versions are modelled on the same tick grid with
//!    262 or 313 lines per field. The source of the processor clock on the
//!    50 Hz console is U-4000. See [`timing`].
//! 6. **Firmware.** The 8 KiB ROM is required. At reset it looks at the two
//!    bytes at `$8000`: `$AA $55` shows the title screen and then starts the
//!    cartridge, `$55 $AA` starts it at once. \[4] (`official`,
//!    second-hand). See [`cart::Header`].
//! 7. **Cartridges and expansion.** See [`cart`] for the three cartridge
//!    boards and [`sgm`] for the Super Game Module. Expansion Module #1 (the
//!    2600 adapter) is a later, optional ticket of the plan (EM1).
//! 8. **Controllers.** See [`controller`].
//!
//! # Known unknowns
//!
//! - U-4000 — processor clock source on the 50 Hz console.
//! - U-4001 — exact length of the READY stall.
//! - U-4002 — Super Game Module sound chip clock and mix level.
//! - U-4003 — reads of a standard cartridge above the end of its ROM.
//! - U-4004 — whether a write selects a `MegaCart` bank.
//! - U-4005 — Super Game Module latch details.
//! - U-4006 — Activision board details.
//! - U-4007 — cartridge header pointers from a second source.
//! - U-4008 — strobes during interrupt acknowledge; a hardware check of
//!   undriven reads and of the mode latch at power-on.
//! - U-4009 — encoder interrupt pulse lengths and direction sign.
//! - U-4011 — Roller Controller axis per connector and JOYSTICK position.
//! - U-4012 — Opcode board and battery SRAM board, not modelled.
//! - U-4013 — console state while Expansion Module #1 runs.
//!
//! # References
//!
//! 0. Project research note and plan: `docs/research/coleco/README.md` and
//!    `docs/research/coleco/plan.md`.
//! 1. Coleco Industries, *`ColecoVision` Technical Manual*, section III
//!    (clock generation, memory, hand control interface, RF modulator).
//! 2. "Colecovision Logic Blocks", a community redraw of the logic board
//!    schematic, Rev D.
//! 3. "ADAM I/O Port Address Map" v3.2 (community analysis).
//! 4. Hardware appendix and overview page of the "`ColecoVision` Coding
//!    Guide", citing Coleco's programmers' manual. Only those pages were
//!    used. The document also holds a firmware listing: evidence to read,
//!    never to copy.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod cart;
pub mod controller;
pub mod io;
pub mod memory;
pub mod profile;
pub mod sgm;
pub mod timing;

/// Provisional family machine tag for chunked state files. The architecture
/// guardian assigns the final value at integration (plan ticket K1).
pub const MACHINE_TAG: [u8; 4] = *b"CLCO";
