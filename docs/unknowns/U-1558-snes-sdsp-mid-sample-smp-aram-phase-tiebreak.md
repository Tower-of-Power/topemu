---
system: snes
component: "S-DSP ARAM bus"
question: "Within one 1.024 MHz step (3 ARAM slots), does the S-SMP access fall before, between, or after the two S-DSP accesses, and when does a $F3 write become visible?"
impact: medium
impact_note: "self-modifying BRR streaming and echo-buffer races."
filed_from: "[S-SMP (SPC700)](../../crates/top-spc700/src/lib.rs) and [S-DSP](../../crates/top-sdsp/src/lib.rs) specifications (issue #852) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1558 — Sub-step 3-slot ARAM bus ordering between S-SMP and S-DSP within one step

- System — `snes`
- Impact — medium
- Source keys and contract — S-DSP specification (`crates/top-sdsp/src/lib.rs` §1.4), S-SNES-APU #852, C-SNES-DSP #885

## Question

Within a single `1.024 / 1.02528 MHz` step (consisting of `3` slots on the `3.072 MHz` ARAM bus: `2` S-DSP slots and `1` S-SMP slot), does the S-SMP access occur before, between, or after the two S-DSP ARAM accesses of that step (`Vx:S2` 2-byte directory read, `Vx:S3b` header+data0 read, `Echo22`/`Echo23` 2-byte read, `Echo29`/`Echo30` 2-byte write), and on which sub-slot does an S-SMP write to `$00F3` (`DSPDATA`) become visible to the S-DSP step executing on the same cycle?

## Why it matters

Self-modifying BRR streaming, echo-buffer code overlap, and cycle-tight `$00F3` writes (such as `ENDX`/`OUTX`/`ENVX` override or toggling `FLG.5` between `T28` and `T29`) depend on whether S-DSP executes before or after S-SMP on the same `1.024 MHz` step.

## What the references say

Both Mesen2 (`20ba206c`: `Core/SNES/Spc.cpp:166,225,274`) and ares (`f14ca405`: `ares/sfc/smp/memory.cpp:25–34`, `timing.cpp:19–25`, `ares/sfc/dsp/dsp.cpp:186–189`) advance the S-DSP step **before** completing the S-SMP read or write of that bus cycle (`consensus` between reference emulators). Neither emulator splits a `1.024 MHz` step into three separate `3.072 MHz` ARAM sub-slots (`DSP0`, `DSP1`, `SMP`).

## How it could be settled

Logic-analyzer capture of the 64 KiB PSRAM address/data/`/OE`/`/WE` pins on a discrete `SHVC-SOUND` module while the S-SMP reads/writes the exact address touched by `Echo29`/`Echo30` or `V0:S3b` (`T25`) and writes `$00F3` on exact step boundaries.

## Current implementation choice

Follow the Mesen2/ares `consensus` interleaving order: on each `1.024 / 1.02528 MHz` bus cycle, execute the S-DSP step (`T0..T31`) before applying the S-SMP read or write of that cycle, so S-SMP writes to ARAM or `$00F3` take effect starting at the immediately following S-DSP step.
