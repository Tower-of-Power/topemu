// SPDX-License-Identifier: MPL-2.0
//! Tomy Pyūta Jr. TP 2001 — TMS9995NL, TMS9918ANL and SN76489AN.
//!
//! # Used in
//!
//! Japanese NTSC console, 1983. The photographed console has one 12-key
//! panel and a socket for a pair of disc controllers. The Tutor and the
//! keyboard computers have different ROM and input wiring. \[1]\[2]
//!
//! # Overview
//!
//! On a nominal 10,738,635 Hz source (single-source \[4], crystal marking
//! in \[2]), one input period spans 15 ticks at 161,079,525 Hz. Dividing
//! by two gives the VDP dot, by three the PSG input, by four CPU CLKOUT.
//! One line lasts 342 dots or 171 CLKOUT, one field 262 lines. The VDP
//! drives composite video from 16 KiB private VRAM. Sound is mono. Chip
//! ratios are official \[3], fitted parts single-source \[2]. The machine
//! owns the chips, clocks, video sampling and output. This board selects
//! responders and retains the bus data and sound handshake across waits.
//!
//! # Register / port map
//!
//! Byte addresses, hex. Board selects are single-source per model
//! \[4]–\[6]. CPU storage is official \[3]. A dash means no responder.
//!
//! ```text
//! Address     Read                                     Write
//! 0000–3FFF   system ROM, RESET WP at 0 and PC at 2    —
//! 4000–7FFF   32 KiB cartridge lower half or —         —
//! 8000–BFFF   cartridge upper window or —              —
//! C000–DFFF   —                                        —
//! E000        VDP read buffer                          VRAM data
//! E002        VDP status and acknowledge               control byte
//! E108/E10C   —                                        ignored
//! E110        00                                       —
//! E200        —                                        PSG data
//! E800        player 1                                 —
//! EA00        panel functions                          —
//! EC00        panel colour and cursor                  —
//! EE00        player 2                                 —
//! F000–F0FB   CPU RAM                                  CPU RAM
//! FFFA–FFFB   CPU decrementer                          counter/reload
//! FFFC–FFFF   CPU RAM (NMI vector)                     CPU RAM
//! all others  —                                        —
//!
//! Mask         04     08     10    20       40    80
//! either pad   SL     SR     down  left     up    right
//! functions    ENTER  PALLET MODE  MONITOR  1     2
//! movement     col-L  col-R  left  up       down  right
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Each external byte gets one select on Start. A word visits even
//!    then odd, so a word at E000 cannot touch E002. Continue holds the
//!    sampled byte even after a destructive read. Internal cycles have
//!    no board data phase. READY low at RESET release disables automatic
//!    waits under TI's rule (official \[3], strap unknown). \[7]
//! 2. Require the 16 KiB Jr. ROM even with a cartridge. The recorded
//!    SHA-1 is `eebdc5c37d3b532edd5e5ca65eb785269ebd1ac0` (single-source
//!    \[4]). The 8 KiB board repeats at A000 (single-source \[5]). The
//!    16 and 32 KiB boards are linear from 8000 and 4000 respectively.
//!    Keep the slot selected across both Tutor bank writes per \[5]\[6],
//!    despite \[4]. Empty memory reads return FF per \[5] (single-source).
//! 3. Combine closed contacts within a row, active high. The two colour
//!    keys are independent of the arrows. Use both players per \[5]\[6]
//!    (single-source per model), despite unpopulated rows in \[4]. CRU
//!    addresses are serial bit indices. Even the Tutor keyboard range
//!    7600–763F has no Jr. responder here. Undriven CRUIN reads low by
//!    convention. CPU flags and MID stay inside the 9995. \[1]\[3]
//! 4. Control pairs arrive low byte first. Read setup prefetches, data
//!    advances modulo 4000, status returns and clears the frame (80),
//!    fifth sprite (40) and collision (20) flags and cancels a partial
//!    command. Frame pending and R1 bit 5 drive INT (official \[3]).
//!    Leave INT observable at the VDP, with no established CPU route.
//!    A no-wait CPU byte spans eight quarter dots. Provisionally sample
//!    and release together at its end (U-5829). The machine supplies
//!    that tick for each decoded operation. \[1]\[7]
//! 5. PSG bit 7 selects a register with bits 6–4 and writes a nibble.
//!    A continuation supplies six high tone bits. READY is busy for
//!    about 32 inputs (official \[3]). Use the sampled return path in
//!    \[6] (single-source) over the unwaited writes in \[4]\[5]. Count
//!    the next 32 input edges, then use the line sampled half a CLKOUT
//!    before the CPU checks it. This phase is provisional. \[1]\[7]
//!
//! # Known unknowns
//!
//! - U-5820 — oscillator phase, internal selects and reset strap.
//! - U-5821 — video interrupt and external sense wiring.
//! - U-5822 — PSG busy duration, connection and synchronizer phase.
//! - U-5823 — handset contacts, isolation and CRU aliases.
//! - U-5824 — slot select, 8 KiB mirror, byte aliases and open bus.
//! - U-5825 — CPU revision, timer writes and interrupt coincidences.
//! - U-5826 — firmware revisions, cold RAM and input prompts.
//! - U-5827 — recorder and expansion cartridge wiring.
//! - U-5828 — RF colour and audio response.
//! - U-5829 — VDP select, sample and release edges.
//!
//! # References
//!
//! 1. Board survey and source pins, `docs/research/pyuta-jr/README.md:22–29,44–66,154–325,438–503`.
//! 2. Tomy, manual §3 p. 15 and TP 2001 box, Cameron Kaiser's board
//!    and panel photographs, <https://www.floodgap.com/retrobits/tomy/pyuuta/pyuutajr.html>.
//! 3. Texas Instruments data manuals, TMS9995 pp. 8–14, 20–26, 55,
//!    TMS9918A §§2.1–2.4, 3.6 and SN76489AN pp. 2–5 fig. 1.
//!    Scans linked at `docs/research/pyuta-jr/README.md:461–463`.
//! 4. MAME `43299ee947b34307404b8c726a19cefd1357d1ad`,
//!    `src/mame/tomy/tutor.cpp:251–454,560–629,662–820` as surveyed in \[1].
//! 5. Toshiya Takeda, ePyuTa `2f350e59869ad52293c768e08dd1e6137001486b`,
//!    `source/src/vm/pyuta/memory.cpp:33–122,133–192,199–316` and
//!    `source/src/vm/pyuta/pyuta.cpp:44–79,142–148` as surveyed in \[1].
//! 6. `TomyTutor` MiSTer `62907aa50eaa16a780187bd58c7c49b4ae6f6b70`,
//!    `rtl/tutor.sv:80–97,123–181,221–252,263–270,640–713,861–874`
//!    and `rtl/sn76489/sn76489_latch_ctrl.vhd:87–116,134–136` in \[1].
//! 7. Shared pin contracts, `crates/top-tms9995/src/bus.rs:59–119,196–259`,
//!    `crates/top-vdp/src/ti.rs:85–110,277–316,478–555`,
//!    `crates/top-psg/src/lib.rs:198–200,254–265,865–879,1158–1188`.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

mod board;
mod input;
mod rom;
#[cfg(test)]
mod tests;

pub use board::{Board, Select};
pub use input::{Button, Inputs, Key, Player, Row};
pub use rom::{Cartridge, FIRMWARE_LEN, FIRMWARE_SHA1, Firmware, Geometry, MediaError};

use core::num::NonZeroU32;
use top_psg::{PsgConfig, Variant};
use top_vdp::ti::{self, TiPart};

/// The only fitted profile is the Japanese NTSC TP 2001.
pub const VIDEO: ti::Config = ti::Config {
    port: ti::PortTiming {
        select_to_sample: 8,
        sample_to_release: 0,
    },
    ..ti::Config::new(TiPart::Tms9918a, NonZeroU32::new(15).unwrap())
};
pub const SOUND: PsgConfig = PsgConfig {
    variant: Variant::Sn76489A,
};

pub const INPUT_TICKS: u64 = VIDEO.input_ticks.get() as u64;
pub const TICKS_PER_SECOND: u64 = 10_738_635 * INPUT_TICKS;
pub const DOT_TICKS: u64 = VIDEO.dot_ticks();
pub const PSG_TICKS: u64 = INPUT_TICKS * 3;
pub const CPU_TICKS: u64 = INPUT_TICKS * 4;
pub const LINE_TICKS: u64 = ti::DOTS_PER_LINE as u64 * DOT_TICKS;
pub const FIELD_TICKS: u64 = VIDEO.part.lines_per_field() as u64 * LINE_TICKS;

const _: () = assert!(PSG_TICKS == top_psg::MASTER_TICKS_PER_INPUT);
