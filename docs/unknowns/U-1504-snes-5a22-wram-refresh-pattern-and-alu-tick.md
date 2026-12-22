---
system: snes
component: "5A22 WRAM refresh"
question: "Does the 40-clock WRAM refresh stall expose 5-3 sub-bursts or fixed H=530 on Rev 1, and does the mul/div ALU tick during refresh?"
impact: medium
impact_note: "hardware math crossing scanline midpoint and coprocessor refresh observation."
filed_from: "[65C816 CPU](../../crates/top-w65c816/src/lib.rs) and [5A22 board](../../crates/top-core/src/snes/board.rs) specifications (issue #778) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1504 — 5A22 WRAM refresh 5-3 burst pattern, rev 1 vs rev 2 position, and ALU ticking during refresh

- System — `snes`
- Impact — medium
- Source keys and contract — 5A22 board specification (`crates/top-core/src/snes/board.rs`), S-SNES-CPU #778, M-SNES epic #651

## Question

(1) Does the 5A22's 40-master-clock WRAM DRAM refresh stall (`5` bursts of `5`-high/`3`-low clocks on logic analyzer) ever need sub-40-clock visibility for cartridge coprocessors or open-bus sampling? (2) Does CPU Rev 1 (`5A22-01`) always trigger refresh at fixed `hClock = 530`, or does it have a phase offset like Rev 2 (`538 - (masterClock & 7)`)? (3) Does the 5A22 hardware multiply/divide ALU tick 5 times during WRAM refresh or pause with the CPU?

## Why it matters

Code executing hardware multiply/divide (`$4203`/`$4206`) across scanline midpoint `H ≈ 538` sees either completed results 5 cycles earlier (if ALU ticks during refresh) or unchanged cycle latency (if ALU pauses during refresh). Coprocessors observing the refresh pin can also see sub-40-clock timing.

## What the references say

Mesen2 (`20ba206cef5b`: `Core/SNES/SnesMemoryManager.cpp:83,167–174,198–209,218`, `AluMulDiv.cpp:17–56`) models Rev 2 only: a contiguous `40`-master-clock stall at `hClock = 538 - (_masterClock & 0x07)`, and clocks the multiply/divide ALU strictly on `_cpu->GetCycleCount()` (so refresh does NOT advance the ALU). `ares` (`f14ca4059b78`: `ares/sfc/cpu/cpu.cpp:108`, `timing.cpp:21–29,63`) models Rev 1 at fixed `530` and Rev 2 at `530 + 8 - dmaCounter()`, splits refresh into five `6`-clock active + `2`-clock inactive intervals (commenting that logic analyzer captures show `5-3`), and invokes `aluEdge()` **5 times** during the refresh stall!

## How it could be settled

A real-SNES test ROM (run on Rev 1 and Rev 2 boards) that writes `WRMPYB` (`$4203`) or `WRDIVB` (`$4206`) immediately before `H = 530..538` and reads `$4214–$4217` on the very next CPU cycle after refresh completes to observe whether 0 or 5 ALU shifts occurred during the 40-clock stall.

## Current implementation choice

Follow Mesen2 (`single-source (Mesen2)`) as the provisional contract: contiguous 40-master-clock stall at `hClock = 538 - (masterClock & 7)` on Rev 2 (`530` on Rev 1 board rows), with the multiply/divide ALU paused during refresh (and DMA).
