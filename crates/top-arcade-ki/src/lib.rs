// SPDX-License-Identifier: MPL-2.0
//! Rare / Midway Killer Instinct, PCB 5770-14397-03, `IDT79R4600-100MS`.
//!
//! ## Used in
//! KI A-19650-40047, dedicated KI2 A-20333 and KI2 with A-20348 kit.
//! The kit retains the original `U96` and adds logic on the IDE cable. \[1]
//!
//! ## Overview
//! The 50 MHz reference feeds a 100 MHz little-endian CPU and a 6.25 MHz
//! raster. The CPU transfers disk words and draws into shared SRAM. The
//! map provides no independent blitter registers. A 10 MHz `ADSP-2105` and
//! mono DCS 2K drive both speakers. Single-source (MAME) \[2]\[3].
//!
//! ## Register / port map
//! ```text
//! Physical bytes    Access
//! 00000000-0007ffff SRAM including both pictures
//! 08000000-087fffff DRAM
//! 10000000 + KI/kit  KI2   read                      write
//!            80      98    player 1                  page D2
//!            88      90    player 2                  sound /RESET D0
//!            90      80    volume and input empty    sound strobe D1
//!            98      a0    high                      sound data D15:0
//!            a0      88    DIP 1 and 2               ignored
//!            b0      b8    high                      coin latch
//! 10000100-1000013f ATA data, error/features, count, sector, cylinder
//!                   low/high, device/head, status/command (stride 8)
//! 10000170-10000173 alternate status / device control
//! 1fc00000-1fc7ffff U98 read only
//! ```
//!
//! ## Behaviour and quirks
//! 1. Single-source \[2]. Scan 320 × 240 of 406 × 261 dots. Bit 2 selects
//!    byte 30000 or 58000 hex. Each little-endian halfword has R in the
//!    low five bits, then G and B. The high bit and page tails are skipped.
//!    Vertical blank drives `IP2` and the disk independently drives `IP3`.
//! 2. Single-source \[2]\[4]. The two words of each ATA slot alias, except
//!    that only the lower device/head word clocks the kit. Status consumes
//!    the pending interrupt. Alternate status leaves it latched. Preserve
//!    disk writes in an overlay. No separate battery store is established.
//! 3. Single-source \[2]\[3]. Merge enabled lanes before detecting a rising
//!    strobe. The command asserts `IRQ2` until a DSP read. A reply is private
//!    to DCS. The host sees input-empty on bit 1, high when ready.
//! 4. Controls are active low. The manuals establish two attack rows and
//!    door interlock (official \[1]), the bit assignments follow \[2].
//! 5. Provisional grid \[5]. At a tie settle ATA and blank levels, clock
//!    sound before a new host post, and let CPU stores reach SRAM before
//!    the pixel fetch. Accept each processor beat without added waits.
//!
//! ## Known unknowns
//! * U-6300 and U-6301 — mode straps, lane aliases and bus waits.
//! * U-6302 — watchdog service and reset domains. No autonomous timeout.
//! * U-6310 and U-6311 — factory identification and disk latency.
//! * U-6312 and U-6313 — kit reset wiring and retained settings.
//! * U-6320 and U-6321 — page sampling, door sense and meter signals.
//! * U-6330 and U-6331 — host collisions and serial phase.
//!
//! ## References
//! 1. Midway operator manuals 16-40047-101 pp. 10–15,28,34,37–38,
//!    16-40064-101 pp. 15–20,29,33,44 and 16-45064-101 pp. 9–12,44–45,50–51.
//! 2. MAME contributors, <https://github.com/mamedev/mame/tree/7713cf7196a5f412c206117ce2c0d01320e5379f/src>,
//!    `mame/rare/kinst.cpp:26–181,221–285,313–350,360–455,465–562,572–741,752–850`.
//! 3. Same revision, `mame/shared/dcs.cpp:174–217,273–288,476–496,755–790,909–939,1456–1596,1960–2094`.
//! 4. Same revision, `devices/machine/atahle.cpp:537–670,729–875` and
//!    `devices/machine/atastorage.cpp:42–176,247–295,311–511,568–676,794–815`.
//! 5. Board study `docs/research/killer-instinct/README.md:30–67,90–237,239–313,330–371`
//!    and `docs/research/killer-instinct/plan.md:197–206,217–265`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

mod board;
mod bus;
mod ide;
mod input;
mod sound;
mod state;
#[cfg(test)]
mod tests;
mod video;

pub use board::{Board, BoardError, Event, MASTER_HZ, Profile};
pub use ide::{Disk, Geometry};
pub use input::{Inputs, Player};
pub use state::Checkpoint;
pub use video::{FRAME_TICKS, HEIGHT, LINE_TICKS, VBLANK, WIDTH};
