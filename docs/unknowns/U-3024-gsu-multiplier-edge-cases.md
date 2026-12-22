---
system: snes
component: "Super FX multiplier edge cases"
question: "What does `FMULT`/`LMULT` write when `Dreg == R4`, and what product/corruption occurs when `CLSR = 1` (21.48 MHz) and `CFGR.MS0 = 1` are both set?"
impact: low
impact_note: "forbidden multiplier/clock combinations and test ROMs."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3024 — Super FX FMULT/LMULT with Dreg=R4 and CLSR=1 with MS0=1

- System — `snes`
- Impact — low
- Source keys and contract — S-SNES-GSU (issue #911), `crates/top-core/src/snes/chips/superfx.rs`, M-SNES epic #651

## Question

On real Super FX silicon, what does `FMULT` or `LMULT` write to `R4` when `Dreg == R4`, and what product/corruption occurs when `MULT`, `UMULT`, `FMULT` or `LMULT` executes with both `CLSR = 1` (21.48 MHz) and `CFGR.MS0 = 1` (fast multiply) enabled?

## Why it matters

Nintendo's documentation forbids `CLSR = 1` combined with `CFGR.MS0 = 1` and warns against `FMULT` with `Dreg = R4`, so test ROMs or buggy homebrew exercising those illegal combinations can diverge between emulators and hardware.

## What the references say

Mesen2 (`Gsu.Instructions.cpp:301–318`), ares (`gsu.cpp:4–6`, `instructions.cpp:296–307`), bsnes v115 and MAME 0.289 (`superfx.cpp:1218–1233`) all compute the exact signed product even when `CLSR = 1` and `MS0 = 1`, and for `Dreg == R4` write the high 16 bits to `R4` for both `FMULT` and `LMULT` (in `LMULT`, overwriting the low word just written to `R4`). MAME additionally clears `CFGR.MS0` whenever `CLSR = 1` (`superfx.cpp:62–65`). Fullsnes reports that on hardware `FMULT` with `Dreg = R4` leaves `R4` unchanged while `LMULT` with `Dreg = R4` writes the MSB and discards the LSB, and ares notes that 21 MHz + `MS0 = 1` products may be invalid on silicon and remain unanalyzed.

## How it could be settled

Run a GSU probe on GSU-1 and GSU-2 cartridges executing `TO R4` + `FMULT` / `LMULT` and sweeping multiplier operands across `CLSR = 1, MS0 = 1`, logging all outputs and flags.

## Current implementation choice

Follow Mesen2/ares/bsnes consensus: compute the exact product in all speed modes and write `R4` (low word in `LMULT`) followed by `Dreg` (high word) (`crates/top-core/src/snes/chips/superfx.rs`, §3 and §4).
