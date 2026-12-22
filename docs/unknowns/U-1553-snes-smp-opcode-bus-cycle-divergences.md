---
system: snes
component: "SPC700 bus cycles"
question: "On silicon, are BRK/DAA/DAS cycle 2 idle or dummy PC reads, does [d]+Y read idle before or after pointer fetch, and do S-SMP timers tick during STOP vs SLEEP?"
impact: medium
impact_note: "SingleStepTests spc700 corpus and Mesen2 differential alignment."
filed_from: "[S-SMP (SPC700)](../../crates/top-spc700/src/lib.rs) and [S-DSP](../../crates/top-sdsp/src/lib.rs) specifications (issue #852) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1553 — SPC700 opcode bus-cycle divergences (BRK, DAA/DAS, [d]+Y, SLEEP/STOP)

- System — `snes`
- Impact — medium
- Source keys and contract — S-SMP specification (`crates/top-spc700/src/lib.rs` §1.2, §1.3, §7), S-SNES-APU #852, C-SNES-SMP #873

## Question

On real Sony `CXP1100Q-1` / `S-APU` silicon: (1) is cycle 2 of `BRK` (`$0F`), `DAA` (`$DF`), and `DAS` (`$BE`) an internal `Idle` cycle or a dummy bus read of `PC` (observable via `$FD–$FF` clear or `TEST` external vs internal wait states)? (2) In `[d]+Y` read instructions (`$17/$37/$57/$77/$97/$B7/$F7`), does the `Idle` cycle occur before or after reading the 16-bit direct-page pointer? (3) Do S-SMP timers continue ticking during `STOP` (`$FF`) as well as `SLEEP` (`$EF`)?

## Why it matters

Issue #873 validates `top-spc700` against `SingleStepTests/spc700` bus-cycle vectors (generated from `jsmoo`), while Mesen2 (`20ba206c`) is the SNES reference emulator. Additionally, halting S-DSP during `SLEEP`/`STOP` would break audio playback on any driver or test that executes `SLEEP`/`STOP` while voices are playing.

## What the references say

Mesen2 (`20ba206c`: `Core/SNES/Spc.Instructions.cpp:544–558,1194,1212,2084,2182–2197`) emits `Idle()` on cycle 2 of `BRK`/`DAA`/`DAS`, places `Idle()` after the direct-page pointer read in `[d]+Y` reads (with a zero-cycle `case 3` gap in its switch), and exits `Spc::Run()` early on `SLEEP`/`STOP` (which freezes both timers and S-DSP). ares (`f14ca405`: `ares/component/processor/spc700/instructions.cpp:146,200,214,458–465,542–548,579–585`) emits `read(PC)` on cycle 2 of `BRK`/`DAA`/`DAS`, places `idle()` before the pointer read in `[d]+Y` reads (and after it in `MOV [d]+Y, A`), and loops `read(PC); idle();` during `SLEEP`/`STOP` (keeping timers and S-DSP running). On physical SNES hardware, the S-DSP is clocked independently by the `24.576 MHz` resonator and never stops on SPC700 `SLEEP`/`STOP`.

## How it could be settled

Inspect the pinned `SingleStepTests/spc700` corpus (#698) and run a real-hardware S-SMP test program that executes `BRK`/`DAA`/`DAS` with `PC` pointing at `$00FD` (`T0OUT`), tests `[d]+Y` with `d = $FC` (adjacent to `$FD`) under asymmetric `TEST` internal/external wait states, and measures whether `SLEEP` vs `STOP` freezes S-SMP internal clocks while S-DSP continues outputting sound.

## Current implementation choice

Keep S-DSP running continuously during `SLEEP`/`STOP` (hardware reality, matching ares). For `BRK`/`DAA`/`DAS` and `[d]+Y` bus traces, match the pinned `SingleStepTests/spc700` corpus in #873 and record any deliberate delta against Mesen2 as an explicit per-corpus note until silicon measurements settle the exact bus cycles.
