---
system: nes
component: "Frame counter timing"
question: "Is the PAL RP2A07 5-step wrap 41,565/41,566 or 41,571/41,572 CPU cycles, does NTSC `/IRQ` assert at cycle 29,828 or 29,829, and what gates the `$4017` lockout window?"
impact: medium
impact_note: "PAL 5-step drift and single-cycle frame-IRQ timing tests"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1134 — PAL RP2A07 5-step frame counter period, NTSC cycle-29828 `/IRQ` edge, and `$4017` tick lockout

- System — `nes`
- Impact — medium
- Source keys and contract — Ricoh 2A03 APU specification (`crates/top-apu/src/lib.rs`), S-NES-APU #504, M-NES epic #353

## Question

What is the silicon-verified 5-step frame counter wrap count on PAL `RP2A07` (`41,565`/`41,566` CPU cycles vs `41,571`/`41,572` CPU cycles), does the CPU `/IRQ` line assert on NTSC cycle `29,828` or only from cycle `29,829`, and what is the exact gate-level mechanism of the 2-CPU-cycle `$4017` coincident-tick suppression window?

## Why it matters

PAL music engines running in 5-step mode drift if the wrap period is off by 6 CPU cycles per step, and single-cycle frame-IRQ polling tests (`AccuracyCoin`, Blargg `apu_test/6-irq_flag_timing.nes`, `cpu_interrupts_v2`) probe exact `/IRQ` assertion and `$4017` write-coincidence boundaries.

## What the references say

Mesen2 (`b9fa69dd`: `Core/NES/APU/ApuFrameCounter.h:18-23, 98-159`) uses PAL 5-step cumulative CPU cycles `{8313, 16627, 24939, 33253, 41565, 41566}` (matching NESdev's PAL `20,782.5` APU cycle table), asserts CPU `IRQSource::FrameCounter` on all three cycles of the 4-step end window (steps 3, 4, 5: NTSC `29,828`, `29,829`, `29,830`), and suppresses double-clocking with a 2-CPU-cycle lockout counter (`_blockFrameCounterTick = 2`) whenever a regular frame-counter step or delayed 5-step `$4017` write clocks the units. ares (`f14ca405`: `ares/fc/apu/apu.hpp:208-211`, `framecounter.cpp:36-57`) uses PAL 5-step deltas `{8313, 8314, 8312, 8320, 8312, 1}` summing to `41,572` CPU cycles (6 cycles longer), sets `irqPending = 1` on step 3 (`29,828`) without asserting `cpu.apuLine` until step 4 (`29,829`), and implements no 2-cycle `$4017` double-clock lockout.

## How it could be settled

Run a cycle-counted 5-step length-counter timing probe on real PAL `RP2A07` hardware (or trace the `RP2A07` die LFSR comparators), and compare `RP2A03G` Visual 2A03 / hardware logic captures of the `/IRQ` pin at cycles `29,828..29,830` and `$4017` bit-7 writes landing within 1–2 cycles of a scheduled step.

## Current implementation choice

Follow Mesen2 as the M-NES reference contract: PAL 5-step cumulative thresholds `8,313 / 16,627 / 24,939 / 33,253 / 41,565 / 41,566` CPU cycles, CPU `/IRQ` assertion across steps 3..5 (`29,828..29,830` NTSC, `33,252..33,254` PAL) when `!inhibit`, internal bit-6 pulse on steps 3..4 clearing at step 5 when `inhibit == 1`, and the 2-CPU-cycle coincident-clock lockout on `$4017` writes.
