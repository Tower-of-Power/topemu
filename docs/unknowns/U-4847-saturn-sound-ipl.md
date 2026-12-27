---
system: saturn
component: "68EC000 interrupt and reset pins"
question: "On which clocks does the Saturn sound processor qualify an interrupt, including across reset?"
impact: medium
impact_note: "short requests, STOP wake-up and level-seven retriggers"
filed_from: "[Saturn sound bus](../../crates/top-machine-saturn/src/sound.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4847 — Interrupt sampling on the Saturn sound processor

## Question

Does the MC68EC000 accept the same two successive samples as the shared
68000 model? What phase samples the pins? Does a request held through
SNDON count as a new level-seven edge? What if SNDOFF overlaps the CPU's
own RESET pulse?

## Why it matters

A driver may briefly mask a source or change its priority while the CPU
is stopped, busy with a transfer or being restarted. A different sampling
edge can change which handler runs first or add a second entry.

## What the references say

- Sega's SCSP manual ST-077-R2 pp. 95–100 (official) gives the interrupt
  connections, levels and clearing rules. The SMPC manual ST-169-R1
  pp. 25–26 (official) gives the sound reset commands. Neither specifies
  how the CPU samples IPL during those transitions.
- [ADR-0002 §6](../adr/0002-timebase-and-scheduling.md) and
  [the shared CPU specification](../../crates/top-m68000/src/lib.rs#L189)
  give the two-sample rule (consensus for the 68000). The phase is
  [U-0126](U-0126-m68k-ipl-sample-edge.md) even on the Mega Drive.
  Its application to the EC part is unverified.
- Mednafen at `f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc`,
  `src/ss/sound.cpp:64–68,581–587` and `src/ss/smpc.cpp:452–468`
  (single-source) passes the selected level to the CPU and restarts it
  after RESET. This gives no measurement of overlapping reset inputs.

## How it could be settled

Sweep SCIEB writes past a stopped CPU, recording the clock, IPL, reset,
acknowledge and first vector read on a named board. Repeat with level
seven held across SNDON and with SNDOFF during a RESET loop.

## Current implementation choice

Use the shared equal-sample filter on the sound clock with phase zero.
Sample the old value on coincident edges. Keep the receiver clocked in
reset, take its edge count on release and let an asserted SMPC reset
hold the CPU through the end of its own pulse.
