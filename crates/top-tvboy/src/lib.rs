// SPDX-License-Identifier: MPL-2.0
//! Gakken Compact Vision TV Boy — MC6801U4 or HD6801V0P, MC6847P and HM6116P-4.
//!
//! # Used in
//!
//! Japanese NTSC console, 1983. Each of the six retail cartridges supplies
//! its own MCU and program. Five use the U4 and one the V0P (single-source
//! \[1]\[2]). Fitting the cartridge fixes the part for the life of the board.
//!
//! # Overview
//!
//! The MCU oscillator and VDG CLK run at a nominal 315/88 MHz. One clock
//! advances two video dots and a quarter of one E cycle. With 228 clocks
//! per line and 262 lines per field this gives 14,934 E cycles per field.
//! The MCU and VDG share 2 KiB. Outputs are native VDG dots including
//! blanking and the integrated mono signal. The character generator takes
//! separate decoded glyph rows. There is no console boot ROM, cartridge
//! bank register or external work RAM in the retail map (single-source
//! \[1]\[2]\[3]). The local integer time grid follows \[4].
//!
//! # Register / port map
//!
//! Hexadecimal byte addresses in expanded mode 6. Internal decoding,
//! direction and peripheral overrides belong to the MCU (official \[5]).
//! Board connections are single-source \[1]\[2].
//!
//! ```text
//! 0000,01 W    P1, P2 direction           0002,03 RW  P1, P2 data
//! 0005    W    P4 address enables         0007    R   P4 input
//! 0008–0E RW   timer                      0010–13 RW  serial
//! 0014    RW   RAM control                0015–1F     U4 timer / V0P reserved
//! 0040–7F RW   U4 RAM only                0080–FF RW  common RAM
//! 1000–17FF RW shared 6116                2000    W   display latch
//! F000–FFFF R  fixed 4 KiB MCU mask       FFFE–FFFF R reset vector, high first
//! others       no board responder
//!
//! 2000   D5 CSS   D4 A/G   D3 A/S   D2 INT/EXT   D1 GM0   D0 GM1
//! P1     7 HS     6 wave   5 gate   1 stick row   0 action row
//! P2     7..5 mode 110    4 right    3 left   2 down     1 up     (P11 low)
//!                         4 open     3 Pause  2 Start/B  1 A      (P10 low)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Capture the external address at falling AS, resolving undriven
//!    P4 lines high. Only the falling E sample transfers data. Leave
//!    internal cycles to the part, including its 192 or 128 bytes of
//!    enabled RAM (official \[5]\[6]). Use the narrow external selects
//!    of \[2] over the wider windows in \[7] (single-source).
//! 2. A VDG fetch uses DA0–10 and takes INV from the same byte's D6.
//!    A/S always comes from the latch. GM2 stays low, so graphics
//!    selections 0,1,2,3 in latch order give CG1, CG2, RG1, RG2.
//!    Fetch before a coincident store, with no added wait (wiring
//!    single-source \[2], modes official \[3], tie provisional \[4]).
//! 3. P17 follows the HS pin directly. Falling FS pulls IRQ1 low for
//!    15 µs even though FS stays low for 32 lines. A masked request can
//!    expire (single-source \[2]\[7], IRQ sampling official \[5]).
//! 4. Both rows and all four returns are active low. A closure on
//!    either selected row pulls its column low. Start and B share one
//!    switch. Pause is a separate contact (controls official \[8],
//!    wiring single-source \[2], Pause omitted by \[7]).
//! 5. P15 holds full gain. Release attenuates immediately and every
//!    millisecond after that. P16 still switches during the tail
//!    (single-source \[1]\[2]). Integrate the prior level up to each
//!    edge, preserving partial 48 kHz samples across fields \[4].
//!
//! # Known unknowns
//!
//! No ledger range is allocated. Numbers refer to \[1]. Working choices
//! below are provisional, with no board measurements.
//!
//! - Q1 — mode 6 straps, P20 held low, address latch location and part revisions.
//! - Q2 — aliases and initial levels. Use FF for open bus, zero RAM and
//!   latch on power-up. Warm reset affects the cartridge MCU alone.
//! - Q3 — V0P timer discrepancies follow the shared MCU model \[6].
//! - Q4 — fitted mask, GM2 strap and external text wiring. Feed the RAM
//!   byte directly in external text mode.
//! - Q5 — composite levels, phase and RF path. Retain native colour codes.
//! - Q6 — line length, sync and oscillator phase. Start AS on dot zero.
//! - Q7 — 6116 arbitration and possible display corruption on overlap.
//! - Q8 — reset with switches held, Pause polarity and ghosting. Assume
//!   independent switches and pulled-up inactive rows.
//! - Q9 — sound bias, gain, filter and routing. Float P15 and P16 low.
//!
//! # References
//!
//! 1. Board survey, `docs/research/tvboy/README.md:32–113,139–176,223–272,298–315,369–408,450–467`.
//! 2. [MAME](https://github.com/mamedev/mame/tree/801aa73f243cf457d6fb1b2c6e82e7b2387ebadd)
//!    `801aa73f243cf457d6fb1b2c6e82e7b2387ebadd`, `src/mame/misc/ctvboy.cpp:5–19,101–113,121–190,198–202,210–224,232–273`
//!    and `hash/ctvboy.xml:1–90`, surveyed in \[1].
//! 3. Motorola MC6847, DS9823-R1, pp. 5–14, 18–22, Table 1, Figs. 6, 13, 21–22.
//! 4. Board timing and ordering proposal, `docs/research/tvboy/plan.md:27–43,79–98,155–156`.
//! 5. Motorola MC6801U4, pp. 3-137–153, Figs. 7, 16, and Hitachi HD6801V0,
//!    pp. 867–878, Fig. 20. Scans for \[3]\[5] in `docs/research/tvboy/README.md:474–481`.
//! 6. Shared pin contracts, `crates/top-m6801/src/mcu.rs:55–106,145–227,313–332`
//!    and `crates/top-mc6847/src/vdg.rs:25–60,345–416,532–541`.
//! 7. tanam, `yaTVBOY` `cbca8ae3dc05cedac257c33bf07d5c9f1d21ca4b`,
//!    `src/vm/tvboy/memory.cpp:28–75,83–120` and `src/vm/tvboy/tvboy.cpp:35–59` in \[1].
//! 8. Gakken, cartridge 4 manual, pp. 4, 9–13, `docs/research/tvboy/README.md:482–483`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

mod board;
mod input;
mod sound;
#[cfg(test)]
mod tests;

pub use board::{
    Board, BoardState, Cartridge, Contacts, MediaError, Output, Scalars, TimeError, VRAM_LEN,
};
pub use input::{Button, Inputs};
pub use sound::{FULL_GAIN, Sound};
pub use top_m6801::Variant;
pub use top_mc6847::{CharacterRows, DotOutput};

pub const TICKS_PER_SECOND: u64 = 26_460_000_000;
pub const DOT_TICKS: u64 = 3_696;
pub const CLOCK_TICKS: u64 = DOT_TICKS * top_mc6847::DOTS_PER_CLOCK as u64;
pub const E_TICKS: u64 = CLOCK_TICKS * 4;
pub const LINE_TICKS: u64 = CLOCK_TICKS * top_mc6847::CLOCKS_PER_LINE as u64;
pub const FIELD_TICKS: u64 = DOT_TICKS * top_mc6847::DOTS_PER_FIELD as u64;
pub const IRQ_TICKS: u64 = TICKS_PER_SECOND / 1_000_000 * 15;
pub const DECAY_TICKS: u64 = TICKS_PER_SECOND / 1_000;
pub const SAMPLE_TICKS: u64 = TICKS_PER_SECOND / 48_000;
