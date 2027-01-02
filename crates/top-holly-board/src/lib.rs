// SPDX-License-Identifier: MPL-2.0
//! Shared SH-4 / Holly / `PowerVR2` / AICA / Maple board runner for Sega
//! Dreamcast, Sammy Atomiswave and Sega NAOMI.
//!
//! # Used in
//!
//! - Sega Dreamcast (`HKT-3000`, `16 MiB` main RAM / `8 MiB` VRAM / `2 MiB`
//!   wave RAM, `199.5 MHz` clock grid) \[1]\[2]
//! - Sammy Atomiswave (`AM3AGA-04` / `837-14624R`, `16 MiB` main RAM / `8 MiB`
//!   VRAM / `2 MiB` wave RAM, `200 MHz` Arcade clock grid) \[2]\[3]
//! - Sega NAOMI (`837-13544-01` / `171-8183*`, `32 MiB` main RAM / `16 MiB`
//!   VRAM / `8 MiB` wave RAM, `200 MHz` Arcade clock grid) \[4]\[5]
//!
//! # Overview
//!
//! `top-holly-board` is a kernel-free family crate that composes the common
//! silicon of the SH-4 / Holly architecture (`top-sh7750`, `top-holly`,
//! `top-pvr2`, `top-pvr2-format`, `top-aica`, `top-arm`, `top-maple` and
//! `top-audio`) behind two static contracts:
//!
//! - [`BoardProfile`]: immutable memory capacities (`16/8/2 MiB` vs.
//!   `32/16/8 MiB`), DMA [`top_holly::bus_dma::Reachability`], boot/backup
//!   window lengths, SH-4 straps and exact integer clock grids.
//! - [`BoardEndpoints`]: static board-specific adapter for boot/backup
//!   storage, G1 device ports and DMA unit source, Maple bus endpoint, G2
//!   external devices, external audio injection, SH-4 GPIO sense and
//!   board-local deadlines (`docs/research/atomiswave/plan.md` §2.2–§2.3
//!   `R1`–`R3`, `docs/research/naomi/plan.md` §5 `M1`).
//!
//! # Register / physical memory map
//!
//! ```text
//! Physical range              16/8/2 (DC / AW)              32/16/8 (NAOMI)
//! 0000_0000..=001F_FFFF       Boot (2 MiB DC / 128 KiB AW)  Boot (2 MiB EPROM)
//! 0020_0000..=0021_FFFF       Backup (128 KiB flash/SRAM)   Backup (32 KiB SRAM)
//! 005F_6800..=005F_69FF       Holly system bus (SB_*)       Holly system bus (SB_*)
//! 005F_6C00..=005F_6CFF       Holly Maple host              Holly Maple host
//! 005F_7000..=005F_70FF       Board G1 device registers     Board G1 device registers
//! 005F_7400..=005F_74FF       Holly G1 DMA & cycle timing   Holly G1 DMA & cycle timing
//! 005F_7800..=005F_78FF       Holly G2 DMA control          Holly G2 DMA control
//! 005F_7C00..=005F_7CFF       Holly graphics DMA control    Holly graphics DMA control
//! 005F_8000..=005F_9FFF       Holly CORE, TA, SPG, LUTs     Holly CORE, TA, SPG, LUTs
//! 0060_0000..=0060_07FF       G2 modem / cabinet I/O        G2 modem / cabinet I/O
//! 0070_0000..=0070_7FFF       AICA sound registers          AICA sound registers
//! 0071_0000..=0071_000B       AICA real-time clock          AICA real-time clock
//! 0080_0000..=00FF_FFFF       2 MiB wave RAM (0080..009F)   8 MiB wave RAM (0080..00FF)
//! 0100_0000..=01FF_FFFF       G2 expansion (area 0)         G2 expansion (area 0)
//! 0400_0000..=04FF_FFFF       8 MiB VRAM wide (0400..047F)  16 MiB VRAM wide (0400..04FF)
//! 0500_0000..=05FF_FFFF       8 MiB VRAM narrow (0500..057F) 16 MiB VRAM narrow (0500..05FF)
//! 0C00_0000..=0FFF_FFFF       16 MiB main RAM (4 mirrors)   32 MiB main RAM (2 mirrors)
//! 1000_0000..=11FF_FFFF       TA FIFO (poly / YUV / tex)    TA FIFO (poly / YUV / tex)
//! 1400_0000..=17FF_FFFF       G2 expansion (area 5)         G2 expansion (area 5)
//! 1C00_0000..=1FFF_FFFF       SH-4 internal (area 7)        SH-4 internal (area 7)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Geometry propagation everywhere.** Every CPU read/write, 32-byte store
//!    queue burst, TA parameter/YUV/direct-texture write, G1/G2/PVR DMA burst,
//!    AICA/ARM7DI wave RAM access and `PowerVR2` render/readout explicitly uses
//!    `profile.main_ram_len`, `profile.vram` (`VramGeometry`),
//!    `profile.wave_ram` (`WaveRamGeometry`) and `profile.reachability` so
//!    Dreamcast/Atomiswave wrap at 16/8/2 MiB while NAOMI addresses the full
//!    32/16/8 MiB space without aliasing (`single-source` \[3]\[5], U-5841).
//! 2. **Pending retry and raw Maple continuation.** G1 DMA dispatches through
//!    `BusDma::g1_step_with` so stalled endpoints return `Pending` without
//!    consuming data or mutating memory. Maple DMA dispatches through
//!    `MapleContinuation::step` so raw vendor commands (such as NAOMI MIE
//!    command `0x86`) and multi-chunk staging replies work alongside standard
//!    `top-maple` controllers (`single-source` \[4]\[5], U-5860, U-5910).
//! 3. **Zero dynamic dispatch and deterministic state.** All endpoint hooks
//!    are generic over `E: BoardEndpoints`. Board state serializes via
//!    `top-state` `Pod` (`HollyBoardState`) and `MemBlock` snapshots with
//!    pre-commit validation and zero wall-clock or host-thread nondeterminism.
//! 4. **Unmodified Dreamcast baseline.** Adding `top-holly-board` touches no
//!    `top-dc`, `top-machine-dc`, chip crate or `schemas/dc.lock` layout.
//!
//! # Known unknowns
//!
//! - `U-5226`, `U-5244`: exact Holly DMA timing and bus contention.
//! - `U-5250`, `U-5253`, `U-5259`: AICA ARM7DI clock ratio, bus holes and
//!   internal DMA duration.
//! - `U-5280`, `U-5283`, `U-5286`, `U-5287`: Dreamcast crystal ratio, area
//!   images, narrow register accesses and SH-4 reset mode pins.
//! - `U-5840`, `U-5841`, `U-5842`, `U-5843`, `U-5860`: NAOMI clocks, 16 MiB
//!   narrow VRAM page/bank layout, G1 DMA tails/timing and MIE Maple timing.
//! - `U-5900`, `U-5901`, `U-5910`, `U-5920`: Atomiswave clocks, address
//!   images, G1 DMA timing and JAMMA Maple bridge timing.
//!
//! # References
//!
//! - \[1] Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!   2 September 1999, §§2–5, 8 (`official`).
//! - \[2] `docs/research/atomiswave/plan.md:54–143,219–245`, reuse audit,
//!   dependency graph, `R1`–`R3` prerequisites and 200 MHz Arcade tick grid.
//! - \[3] `docs/research/atomiswave/README.md:1–500`, Atomiswave hardware
//!   study (`single-source`).
//! - \[4] `docs/research/naomi/plan.md:1–340`, NAOMI reuse audit, dependency
//!   graph, 200 MHz tick grid and M1 milestones.
//! - \[5] `docs/research/naomi/README.md:1–748`, NAOMI / NAOMI 2 hardware
//!   study (`single-source`).

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod board;
pub mod endpoints;
pub mod graphics;
pub mod map;
pub mod profile;
pub mod sound;

pub use board::{
    BOUNDARY_GUARD_CYCLES, BlockPass, FreeClocks, FreePart, HollyBlockRunner, HollyBoard,
    HollyBoardState, HollyRequests, HollySnapshot, TA_DMA_CHANNEL,
};
pub use endpoints::{
    BoardEndpoints, MapleScriptStep, SyntheticEndpoints, SyntheticG1, SyntheticG2, SyntheticMaple,
};
pub use map::{Target, decode};
pub use profile::{BoardClocks, BoardKind, BoardProfile, Sh4Straps};
pub use sound::{Sound, SoundState};
