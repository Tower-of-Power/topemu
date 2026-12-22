---
system: nes
component: "DMC `$4011` / test regs"
question: "What happens on silicon when a `$4011` write collides with a DMC output tick, and how do pin-30 test registers `$4018–$401A` behave across revisions?"
impact: low
impact_note: "direct-PCM `$4011` drivers and pin-30 diagnostic mode"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1133 — DMC `$4011` direct-load write collision and pin-30 test registers `$4018–$401A`

- System — `nes`
- Impact — low
- Source keys and contract — Ricoh 2A03 APU specification (`crates/top-apu/src/lib.rs`), S-NES-APU #504, M-NES epic #353

## Question

What is the exact silicon outcome when a CPU write to `$4011` coincides with a DMC output-unit delta clock (whether bit 0 vs bits 6..1 behave differently, and on which exact clock half-cycle the write is dropped or overwritten), and what exact values and side effects occur on pin-30 test registers `$4018–$401A` across `RP2A03G`, `RP2A03H`, and `RP2A07`?

## Why it matters

Software PCM drivers that stream 7-bit audio through `$4011` while DMC playback is active can experience occasional dropped samples on real hardware, and hardware-test / debugger profiles may enable pin-30 test mode (`$4018–$401A` channel DAC readback).

## What the references say

Blargg's APU notes and NESdev wiki report that a `$4011` write colliding with an active DMC output-unit update can fail to apply or be overwritten by the internal `+2`/`-2` counter update, recommending double writes or careful timing when DMC is active. Neither Mesen2 (`b9fa69dd`: `Core/NES/APU/DeltaModulationChannel.cpp:198-218`) nor ares (`f14ca405`: `ares/fc/apu/apu.cpp:235-237`) models this collision; both apply `$4011` directly to the 7-bit DAC latch. For `$4018–$401A`, Mesen2 (`Core/NES/APU/NesApu.cpp:91-110`) gates readback behind `EnableCpuTestMode` (returning `pulse1 | (pulse2 << 4)` at `$4018`, `triangle | (noise << 4)` at `$4019`, and `dmc` at `$401A`, and open bus otherwise), whereas ares leaves `$4018–$401A` unmapped to cartridge space (`ares/fc/cpu/memory.cpp:14-15`). Early revisionless `RP2A03` lacks functional pin-30 test registers.

## How it could be settled

Visual 2A03 netlist simulation of the `$4011` write strobe racing the DMC 6-bit up/down counter clock, confirmed by bench oscilloscope captures on `RP2A03G`, `RP2A03H`, and `RP2A07` (including pin-30 pulled high for `$4018–$401A` readback and write tests).

## Current implementation choice

Follow Mesen2/ares consensus for normal execution: `$4011` writes immediately latch bits `6..0` into the 7-bit DMC DAC without modeling the uncharacterized collision window, and `$4018–$401A` return external open bus on stock consoles (with optional pin-30 test-mode readback matching Mesen2 only when a diagnostic test-mode profile is explicitly enabled).
