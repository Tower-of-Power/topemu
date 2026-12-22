---
system: nes
component: "MMC3 / MC-ACC"
question: "What is the exact `M2`-edge phase of the `A12` filter across Sharp/NEC MMC3 revisions, does `MC-ACC` count falling or rising `A12` edges, and what does back-to-back `$C001` corrupt?"
impact: high
impact_note: "scanline splits, manual `$2006` clocking (`mmc3_test_2`), and `MC-ACC` titles"
filed_from: "NES tier-1 and tier-2 board research (#513)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1141 — MMC3 A12 M2-low filter phase, MC-ACC edge polarity, and consecutive $C001 writes

- System — `nes`
- Impact — high
- Source keys and contract — NES / Famicom cartridge images, board contract and tier-1 boards (`crates/top-cart/src/nes/mod.rs`), S-NES-BOARD #513, M-NES epic #353

## Question

Across Sharp `MMC3A`, Sharp `MMC3B`/`MMC3C`, NEC `MMC3B`/`MMC3C`, and Acclaim `MC-ACC` (Mapper 4 submappers 0, 3, and 4), what is the exact CPU `M2`-falling-edge phase requirement of the PPU `A12` low-pass filter (including PPU/CPU sub-cycle alignment on NTSC, PAL, and Dendy), does Acclaim `MC-ACC` advance its divide-by-8 prescaler on falling or rising `A12` edges, and what exact counter corruption occurs when software writes `$C001` repeatedly without an intervening `A12` clock?

## Why it matters

Scanline-exact raster splits, manual `$2006` clocking (`mmc3_test_2` tests 1–6), and Acclaim `MC-ACC` retail titles depend on exact `A12` filter thresholds and prescaler edge timing.

## What the references say

Mesen2 (`b9fa69dd`: `Core/NES/Mappers/Nintendo/MMC3.h:298-334`, `Core/NES/Mappers/Mmc3Variants/McAcc.h:34-52`) detects an `MMC3` `A12` rising edge when `A12` was low for at least 3 CPU `M2` cycles (`_console->GetMasterClock() - _a12LowClock >= 3`) and clocks `MC-ACC` on the 1st of every 8 **falling** `A12` edges (resetting the pulse counter on `$C001`), without modelling a consecutive-`$C001` glitch. ares (`f14ca405`: `ares/fc/cartridge/board/hvc-txrom.cpp:226-250`) uses a fixed 6-CPU-cycle post-rise cooldown (`irqDelay = 6`) for `MMC3`, does not separate the reload flag from `irqCounter == 0` (omitting the Sharp `MMC3A`/NEC zero-reload distinction), and clocks `MC-ACC` on **rising** `A12` edges. NESdev hardware measurements report that Sharp/NEC `MMC3` filters `A12` through 3 falling edges of `M2` (~2–3 CPU cycles depending on phase), that `MC-ACC` counts 8 `A12` falling edges per scanline clock, and that some Sharp revisions exhibit a double-`$C001` glitch.

## How it could be settled

Logic-analyzer captures on Sharp `MMC3A`, Sharp `MMC3B`/`C`, NEC `MMC3B`, and Acclaim `MC-ACC` boards running `mmc3_test_2` plus a custom probe sweeping `A12` low durations across `M2` phases and issuing consecutive `$C001` writes.

## Current implementation choice

Follow Mesen2 (`b9fa69dd`) and NESdev consensus: require `A12` to remain low for at least 3 `M2` cycles before recognizing a rising edge on `MMC3`, distinguish Sharp `MMC3B`/`C` (submapper 0) from Sharp `MMC3A`/NEC (submapper 4) via the explicit reload flag on zero reload, and clock `MC-ACC` (submapper 3) on the 1st of every 8 falling `A12` edges with `$C001` resetting the pulse counter.
