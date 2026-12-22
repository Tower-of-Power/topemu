---
system: snes
component: "S-SMP timers"
question: "Do T0OUT–T2OUT ($FD–$FF) power on as $0F across all revisions, and how does silicon arbitrate a read-clear landing on the exact bus cycle of a Stage-2 match?"
impact: low
impact_note: "cold-boot probes and edge-timed timer polling loops."
filed_from: "[S-SMP (SPC700)](../../crates/top-spc700/src/lib.rs) and [S-DSP](../../crates/top-sdsp/src/lib.rs) specifications (issue #852) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1554 — S-SMP timer cold power-on value and exact-edge $FD–$FF read-clear

- System — `snes`
- Impact — low
- Source keys and contract — S-SMP specification (`crates/top-spc700/src/lib.rs` §3), S-SNES-APU #852

## Question

Do S-SMP Stage-3 timer counters `T0OUT`/`T1OUT`/`T2OUT` (`$00FD–$00FF`) consistently power on as `$0F` across all `CXP1100Q-1` and monolithic `S-APU` revisions (and clear to `$00` on soft reset), and when an S-SMP read of `$FD–$FF` lands on the exact bus cycle of a Stage-2 target match, does silicon return `old + 1` and clear to `0`, return `old` and leave `1`, or lose the tick?

## Why it matters

Hardware timer verification suites probe `$FD–$FF` immediately after boot and at exact 16-cycle (`T2`) / 128-cycle (`T0`/`T1`) boundaries; an off-by-one arbitration between Stage-3 increment and read-clear would drop or shift ticks in cycle-tight sound drivers.

## What the references say

Mesen2 (`20ba206c`: `Core/SNES/SpcTimer.h:10,36–39`, `Core/SNES/Spc.cpp:225–257`) initializes `_output = 0x0F` on cold power-on and `0x00` on soft reset (citing Anomie/blargg hardware notes), and steps timers inside `IncCycleCount` **before** `GetOutput()` reads and clears `_output`. ares (`f14ca405`: `ares/sfc/smp/smp.cpp:42–44`, `memory.cpp:25–28`, `io.cpp:62–76`) initializes `stage3 = 0` on both power-on and reset, and also steps timers inside `wait()` **before** `readIO()` samples and clears `stage3` (`consensus` on edge ordering, divergence on cold power-on `$0F` vs `$00`).

## How it could be settled

Run a cold-boot and reset-button probe ROM on discrete `SHVC-SOUND` and integrated `1CHIP` / `SNS-101` consoles reading `$FD–$FF` before enabling timers, plus a phase-swept `T2TARGET = 1` read-clear loop aligned to the Stage-1 edge.

## Current implementation choice

Adopt Mesen2's cold power-on `$0F` / soft-reset `$00` rule (`single-source (Mesen2)`) and the Mesen2/ares consensus exact-edge ordering (advance timers for the bus cycle before sampling and clearing `$FD–$FF`, returning `old + 1 mod 16` and leaving `0`).
