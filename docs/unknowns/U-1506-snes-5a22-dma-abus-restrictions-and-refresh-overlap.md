---
system: snes
component: "5A22 DMA bus"
question: "Which $4000–$437F A-bus ranges are blocked during DMA, do blocked reads return MDR or $00, does $2180->WRAM write $FF or $00, and how does refresh split a DMA byte?"
impact: medium
impact_note: "DMA restriction test fixtures and long transfers crossing refresh."
filed_from: "[65C816 CPU](../../crates/top-w65c816/src/lib.rs) and [5A22 board](../../crates/top-core/src/snes/board.rs) specifications (issue #778) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1506 — 5A22 DMA A-bus restriction readback (`$00` vs MDR), `$2180`→WRAM value (`$FF` vs `$00`), and refresh overlap

- System — `snes`
- Impact — medium
- Source keys and contract — 5A22 board specification (`crates/top-core/src/snes/board.rs`), S-SNES-CPU #778, M-SNES epic #651

## Question

(1) Which exact A-bus address ranges inside `$4000–$437F` are blocked during DMA/HDMA, and does a blocked A-bus read return external open bus (`MDR`) or `$00`? (2) On a B→A DMA from `$2180` (`WMDATA`) to S-WRAM, what exact byte value is written to S-WRAM (`$FF`, `$00`, or `MDR`)? (3) When WRAM refresh triggers mid-DMA/HDMA, does the 40-clock stall occur cleanly between 8-clock DMA byte cycles or mid-byte (between the 4-clock read and 4-clock write)?

## Why it matters

While commercial games avoid illegal DMA addresses and WRAM↔`$2180` transfers, test ROMs and edge-case hardware verification fixtures directly assert the written byte, open-bus residue, and exact DMA completion cycle across scanline midpoint `H ≈ 538`.

## What the references say

- **Blocked A-bus ranges & value:** Mesen2 (`20ba206cef5b`: `Core/SNES/SnesMemoryManager.cpp:259–271,318–331`) blocks `$2100–$21FF`, `$420B`, `$420C`, and `$4300–$437F` (allowing `$4016/$4017` and non-DMA `$42xx`) and returns `_openBus` on blocked reads. `ares` (`f14ca4059b78`: `ares/sfc/cpu/dma.cpp:54–65`) blocks all of `$2100–$21FF`, `$4000–$41FF`, `$4200–$421F`, and `$4300–$437F`, and returns `$00` (setting `r.mdr = 0x00`).
- **`$2180`→WRAM (B→A):** Both agree no `$2180` read occurs and `WMADD` does not increment, while a write to WRAM does occur. Mesen2 (`SnesDmaController.cpp:54–63`) writes `$FF` (`WriteDma(addressBusA, 0xFF, true)`), whereas `ares` (`dma.cpp:68,101`) writes `$00`. Both agree WRAM→`$2180` (A→B) suppresses the write without advancing `WMADD` while consuming 8 clocks/byte.
- **Refresh overlap:** Both Mesen2 (`SnesMemoryManager.cpp:198–209`) and `ares` (`timing.cpp:21–29`) trigger the 40-clock refresh stall directly inside the master-clock stepper, pausing an active DMA/HDMA transfer for 40 master clocks while preserving 8-clock alignment (`40 mod 8 == 0`), though this can fire at the 4-clock read/write midpoint.

## How it could be settled

A real-SNES test ROM running short 4-byte DMAs from `$2100`, `$4016`, `$4210`, `$4212`, `$4300`, and `$2180`→WRAM into sentinel-filled WRAM, plus a timed DMA straddling `H = 538` with H-counter latches before and after.

## Current implementation choice

Follow Mesen2 (`single-source (Mesen2)`): block `$2100–$21FF`, `$420B`, `$420C`, `$4300–$437F` returning `MDR` on blocked A-bus reads; write `$FF` on `$2180`→WRAM (without advancing `WMADD`); pause active DMA/HDMA for 40 clocks when `hClock` hits `dramRefreshPosition`.
