---
system: snes
component: "Super FX `SFR` `IL`/`IH` and `IRQ`"
question: "When does silicon assert `SFR` `IL`/`IH` during immediate fetches, and does `STOP` latch `SFR.IRQ` even when `CFGR.IRQ` masks external `/IRQ`?"
impact: low
impact_note: "S-CPU polling of `$3031` during runs or after masked `STOP`."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3022 — Super FX SFR IL/IH flags and masked STOP IRQ latch

- System — `snes`
- Impact — low
- Source keys and contract — S-SNES-GSU (issue #911), `crates/top-core/src/snes/chips/superfx.rs`, M-SNES epic #651

## Question

When does hardware assert and clear `SFR` bits 10–11 (`IL` and `IH`) during immediate operand fetches, and does `STOP` still latch `SFR.IRQ` (bit 15) internally when `CFGR.IRQ` (bit 7) masks the external cartridge `/IRQ` output?

## Why it matters

An S-CPU routine polling `$3031` while the GSU runs (or after `STOP` with `CFGR.IRQ = 1`) could observe `IL`/`IH` or bit 7 (`SFR.IRQ`) if hardware updates them differently from the emulator consensus.

## What the references say

Mesen2 (`GsuTypes.h:15–16`, `Gsu.Instructions.cpp:8–11`), ares (`registers.hpp:47–48`, `instructions.cpp:3–6`), bsnes v115, MAME 0.289 (`superfx.cpp:855–861`) and FXPAK v1.12.0 (`gsu.v:762,2014`) never set `IL` or `IH` during instruction execution, and only set `SFR.IRQ = 1` on `STOP` when `CFGR.IRQ == 0` (consensus across all five implementations). Fullsnes notes that `IL`/`IH` are probably driven internally during immediate operand fetches and states that `STOP` sets `SFR.IRQ = 1` even when `CFGR.IRQ = 1` (single-source hardware note without a published trace).

## How it could be settled

Run a GSU routine with `CFGR.IRQ = 1` that executes `STOP`, then read `$3031` from the S-CPU to observe bit 7; separately poll `$3031` while stalling an `IWT` immediate fetch with `RON = 0` to observe `IL`/`IH`.

## Current implementation choice

Follow emulator consensus: leave `IL`/`IH` clear (`0`) and set `SFR.IRQ = 1` on `STOP` only when `CFGR.IRQ == 0` (`crates/top-core/src/snes/chips/superfx.rs`, §2 and §7).
