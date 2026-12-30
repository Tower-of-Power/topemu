// SPDX-License-Identifier: MPL-2.0
//! Midway Zeus 1 — A-21113, TI `TMS320C32`, `ADSP-2104`, `PIC16C57`.
//!
//! # Used in
//! Mortal Kombat 4, two six-button panels and JAMMA harness. Switch
//! functions are official \[1]. Board selects below are single-source
//! comparisons \[2]–\[6]. No media, game registration or boot claim.
//!
//! # Overview
//! One tick is a 60 MHz input clock. H1 divides by two, the graphics
//! reference is 66,666,700 Hz with eight clocks per dot, and stereo DCS2
//! runs at 16 MHz. Scanout returns individual RGB555 samples. Native
//! SPORT1 words leave in pairs before any cabinet mixing. The clock grid
//! and within-tick ordering are proposed in \[7].
//!
//! # Register / port map
//! ```text
//! C32 word addresses (hex)              select
//! 000000-03ffff 400000-41ffff            main and fast RAM
//! 808000-8097ff 87fe00-87ffff            internal C32 peripherals and RAM
//! 880000-8803ff                         paired graphics ports (below)
//! 8d0000-8d0009                         board control, +2 CMOS enable,
//!                                       +3 watchdog cause, +6 revision
//! 990000-99000f                         0 DIP, 1 system, 2/3 players,
//!                                       4-7 UART/coin, 8-B DCS2,
//!                                       C/D PIC, E/F causes/enables
//! 9e0000 9f0000-9f7fff 9f8000           watchdog, low-byte CMOS, arm
//! a00000-ffffff                         linear ROM (LE pairs of x16)
//!
//! Zeus index 00/04/06 colour and texture, UV shifts and depth, descriptor
//! 08-0e XY, 4e weights, 52 stage B2, 5c blend, 60 draw, 70-74 XYZ,
//! 7e Z bias, 80 wide/empty IRQ, 84 render row, b0/b2 data, b4 address,
//! b6 bank/trigger/mask, c0-ca CRT, cc display, e0 FIFO, f0-f6 status
//! FIFO high byte      word count including header
//! 00/01 pointer 2 (zero 1), 13/67 object 1/3, 17/18 register 1/2,
//! 1a/1b sync 1, 1c/1e transform 8/13, 23/2e light 2, 25/28/30 quad 10
//! List 08 end, 0c pointer, 17/19 register (2 each), 25/28/30 quad 14
//! ```
//!
//! # Behaviour and quirks
//! 1. Odd narrow writes stage high halves. Even commits may trigger.
//!    Wave bank 0 has 512 × 2048 eight-byte blocks for lists, palettes
//!    and tiled indices. Bank 1 has 512 × 512 blocks of C0,C1,Z0,Z1.
//!    A 512-pixel line is half a physical row. Render row 80 hex and
//!    display address 00800000 select the second 256-line page. \[3]
//! 2. FIFO and model framing differ. The comparison rounds transformed
//!    coordinates to multiples of 32768, clips raw Z at 512, projects
//!    about (200.5,128.5), and compares signed biased depth inclusively.
//!    Index zero can suppress both colour and Z. Screen fills include
//!    both corner pixels. Short clear conjectures stop the parser. \[3]
//! 3. Sync pulses INT0 separately from blanking. FIFO empty drives INT2.
//!    INT1/3 have no confirmed MK4 source. One word or raster candidate
//!    per graphics clock, a 16-word queue and immediate CRT writes are
//!    provisional scheduling choices. \[2]\[3]\[7]
//! 4. Both sound latches need explicit ACK. PIC port C on the I/O ASIC
//!    carries a nibble plus strobe, port D reads eight data pins and
//!    ready. Only supplied firmware can drive a response. \[4]\[5]
//! 5. Even a denied CMOS write consumes the arm. Retained bytes are
//!    independent of PIC storage. \[2]
//!
//! # Known unknowns (Zeus range U-6340..U-6389)
//! - U-6340–6346 reset overlay, DMA, timers, waits and C32 revision.
//! - U-6350/6351 FIFO timing, short forms and pointer destinations.
//! - U-6352 light and fog equations. Retain normals and light with the
//!   comparison's constant initial intensity.
//! - U-6353–6355 coverage, blend precision, wave aliases and scan edges.
//! - U-6360/6361 SDRC overlaps, latch collisions and speaker routing.
//! - U-6362–6364 PIC wiring, watchdog reset domains and DIP polarity.
//! - U-6383 external clock/retained protocol. No synthetic RTC service.
//!
//! # References
//! 1. Midway, Mortal Kombat 4 16-40061-101, PDF pp. 13,17–18,41,45,52,54.
//! 2. MAME contributors, revision 163c0f30944484b8689670514e2d4e06ffbf1f40,
//!    src/mame/williams/midzeus.cpp:82–104,238–358,463–562,855–875,
//!    957–1056,1413–1452,1540–1604. Same revision for 3–5.
//! 3. `src/mame/williams/midzeus_v.cpp`:53–144,201–223,329–495,510–1050,
//!    1062–1262,1271–1501.
//! 4. src/mame/shared/dcs.cpp:349–386,797–858,954–1171,1456–1789,1866–2094.
//! 5. src/mame/williams/midwayic.cpp:418–629,735–859,1009–1244.
//! 6. docs/research/midway-zeus/README.md:47–100,298–422,526–699.
//! 7. docs/research/midway-zeus/plan.md:135–221. TI SPRU031F ch. 10–11
//!    (official strobe and processor-mode contract).
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;
mod board;
mod bus;
pub mod input;
mod raster;
mod sound;
mod state;
#[cfg(test)]
mod tests;
mod waveram;
mod zeus1;

pub use board::{Board, Config, Tick};
pub use bus::Bus;
pub use sound::PicWiring;
pub use zeus1::{Dot, Fault, Zeus1};

fn low(word: u32) -> u16 {
    let [a, b, _, _] = word.to_le_bytes();
    u16::from_le_bytes([a, b])
}

fn signed(word: u32) -> i16 {
    i16::from_le_bytes(low(word).to_le_bytes())
}

fn high(word: u32) -> u16 {
    low(word >> 16)
}

fn merge(old: u32, value: u32, mask: u32) -> u32 {
    (old & !mask) | (value & mask)
}
