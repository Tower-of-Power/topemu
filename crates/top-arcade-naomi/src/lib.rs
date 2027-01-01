// SPDX-License-Identifier: MPL-2.0
//! Sega NAOMI and NAOMI 2 — motherboard memory geometry, G1 word-latched
//! cartridge interface, serial EEPROMs and JVS cabinet I/O.
//!
//! # Used in
//!
//! - Sega NAOMI motherboards: `837-13544-01` / `171-7772F` (early Altera FLEX,
//!   `HD6417091` SH-4, `315-6267` CLX2, `315-6145` video, `315-6146` MIE,
//!   `315-6232` AICA, 2 MiB `27C160` EPROM at `IC27`, 32 KiB battery SRAM),
//!   `171-8183C` and `171-8183E` (Actel logic, `315-6318A` / `315-6258A` /
//!   `315-6146A` / `315-6232A`) \[1]\[3].
//! - Sega NAOMI 2 motherboard: `837-14009-01` / `171-8082C` (one `HD6417091`
//!   SH-4, two `315-6267` CLX2s with 2 × 16 MiB VRAM, `315-6289` ELAN geometry
//!   processor with 32 MiB local RAM, paired `315-6258` encoders) \[1]\[3].
//! - Cartridge PCBs: Plain EPROM/ROM, M1 (`171-7978B`, Actel logic + protected
//!   DMA stream), M2 (`171-7885A` / `171-7919A` / `171-8132B`, optional
//!   `315-5881` crypto/decompression and stacked second PCB at `+0x1000_0000`),
//!   and M4 (`171-8346C` NFS, Spartan `XC3S50`, `PIC16C621A`-backed read path,
//!   up to eight 64 MiB flash sockets) \[1]\[3].
//! - Cabinet I/O: `315-6146` MIE Maple-to-JVS bridge with ×8 `93C46`, mainboard
//!   SH-4 ×16 `93C46`, and Type 1 `837-13551` JVS I/O board \[1]\[3].
//!
//! # Overview
//!
//! NAOMI doubles the Dreamcast RAM capacities on one main SH-4 PCB: 32 MiB main
//! SDRAM (`0x0C00_0000..=0x0DFF_FFFF`, mirrored at `0x0E00_0000`), 16 MiB CLX2
//! VRAM per graphics chip (`2 × 16 MiB` plus 32 MiB ELAN geometry RAM on
//! NAOMI 2), 8 MiB AICA wave RAM (`0x0080_0000..=0x00FF_FFFF`), a read-only
//! 2 MiB boot EPROM (`0x0000_0000..=0x001F_FFFF`) and 32 KiB direct
//! battery-backed SRAM (`0x0020_0000..=0x0020_7FFF`) \[1]. This crate holds
//! NAOMI-specific board models with no dependency on `top-arcade` or the
//! Dreamcast console crates (`plan.md` §1) \[2].
//!
//! All board scheduling uses `DomainId::Arcade` on a `529_200_000_000 Hz`
//! rational grid (`2,646` ticks per 200 MHz SH-4 core cycle, `5,292` per
//! 100 MHz bus cycle, `10,584` per 50 MHz module cycle, `19,600` / `39,200`
//! per 27 / 13.5 MHz video dot, `15,625` per 33.8688 MHz audio reference
//! clock, `12,000,000` per 44.1 kHz native sample, `11,025,000` per 48 kHz
//! host sample, `264,600` per 2 Mbit/s Maple bit and `4,593,750` per
//! 115,200 bit/s JVS serial bit) \[2].
//!
//! # Register / port map
//!
//! ```text
//! Physical range / offset        Access   Function
//! 00000000..=001FFFFF            R        2 MiB boot EPROM (IC27 27C160, read-only)
//! 00200000..=00207FFF            R/W      32 KiB battery-backed SRAM (direct RAM;
//!                                         no Dreamcast flash command decode)
//! 005F6800..=005F69FF            R/W      Holly A system control & interrupt banks
//! 005F6C00..=005F6CFF            R/W      Maple table engine
//! 005F7000 +00 / +04             R/W      G1 PIO address latch high / low
//! 005F7000 +08                   R/W      G1 PIO 16-bit LE data (bit 31 advances +2)
//! 005F7000 +0C / +10             R/W      G1 DMA source address latch high / low
//! 005F7000 +14                   R/W      G1 board DMA count (units of 32 bytes)
//! 005F7000 +78 / +7C             W / R    Cartridge ID serial out (bits 0..3) / in (bit 15)
//! 005F7400 / 7800 / 7C00         R/W      Holly G1, G2 and graphics DMA registers
//! 005F8000..=005F9FFF            R/W      CLX2 A CORE, TA, SPG, palette and fog
//! 00700000..=00707FFF            R/W      AICA sound registers
//! 00710000..=0071000B            R/W      AICA RTC high, low, write-enable
//! 00800000..=00FFFFFF            R/W      8 MiB AICA shared wave RAM
//! 01000000..=01FFFFFF            R/W      G2 extension decode
//! 025F6800 / 7C00 / 8000         R/W      CLX2 B regs (NAOMI 2) / A mirror (NAOMI 1)
//! 04000000..=05FFFFFF            R/W      CLX2 A 16 MiB VRAM wide / narrow views
//! 06000000..=07FFFFFF            R/W      CLX2 B VRAM (NAOMI 2) / A mirror (NAOMI 1)
//! 085F6800 / 085F8000            W / R    NAOMI 2 broadcast control / CORE
//! 08800000..=088000FF            R/W      NAOMI 2 ELAN registers
//! 09000000..=09FFFFFF            W        NAOMI 2 ELAN command ingress
//! 0A000000..=0BFFFFFF            R/W      NAOMI 2 32 MiB ELAN local geometry RAM
//! 0C000000..=0DFFFFFF            R/W      32 MiB main RAM (mirrored at 0E000000)
//! 10000000..=11FFFFFF            W        CLX2 A TA / YUV / direct inputs
//! 12000000..=13FFFFFF            W        CLX2 B inputs (NAOMI 2) / A alt (NAOMI 1)
//!
//! Serial EEPROMs (93C46):
//!   Mainboard SH-4 port (×16):   bit 2 = SK, bit 3 = DI, bit 4 = DO (R), bit 5 = CS
//!   MIE GPIO 3/5 (×8):           GPIO 3 bit 4 = DI, 5 = CS, 6 = SK; GPIO 5 bit 7 = DO
//!   Monitor strap SW1:1:         MIE GPIO 5 bit 0 (1 = 31 kHz VGA, 0 = 15 kHz RGB)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Decode before aliasing (`memory.rs`).** NAOMI 1 mirrors CLX2 A register
//!    and VRAM windows at `+0x0200_0000`, whereas NAOMI 2 decodes `0x025F_*`,
//!    `0x0600_0000..=0x07FF_FFFF`, `0x085F_*`, `0x0880_0000..=0x0BFF_FFFF` and
//!    `0x1200_0000..=0x13FF_FFFF` explicitly to CLX2 B and ELAN before any
//!    image folding (`single-source` \[1]\[3]). Narrow 16 MiB VRAM adopts the
//!    coherent page/bank working hypothesis where bit 23 selects the 8 MiB page
//!    and bit 22 selects the 32-bit bank (`0x0040_0000 -> 0x0000_0004`,
//!    `0x0080_0000 -> 0x0080_0000`, `U-5841`).
//! 2. **Boot EPROM vs. battery SRAM (`memory.rs`).** `IC27` is a read-only
//!    2 MiB `27C160` EPROM; writes (including Dreamcast flash command bytes)
//!    never mutate ROM or enter a flash state machine. `0x0020_0000..=0x0020_7FFF`
//!    is 32 KiB direct battery SRAM with no flash unlock sequence; addresses
//!    `0x0020_8000..=0x005F_67FF` are unmapped (`single-source` \[1]\[3]).
//! 3. **G1 independent latches and count units (`cart.rs`).** PIO (`+00/+04`,
//!    data at `+08`) and DMA (`+0C/+10`) maintain independent 32-bit byte-offset
//!    latches where bit 31 enables advancing mode (`+2` per PIO word, `+unit`
//!    per DMA unit) and bit 31 = 0 holds fixed-address mode (`single-source`
//!    \[1]\[3], `U-5842`, `U-5843`). A write to the data port advances the PIO
//!    latch as a read does, also where only a ROM answers. Board DMA count (`+14`, 32-byte blocks),
//!    Holly byte length (`GDLEN`) and PIO word accesses are tracked separately.
//!    DMA commits in 32-byte aligned bursts plus 1..=31 byte final tails at the
//!    provisional 50 ns/byte (`26,460` Arcade ticks/byte, 1.6 µs per 32-byte
//!    burst) comparison rate (`U-5842`, `U-5843`). External board IRQ remains
//!    independent of DMA completion IRQ clear. Reset while a transfer is open
//!    aborts cleanly without corrupting already-committed host memory.
//! 4. **Side-effect-free peek (`memory.rs`, `cart.rs`, `io.rs`).** Debugger
//!    peeks never advance the G1 PIO latch, never toggle cartridge ID serial
//!    pins, never mutate EEPROM shifters and never count coin edges.
//! 5. **Security boundary (`cart.rs`).** A `315-5881` on an M2 board runs as a
//!    device with the key of its set ([`cart::cipher`]). M1 and M4
//!    (`PIC16C621A`) media profiles validate declared vs. attached protection
//!    devices and return explicit missing, mismatched, readout-only or
//!    unsupported errors rather than substituting raw bytes.
//! 6. **JVS wire framing, multi-node daisy-chain and single-edge coin counting
//!    (`io.rs`, `jvs.rs`).** JVS frames start with unescaped `0xE0`, escape
//!    `0xD0`/`0xE0` in body and checksum as `0xD0, byte - 1`, and count length
//!    after unescaping (`payload + 1`). [`jvs::JvsBus`] models `0`, `1`, or `2`
//!    daisy-chained nodes with authentic `SENSE` progression (`5 V` open ->
//!    `2.5 V` unaddressed -> `0 V` addressed), far-to-near `0xF1` assignment,
//!    addressed bad-checksum rejection (`JVS_STATUS_CHECKSUM_ERR`), rotary
//!    channel reads (`0x23`) and stalled-node timeouts (`U-5861`). Coin
//!    counters (`mod 16,384` on Type 1 `837-13551`) increment strictly on
//!    `0 -> 1` input edges; repeated JVS `0x21` polls or held switches never
//!    mint a duplicate credit (`single-source` \[1]\[3]).
//! 7. **`315-6146` MIE hardware execution model (`mie.rs`).** Models the Z80
//!    internal 2 KiB ROM (`0x0000..=0x07FF`), 2 KiB internal RAM
//!    (`0x7800..=0x7FFF`), optional 32 KiB external RAM (`0x8000..=0xFFFF`),
//!    the Maple engine (`0x7000..=0x7023`: control word, length and 32-byte
//!    buffer) with replies sent in parts of eight words and `20 µs`
//!    provisional transfer timing, the UART (`0x10..=0x15`) framed by the
//!    RS-485 driver enable (`0x90`), the cable sense (`0x91`), GPIO/ADC
//!    (`0x00..=0x0F`, including `93C46` ×8 pins and `SW1`/Test/Service on
//!    GPIO 5), 7-level IM 2 interrupt priority (`0xF2..=0xFE`), and an
//!    executable `top-z80` [`mie::MieController`] (`single-source` \[1],
//!    `U-5860`, `U-5863`).
//!
//! 8. **Populated media and specialised cabinets.** [`cart::population::Board`]
//!    keeps socket wiring independent of the archive parent. [`protection::PopulatedCart`]
//!    qualifies the fitted device and separates consumption from delivery.
//!    [`cabinets::Cabinet`] qualifies the complete panel before enumeration.
//!    Their checkpoints are private in-memory continuations independent of
//!    the machine's existing ANMC and ANMM wire layouts \[2].
//!
//! # Known unknowns
//!
//! - `U-5840` — NAOMI motherboard clock rates and phase relationships.
//! - `U-5841` — Narrow 16 MiB VRAM bank and page address bit selection.
//! - `U-5842` — G1 DMA tail bytes and board-count vs. Holly-length conflict.
//! - `U-5843` — G1 bus ownership, busy edges and transfer timing.
//! - `U-5846` — The protection port of an M2 board without a `315-5881`.
//! - `U-5848` — The `315-5881` outside its data port, and its speed.
//! - `U-5860` — MIE Z80 instruction timing and Maple reply deadlines.
//! - `U-5861` — JVS address sense timing, turnaround and recovery.
//! - `U-5862` — Pointer and optical sampling latency.
//! - `U-5863` — MIE requests longer than the buffer, other interrupt levels and
//!   the end of the reset flag.
//!
//! # References
//!
//! - \[1] `docs/research/naomi/README.md:1–777`, hardware survey and evidence
//!   index (MAME `163c0f30944484b8689670514e2d4e06ffbf1f40`, Flycast
//!   `fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc`).
//! - \[2] `docs/research/naomi/plan.md:1–532`, dependency graph, clock grid,
//!   state layout and M1–M3 acceptance plan.
//! - \[3] MAME contributors (`163c0f30944484b8689670514e2d4e06ffbf1f40`),
//!   `src/mame/sega/naomi.cpp:32–183,1291–1420,1519–1614,2975–3114`,
//!   `src/mame/sega/naomibd.cpp:7–75,95–205`,
//!   `src/mame/sega/naomig1.cpp:7–27,48–64,117–166`,
//!   `src/mame/sega/mie.cpp:29–73,108–381`,
//!   `src/mame/sega/jvs13551.cpp:27–53,105–195`,
//!   `src/devices/bus/jvs/jvs.cpp:181–205`,
//!   `src/devices/machine/jvsdev.cpp:40–190` (`single-source`).

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod cabinets;
pub mod cart;
pub mod dimm;
pub mod io;
pub mod jvs;
pub mod memory;
pub mod mie;
pub mod protection;

#[cfg(test)]
mod m2_tests;
#[cfg(test)]
mod m3_tests;
#[cfg(test)]
mod tests;
