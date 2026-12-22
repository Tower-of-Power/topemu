---
system: snes
component: "65C816 WAI/STP"
question: "What are the exact WAI/STP entry and wake cycle counts on 5A22, and do XBA or STP convert cycle 2 to a dummy read on pending IRQ?"
impact: low
impact_note: "raster-synced WAI loops and XBA across IRQ edges."
filed_from: "[65C816 CPU](../../crates/top-w65c816/src/lib.rs) and [5A22 board](../../crates/top-core/src/snes/board.rs) specifications (issue #778) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1503 — 65C816 `WAI`/`STP` exact cycle counts and `XBA`/`STP` `idleIRQ` conversion

- System — `snes`
- Impact — low
- Source keys and contract — 65C816 CPU specification (`crates/top-w65c816/src/lib.rs`), S-SNES-CPU #778, M-SNES epic #651

## Question

(1) What is the exact cycle-by-cycle wake sequence of `WAI` (`$CB`) when woken by `NMI`, unmasked `IRQ`, or masked `IRQ` (`I = 1`) on 5A22 silicon, and how many internal cycles precede dormancy on `WAI` and `STP` (`$DB`)? (2) Does `XBA` (`$EB`) or `STP` (`$DB`) convert its second cycle from an internal cycle (`6` clocks) into a dummy program read at `K:PC` when an interrupt is pending, like the 31 two-cycle implied instructions?

## Why it matters

Raster-synced SNES code frequently executes `WAI` right before an H-IRQ or VBlank NMI to eliminate instruction-length jitter; a 1-cycle discrepancy shifts raster split positions by 6 master clocks (1.5 dots). `idleIRQ` conversion affects cycle timing when an interrupt fires during `XBA`.

## What the references say

The WDC W65C816S datasheet specifies 3 cycles for `WAI` (fetch + 2 internal cycles) and 3 cycles for `STP` (fetch + 2 internal cycles before clock stop), and notes `WAI` resumes with 1-cycle latency on interrupt assertion (even when `I = 1`). Mesen2 (`20ba206cef5b`: `Core/SNES/SnesCpu.cpp:69–89`, `SnesCpu.Shared.h:208,227,242`, `SnesCpu.Instructions.h:1174–1188`) executes `WAI` with `F` followed by repeated `Idle()` ticks in `ProcessHaltedState()` (exiting after one trailing `Idle()` once `_waiOver` is set), and routes both `XBA` and `STP` through `AddrMode_Imp()` (`IdleOrRead()`), while `STP` advances `_memoryManager->IncMasterClock4()` per halted step. `ares` (`f14ca4059b78`: `wdc65816/memory.cpp:1–16`, `instructions-other.cpp:20–24,69–83`) excludes both `XBA` and `STP` from `idleIRQ()`, uses `F, I, I` for `XBA`, loops `idle()` while `r.wai` followed by one final `idle()` on wake, and loops `idle()` on `STP`.

## How it could be settled

Check `SingleStepTests/65816` `eb.e.json`/`eb.n.json` (`XBA`) and `cb`/`db` handling, and run a real-SNES H-counter latch test (`$2137`) immediately after `WAI` woken by H-IRQ with `I = 0` and `I = 1` and after `XBA` across an H-IRQ boundary.

## Current implementation choice

Follow `SingleStepTests/65816` / WDC / `ares` for `XBA` (plain `F, I, I`, no `idleIRQ`) and `WAI`/`STP` (`3` entry cycles; `WAI` wakes on `NMI`/`IRQ` even with `I = 1`, `STP` wakes only on `RES`), with `top-vectors` exceptions documented if `cb`/`db` vectors are omitted or non-standard in the pinned corpus.
