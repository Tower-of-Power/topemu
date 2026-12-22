---
system: snes
component: "S-SMP I/O ports"
question: "What is the exact silicon latching window and bus arbitration when an S-CPU port write ($2140–$2143) or $F1 clear lands on the same edge as an S-SMP read ($F4–$F7)?"
impact: high
impact_note: "gates tight boot handshakes (Kishin Douji Zenki, Kawasaki Superbike)."
filed_from: "[S-SMP (SPC700)](../../crates/top-spc700/src/lib.rs) and [S-DSP](../../crates/top-sdsp/src/lib.rs) specifications (issue #852) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1551 — S-CPU ($2140–$2143) to S-SMP ($00F4–$00F7) same-edge race and latch window

- System — `snes`
- Impact — high
- Source keys and contract — S-SMP specification (`crates/top-spc700/src/lib.rs` §4), S-SNES-APU #852, M-SNES epic #651

## Question

What is the exact silicon latching window and bus arbitration when an S-CPU write to `$2140–$2143` (or an S-SMP write to `$00F1` bits 4/5 clearing ports) lands on the exact same `2.048 MHz` input-clock edge as an S-SMP read of `$00F4–$00F7`, or when an S-SMP write to `$00F4–$00F7` coincides with an S-CPU read of `$2140–$2143`?

## Why it matters

Tightly timed commercial boot loaders (notably *Kishin Douji Zenki* and *Kawasaki Superbike Challenge*) and high-speed APU streaming drivers depend on whether an S-CPU port write becomes visible to the S-SMP on the current cycle or the following cycle, and hardware test ROMs can observe transient bitwise-OR glitches on unguarded same-edge reads.

## What the references say

Mesen2 (`20ba206c`: `Core/SNES/Spc.cpp:349–373`, `Core/SNES/Spc.Instructions.cpp:34–42`, `single-source (Mesen2)`) catches up the S-SMP on every S-CPU read/write and applies a half-cycle latch window on S-CPU writes: writes landing in the first half of the current `2`-clock S-SMP cycle (`<= 1` input clock) update `CpuRegs` immediately, while writes landing in the second half defer visibility until the end of that S-SMP cycle via a pending latch (satisfying both *Kishin Douji Zenki* and *Kawasaki Superbike Challenge* at `32,040 Hz`). ares (`f14ca405`: `ares/sfc/smp/memory.cpp:16–24`, `io.cpp:38–52`) instead splits S-SMP reads of `$00F4–$00F7` into two half-waits, synchronizing the S-CPU at the midpoint of the read cycle. Fullsnes and SNESdev (`hw-measured` / community notes) report that on physical asynchronous hardware, overlapping read and write strobes can return the logical OR of old and new bits.

## How it could be settled

Logic-analyzer capture of B-Bus `/PAWR`, `/PARD`, `PA0–PA7`, and S-SMP `CPUK` / port strobes across phase-swept writes on `SHVC-SOUND` and `1CHIP`/`S-APU` consoles, plus verification against *Kishin Douji Zenki* and *Kawasaki Superbike Challenge* traces.

## Current implementation choice

Follow pinned Mesen2's half-cycle latching contract (`single-source (Mesen2)`) with conservative S-CPU↔APU synchronization on every port read, write, DMA/HDMA port access, `$00F1` latch clear, and reset; do not inject non-deterministic OR-glitch noise.
