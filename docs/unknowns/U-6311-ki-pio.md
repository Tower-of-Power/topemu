---
system: arcade
component: "Killer Instinct Seagate command and transfer timing"
question: "Which PIO commands, busy intervals, seek and inter-sector delays govern boot and streamed graphics on each drive?"
impact: high
filed_from: "[Killer Instinct hardware study](../research/killer-instinct/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6311 — Seagate command and transfer timing

## Question

Which PIO commands, busy intervals, seek and inter-sector delays govern boot and
streamed graphics on each drive?

## Why it matters

Fetch deadlines determine whether the CPU has time to prepare a new frame and handle
simultaneous interrupts.

## What the references say

K 29–30,121–127,392–413,707–708 (single-source) gives the data source and IRQ route.
H atastorage.cpp:23–28,363–385,422–432,575–585 (single-source) supplies generic
times, without a KI workload trace.

See the [source key](../research/killer-instinct/README.md#references).

## How it could be settled

Measure chip select, read/write strobes, status polling and INTRQ against vertical
sync for sequential, random and track-crossing commands. Compare startup, disk test
and scene transitions. Record counts and timings only.

## Current implementation choice

No driver yet. Schedule PIO phases deterministically. Keep the generic reference
timings labeled and replace them with measured drive profiles when available.
