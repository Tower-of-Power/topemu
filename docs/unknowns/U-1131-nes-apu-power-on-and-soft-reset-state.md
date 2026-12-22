---
system: nes
component: "APU power-on / reset"
question: "What are the exact power-on and soft-reset states of triangle step, triangle length survival, DMC `$4012`/`$4013` latches, sweep divider init, and reset-to-start delay?"
impact: medium
impact_note: "affects `apu_reset` / `AccuracyCoin` and initial DC pedestal"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1131 — APU power-on and soft-reset state (triangle phase, soft-reset length survival, sweep divider, and reset delay)

- System — `nes`
- Impact — medium
- Source keys and contract — Ricoh 2A03 APU specification (`crates/top-apu/src/lib.rs`), S-NES-APU #504, M-NES epic #353

## Question

What are the exact cold power-on and warm-reset states of the triangle 32-step sequencer (`step 0 = 15` vs `step 16 = 0`), triangle length counter on soft reset (cleared with `$4015` vs preserved), DMC `$4012`/`$4013` latches and timer phase, pulse sweep divider initial value (`0` vs `1`), and exact CPU-cycle delay (`9..12` cycles) between reset release and frame-counter start across `RP2A03G`, `RP2A03H`, and `RP2A07`?

## Why it matters

Test suites (`apu_reset`, `dmc_tests`, `AccuracyCoin`) and reset-sensitive homebrew observe `$4015` readback, first-frame IRQ alignment, and initial DC pedestal immediately after power-on or soft reset.

## What the references say

Mesen2 (`b9fa69dd`: `Core/NES/APU/TriangleChannel.h:50-59`, `ApuLengthCounter.h:45-64`, `SquareChannel.h:106-123`, `DeltaModulationChannel.cpp:15-48`, `ApuFrameCounter.h:47-66`, `NesCpu.cpp:173-178`) initializes triangle `sequence_position = 0` (with initial cached output `0` until first tick to `14`), preserves triangle's length counter and halt flag on soft reset while clearing pulse/noise length counters, leaves pulse sweep divider at `0` (so an un-reloaded divider wraps to `255` on first decrement), preserves DMC `$4012`/`$4013` across soft reset while loading `$C000`/`1` at cold power-on, initializes DMC timer to index 0 (`428` NTSC / `398` PAL), and models the reset delay via 8 CPU reset cycles plus a 3-cycle frame-counter write delay (11 cycles). ares (`f14ca405`: `ares/fc/apu/triangle.cpp:24-32`, `length.cpp:18-29`, `apu.hpp:80`, `dmc.cpp:47-61`) initializes triangle `stepCounter = 16` (output `0`), also preserves triangle length counter on soft reset, initializes sweep `counter = 1`, and zeroes DMC `addressLatch`/`lengthLatch` on both cold and warm reset. Visual 2A03 silicon analysis and NESdev reset notes report that `RESET` clears `$4015` (which disables all four length counters including triangle), leaves register latches (`$4000–$4013`, `$4017` mode) intact, and powers up the triangle 5-bit step counter at `0` (outputting `15`).

## How it could be settled

Cold-boot and warm-reset hardware captures on `RP2A03G`, `RP2A03H`, and `RP2A07` probing `$4015` immediately after reset (with triangle length loaded beforehand), oscilloscope capture of the triangle DAC pin at power-on and after `RESET`, and cycle-counted frame-IRQ probes on first boot.

## Current implementation choice

Follow Mesen2 as the M-NES reference contract: cold power-on sets `$4012 -> $C000`, `$4013 -> 1`, triangle sequencer index `0`, noise LFSR `1`, DMC timer to rate index `0`, and `$4017` mode `0` with an 11-cycle reset-to-start cadence (8 CPU reset cycles + 3-cycle frame-counter delay); soft reset preserves `$4017` mode bit, DMC `$4012`/`$4013` latches, and triangle length counter/halt state while clearing `$4015` enables, frame IRQ flag, and pulse/noise length counters.
