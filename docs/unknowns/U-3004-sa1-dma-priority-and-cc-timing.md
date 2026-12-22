---
system: snes
component: "SA-1 DMA and CC1/CC2"
question: "How does `DPRIO` interleave CPU and DMA, does `DTC = 0` transfer 0 or 65,536 bytes, does DMA bypass write protection, and how does CC1 double-buffer tiles in I-RAM?"
impact: medium
impact_note: "concurrent CPU/DMA timing, CC1 S-CPU DMA races, and CC2 bank selection"
filed_from: "[SA-1 coprocessor specification](../../crates/top-core/src/snes/chips/sa1.rs) (issue #904) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3004 — DPRIO CPU/DMA interleaving, DTC = 0 count, DMA write protection, and CC1/CC2 pipeline timing

- System — `snes`
- Impact — medium
- Source keys and contract — SA-1 coprocessor specification (`crates/top-core/src/snes/chips/sa1.rs`), S-SNES-SA1 #904, M-SNES epic #651

## Question

On physical SA-1 hardware: (1) how does `DCNT.6` (`DPRIO = 0` CPU priority vs `DPRIO = 1` DMA priority) interleave SA-1 CPU cycles with normal DMA transfers? (2) Does `DTC = 0` transfer 0 bytes or 65,536 bytes? (3) Does normal DMA honor or bypass `CIWP`/`SIWP` and `BWPA`/`SWEN`/`CWEN` write protection, and what happens for invalid source/destination pairs? (4) How does Character Conversion Type 1 double-buffer tiles in I-RAM in the background, and does Type 2 select `BRF` bank 0 vs bank 1 by register address (`$2247` vs `$224F`) or by the internal row counter?

## Why it matters

SA-1 games running concurrent CPU work during DMA, relying on CC1 timing against S-CPU VRAM DMA, or invoking CC2 with non-alternating writes depend on accurate DMA arbitration and conversion timing.

## What the references say

All four references — Mesen2 (`20ba206cef`: `Sa1.cpp:355–368,582–657,776–842`), ares (`f14ca4059b`: `dma.cpp:1–128`, `io.cpp:469–484`), bsnes v115 (`8e80d2f8a4`), and MAME 0.289 (`sa1.cpp:322–410,926–1007`) — latch `DPRIO` (`$2230.6`) without modeling CPU/DMA interleaving (blocking SA-1 CPU execution for the full DMA), treat `DTC = 0` as 0 transferred bytes (with ares/bsnes/MAME post-decrementing `DTC` to `$FFFF`), bypass I-RAM and BW-RAM write protection during normal DMA, model CC1 instantaneously on tile-boundary S-CPU reads instead of background double-buffering, and select the CC2 `BRF` bank via `row & 1` regardless of whether `$2247` or `$224F` triggered the row. Mesen2 omits checking `DMAEN` on the `$2236` CC1 trigger (`Sa1.cpp:357`), whereas ares, bsnes, and MAME require `DMAEN = 1`; MAME omits resetting the CC2 row counter when `DMAEN` is cleared to `0` (`sa1.cpp:781`).

## How it could be settled

Run a hardware test ROM on an SA-1 cartridge measuring SA-1 loop progress during long ROM→I-RAM and BW-RAM→I-RAM DMAs with `DPRIO = 0` vs `1`, testing `DTC = 0`, probing protected I-RAM/BW-RAM DMA targets, inspecting I-RAM mid-CC1 transfer before the S-CPU reads tile 0, and writing `$2247` twice consecutively in CC2 mode.

## Current implementation choice

Follow Mesen2's normal DMA and CC1/CC2 baseline (CPU stalled during normal DMA, `DTC = 0` transfers 0 bytes, write protection bypassed during DMA, on-demand CC1 tile conversion, `row & 1` CC2 bank selection, `DMAEN = 0` resets CC2 row counter; `crates/top-core/src/snes/chips/sa1.rs`, notes 5–6).
