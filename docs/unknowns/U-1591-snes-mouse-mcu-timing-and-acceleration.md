---
system: snes
component: "SNES Mouse"
question: "What is the minimum `SNS-016` Mouse inter-byte MCU settling delay, and do all retail revisions share the Sensitivity 1/2 LUTs and zero-motion sign retention?"
impact: medium
impact_note: "fast manual mouse polling and *Mario Paint* cursor acceleration feel."
filed_from: "[SNES system specification](../../crates/top-core/src/snes/sys.rs) (S-SNES-SYS #865) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1591 — SNES Mouse MCU settling delay, zero-motion sign retention, and acceleration LUTs

- System — `snes`
- Impact — medium
- Source keys and contract — [SNES system specification](../../crates/top-core/src/snes/sys.rs), S-SNES-SYS #865, M-SNES epic #651, P-SNES-PERIF #941

## Question

What is the exact minimum clock-to-clock and inter-byte settling delay required by the `SNS-016` / `SHVC-016` Mouse microcontroller (especially between bits 15 and 16 during fast manual polling), do all official Nintendo Mouse revisions preserve the last non-zero direction sign bit when `dx == 0` or `dy == 0`, and do all official revisions share the exact Sensitivity 1/2 acceleration lookup tables?

## Why it matters

Fast manual polling routines that omit the ~14 µs delay between the first 16 bits and the displacement bytes can read corrupted motion on real `SNS-016` hardware. Sensitivity curve accuracy directly affects cursor feel in *Mario Paint* and other mouse titles.

## What the references say

- SNESdev hardware measurements on an authentic Nintendo `SNS-016` Mouse document non-linear lookup tables for sensitivities 1 (`[0, 1, 2, 3, 8, 10, 12, 21]`) and 2 (`[0, 1, 4, 9, 12, 20, 24, 28]`), hard-clamped at 21 and 28, plus retention of the previous direction sign bit on zero displacement (`hw-measured`, adopted by Mesen2 `Core/SNES/Input/SnesMouse.h:15,90-105`, pin `20ba206`).
- ares (`ares/sfc/controller/mouse/mouse.cpp:73-85`, pin `f14ca40`) and bsnes v115 apply linear multipliers (`1.0×`, `1.5×`, `2.0×`) clamped to 127 and clear direction sign bits to `0` on zero movement (`consensus` between ares and bsnes v115, diverging from hardware measurements).
- Neither Mesen2 nor ares models the internal mouse MCU settling delay (~14 µs) between bytes 2 and 3.

## How it could be settled

Measure multiple official `SHVC-016` and `SNS-016` units with a logic analyser and a ca65 variable-delay polling ROM to verify MCU overrun thresholds, zero-delta sign retention, and sensitivity LUT consistency across manufacturing runs.

## Current implementation choice

Follow Mesen2 and the `SNS-016` hardware measurements: use the non-linear Sensitivity 1/2 LUTs and retain the last non-zero X/Y direction sign bit on zero movement, without simulating MCU clock-overrun corruption until measured.
