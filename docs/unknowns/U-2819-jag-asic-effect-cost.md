---
system: jaguar
component: "Bus timing"
question: "How long do internal Tom and Jerry register beats take after select?"
impact: medium
impact_note: "ASIC effect and CPU wait placement."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2819 — Jaguar internal I/O effect cost

- System — `jaguar`
- Impact — medium
- Source and contract — [Jaguar bus specification](../../crates/top-core/src/jag/bus.rs), notes 3, 6 and 8

## Question

How many system ticks do Tom and Jerry's internal register effects consume
after their select, including the first and second halves of host pairing?

## Current implementation choice

Use two system ticks for an ASIC beat after decode and keep the documented
CPU synchronization, termination sampling and release phases. I/O on the
cartridge expansion select uses the configured IOSPEED separately.

## How it could be settled

Measure ordinary reads and writes to each ASIC at different 68000/system
clock phases. Compare CPU wait length with the observable register effects
and follow the two halves of a paired Jaguar RISC host write.
