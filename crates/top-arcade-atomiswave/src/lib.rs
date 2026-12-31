// SPDX-License-Identifier: MPL-2.0
//! Sammy Atomiswave (System X) — motherboard boot storage, G1 ROM cartridge
//! PCB profiles, the board logic that restores cartridge words, JAMMA / G2 / specialized
//! M4 cabinet control kits, and M4b deterministic communication modules.
//!
//! # Used in
//!
//! - Sammy `AM3AGA-04` motherboard (`HD6417091RA` SH-4, Sega `315-6267` /
//!   `315-6232` / `315-6258`, two ROMEO gate arrays, `W129AG` clock generator,
//!   Macronix `29L001MC` 128 KiB boot flash at `IC23`, `BS62LV1023TC` 128 KiB
//!   battery-backed SRAM, rechargeable `ML2020`) \[1]\[3].
//! - Sega `837-14624R` motherboard revision (`HD6417091T`, `315-6318A` /
//!   `315-6232A` / `315-6258A` / `315-6434`, 512 KiB `A29L004A` boot flash at
//!   `IC48`) \[1]\[3].
//! - Cartridge PCBs: Type 1 (`AM3AGB-04`, 8 MiB program flash + up to eight
//!   16 MiB mask ROMs), Type 2 (`AM3ALW-02`, up to four 128 MiB banks of three
//!   32 MiB mask slots plus flash sockets), Type 3 (`171-8355A`, up to eight
//!   16 MiB `MirrorFlash` parts) and development (`SYSTEMX 3MODE Rev.B`, sixteen
//!   8 MiB slots) \[1]\[3].
//!
//! # Overview
//!
//! Atomiswave pairs Dreamcast-sized RAM capacities (16 MiB main SDRAM, 8 MiB
//! Holly texture/frame RAM, 2 MiB AICA wave RAM) with arcade-specific boot
//! storage, a G1-attached ROM cartridge and JAMMA/G2 cabinet I/O \[1]. This
//! crate holds the Atomiswave-specific endpoint models with no dependency on
//! `top-arcade` or the Dreamcast console crates (`plan.md` §2.2) \[2].
//!
//! All board scheduling uses `DomainId::Arcade` on a `529_200_000_000 Hz`
//! rational grid (`2,646` ticks per 200 MHz SH-4 core cycle, `5,292` per
//! 100 MHz bus cycle, `10,584` per 50 MHz module cycle, `19,600` / `39,200`
//! per 27 / 13.5 MHz video dot, `15,625` per 33.8688 MHz audio reference
//! clock, `12,000,000` per 44.1 kHz native sample, `11,025,000` per 48 kHz
//! host sample and `264,600` per 2 Mbit/s Maple bit) \[2].
//!
//! # Register / port map
//!
//! ```text
//! Physical range / offset        Access   Function
//! 00000000..=0001FFFF            R/W      Boot flash (IC23 128 KiB, or active
//!                                         128 KiB slice of IC48 512 KiB)
//! 00200000..=0021FFFF            R/W      128 KiB battery-backed SRAM (direct
//!                                         byte-addressable, no flash unlock)
//! 005F7000 +00 / +04             W        Cartridge program word address lo/hi
//! 005F7000 +0C                   W        Directory record index (64 B stride)
//! 005F7000 +10                   W        File-origin record index (+8 B LE u32)
//! 005F7000 +14 / +18             W        File word displacement lo/hi
//! 005F7000 +80                   R/W      PIO word at program latch; Type 2
//!                                         write at word 007FFFFF selects bank 0..3
//! 00600000 +280                  R        Active-low coin chutes 1..4 (bits 0..3)
//! 00600000 +284                  R/W      Extension port 2/3 type ID (bits 7..4)
//! 00600000 +288                  W (R?)   Coin meters (bits 0..1), lockouts (2..3)
//! 00600000 +28C                  R/W?     Expansion parallel output latch (4P
//!                                         CN304 meters/lockouts, driving lamps/motor)
//! 01000000 +00 / +30             R        Optional G2 communication board ID
//!                                         (+00) and status (+30)
//! 01000000 +20..+2C              R/W      Optional G2 communication IRQ status
//!                                         (W1C +20), doorbell (+24), mask (+28),
//!                                         and control/reset (+2C)
//! 01010000..=01017FFF            R/W      Sega 837-14508R 32 KiB shared RAM
//!
//! FT0 controller mask (16-bit active-low LE on Maple ports 0 and 1):
//!   Player bits 0..=3 (U/D/L/R)   -> FT0 bits 4, 5, 6, 7
//!   Player bits 4..=8 (Push 1..5) -> FT0 bits 2, 1, 0, 10, 9
//!   Player bit 9 (Push 6)         -> unconnected (FT0 bit 8 released = 1)
//!   Player bit 10 (Start)         -> FT0 bit 3
//!   Service 1 / Test (port 0)     -> FT0 bits 13 / 14
//! DIP switches:
//!   SW-1 (bit 0)                  -> Off = 15 kHz RGB, On = 31 kHz VGA
//!   SW-2 (bit 1)                  -> Off = normal start, On = system menu
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Boot flash vs. battery SRAM (`memory.rs`).** The early boot aperture
//!    covers only `00000000..=0001FFFF` (`128 KiB`), leaving `00020000..=001FFFFF`
//!    unmapped in the M0 decoder (`single-source` \[3]\[4], U-5902). Writes to
//!    `00200000..=0021FFFF` hit the `BS62LV1023TC` SRAM directly with no flash
//!    unlock sequence (`single-source` \[3]\[4], `official` retention in \[5]).
//!    `IC48` exposes four 128 KiB slices independently of the visible window so
//!    full 512 KiB identity is preserved (`choice`, U-5902). Debugger peeks
//!    never toggle `DQ6` or advance flash state.
//! 2. **Cartridge addressing and banks (`cart.rs`).** Program, directory record
//!    and file selectors use distinct units: program word index × 2, 64-byte
//!    directory records relative to the data base, and file origin (LE `u32`
//!    at offset +8 inside `file_record`) plus file word displacement × 2,
//!    bounded to 27 bits within the active 128 MiB bank (`single-source`
//!    \[3]\[4], U-5911). Half-writes preserve the opposite halfword. On Type 2
//!    boards, writing `+80` while `prog_addr == 007FFFFF` latches bits `1..=0`
//!    as bank `0..=3` for data space while leaving the program socket fixed.
//!    Sparse backing up to 320 MiB stores only populated sockets and returns
//!    an explicit erase byte for unpopulated gaps without duplicating media in
//!    rewind slots (`choice`).
//! 3. **PIO and G1 DMA separation (`cart.rs`).** PIO reads at `+80` sample the
//!    program socket at `prog_addr * 2` and leave `prog_addr` stationary
//!    (`single-source` \[3]\[4]). G1 DMA transfers commit in up to 32-byte
//!    units (with short 1..=31 byte final tails such as 31/32/33-byte requests)
//!    at the provisional Flycast comparison rate of 27 core clocks per byte
//!    (`71,442` Arcade ticks/byte, U-5910). Readiness polling never consumes
//!    stream bytes; `GDAPRO` range checks precede any unit commit so faults
//!    never partially mutate state; reverse direction requests are rejected
//!    explicitly; cancellation halts future units while retaining committed
//!    progress (`choice`, U-5910).
//! 4. **Cabinet polarity and independent coin path (`io.rs`).** Logical inputs
//!    are active-high and converted to active-low hardware polarity at the
//!    board edge (`official` switch table \[5], `single-source` bit mapping
//!    \[3]\[4], U-5920). Coin chutes arrive at G2 `00600280` independently of
//!    Maple FT0 reports and never force a boot-time RAM-check shortcut
//!    (`choice`, U-5921). Coin closures and meter outputs track rising edges
//!    and timestamps so steady levels never double-count.
//! 5. **Board logic (`protection.rs`).** Words that leave by DMA, and the file
//!    origin that the port reads for itself, pass through a transform that an
//!    8-bit key selects. PIO words do not (`single-source` \[3]\[4]). The
//!    transform refuses no word. The one refusal is at load: the checksum of
//!    the restored program must equal the key of the set's recipe. The tables
//!    are properties of the chip and are in the source with their citation.
//!    No ROM image and no per-title workaround is.
//! 6. **Specialized M4 cabinet kits (`kits.rs`) and M4b comms (`comm.rs`).**
//!    4-player/4-chute (`ggisuka`), driving (`maxspeed`/`ftspeed`), light-gun
//!    (`sprtshot`), and relative-encoder (`basschal`) kits live independently
//!    behind the extension/Maple/G2 boundary, setting explicit `0x0060_0284`
//!    extension IDs (`U-5922`). Communication board options (`None`, `Serial`,
//!    `SamLan`, `SegaCommBoard`) and [`comm::OfflineLinkPeer`] operate purely
//!    on Arcade ticks with zero host sockets or wall-clock time, preserving
//!    absent vs. present-offline vs. linked diagnostics (`U-5931..U-5932`).
//!
//! # Known unknowns
//!
//! - `U-5900` — Clock generator ratios.
//! - `U-5901` — Address images and reset reads.
//! - `U-5902` — Boot flash decoding and persistence.
//! - `U-5903` — Ownership of retained settings.
//! - `U-5904` — Firmware entry and failure order.
//! - `U-5905` — Switch sampling and video routing.
//! - `U-5910` — G1 transfer visibility.
//! - `U-5911` — Bank and socket boundaries.
//! - `U-5912` — Cartridge write capability.
//! - `U-5913` — When the program checksum opens the data ROMs.
//! - `U-5920` — JAMMA bridge replies.
//! - `U-5921` — Meters, lockouts and chute levels.
//! - `U-5922` — Expansion ID and control reports.
//! - `U-5930` — Analogue audio path.
//! - `U-5931` — Serial, link and AW-NET selection.
//! - `U-5932` — Sega communication board startup.
//!
//! # References
//!
//! - \[1] `docs/research/atomiswave/README.md:1–500`, hardware survey and
//!   evidence index.
//! - \[2] `docs/research/atomiswave/plan.md:1–357`, dependency graph, clock
//!   grid, cabinet contract and M0 acceptance plan.
//! - \[3] MAME contributors, commit `7713cf7196a5f412c206117ce2c0d01320e5379f`,
//!   `src/mame/sega/dc_atomiswave.cpp:10–416,435–609,634–877,1008–1096`,
//!   `src/mame/sega/awboard.cpp:8–159,176–270,284–397`,
//!   `src/mame/sega/naomig1.cpp:7–27,48–64,117–241` (`single-source`).
//! - \[4] Flycast contributors, commit
//!   `6c97987589022eb883dcdc02c02ed69f1c44d247`,
//!   `core/hw/holly/sb_mem.cpp:48–127`,
//!   `core/hw/flashrom/nvmem.cpp:285–293,352–382`,
//!   `core/hw/naomi/awcartridge.cpp:16–93,170–355,410–487`,
//!   `core/hw/naomi/naomi.cpp:118–205`,
//!   `core/hw/naomi/atomiswave.cpp:34–144`,
//!   `core/hw/maple/maple_devs.h:102–122`,
//!   `core/hw/maple/maple_devs.cpp:217–242` (`single-source`).
//! - \[5] Sammy Corporation, *Atomiswave System Board Instruction Manual*,
//!   first edition, 1 December 2002, printed pp. 4–8, 10–14, 20–23 (`official`).

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod cart;
pub mod comm;
pub mod io;
pub mod kits;
pub mod memory;
pub mod protection;

#[cfg(test)]
mod tests;
