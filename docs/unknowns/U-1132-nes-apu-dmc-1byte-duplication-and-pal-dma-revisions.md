---
system: nes
component: "DMC DMA revisions"
question: "Which exact RP2A03/RP2A07/UA6527P revisions exhibit the 1-byte sample duplication glitch, implicit abort window, and PAL opcode-only DMA / `$4016` conflict behavior?"
impact: medium
impact_note: "cycle-exact controller polling and DPCM sync diagnostics"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1132 — DMC 1-byte sample duplication glitch, implicit abort window, and PAL DMA revision matrix

- System — `nes`
- Impact — medium
- Source keys and contract — Ricoh 2A03 APU specification (`crates/top-apu/src/lib.rs`), S-NES-APU #504, M-NES epic #353

## Question

Which exact Ricoh and clone die revisions (`RP2A03E`, early vs late `RP2A03G`, `RP2A03H`, `RP2A07`, `RP2A07A`, `UA6527P`) exhibit the 1-byte DMC sample duplication glitch, the 1-cycle implicit aborted reload DMA, and PAL opcode-fetch-only DMA gating (plus PAL `$4016`/`$4017` DMA read-conflict behavior)?

## Why it matters

Cycle-exact controller polling routines, DPCM synchronization tricks, and diagnostic suites (`AccuracyCoin`, `dmc_dma_during_read4`, `sprdma_and_dmc_dma`) depend on exact DMA halt/abort cycle counts and whether a 1-byte sample triggers a second fetch or a single-cycle aborted halt.

## What the references say

Mesen2 (`b9fa69dd`: `Core/NES/APU/DeltaModulationChannel.cpp:90-110, 240-275`, `Core/NES/NesCpu.cpp:324-380, 480-515`) models the 1-byte sample duplication glitch when a non-looping 1-byte DMA completes on the exact cycle the bit counter wraps (`bits_remaining == 8 && timer == period`) as a configurable revision flag (noting presence on late `RP2A03G` circa 1990+ and all `RP2A03H`), always models the 1-cycle aborted reload DMA when completion lands on the APU cycle immediately before wrap (`bits_remaining == 1 && timer < 2`), gates PAL DMA startup to opcode-fetch cycles only (`NesCpu.cpp:331-334`), and explicitly marks PAL `$4016`/`$4017` repeated-read bus-conflict behavior as unknown (`NesCpu.cpp:490-495`). ares (`f14ca405`: `ares/fc/apu/dmc.cpp:1-80`, `ares/fc/cpu/timing.cpp:49-107`) does not model the 1-byte duplication glitch, the `$4015` disable delay/abort handoff, or PAL opcode-only DMA gating.

## How it could be settled

Run `AccuracyCoin`'s DMC DMA tests and custom 1-byte boundary sweep ROMs on dated specimens of `RP2A03E`, early/late `RP2A03G`, `RP2A03H`, `RP2A07`, `RP2A07A`, and `UA6527P`, plus logic-analyzer captures of `/OE1`, `/OE2`, `M2`, and `R/W` during PAL DMC DMA coinciding with `$4016`/`$4017` reads.

## Current implementation choice

Follow Mesen2 as the M-NES reference contract: model the 2-or-3-cycle `$4015` load and disable delays, the 1-cycle aborted DMA handoff (`DmcDmaRequest::Abort`), and the pre-wrap 1-byte implicit abort unconditionally; expose the same-cycle 1-byte sample duplication glitch as a chip-profile flag (off on early `RP2A03G`, on for late `RP2A03G` / `RP2A03H`); and retain Mesen2's PAL opcode-fetch DMA gating and no-bit-deletion PAL `$4016`/`$4017` rule in `S-NES-SYS`.
