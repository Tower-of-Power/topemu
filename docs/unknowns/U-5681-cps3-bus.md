---
system: arcade
component: "CPS-3 Board bus"
question: "Which port widths, WAIT cycles, mirrors, clock sources and reset signals are wired on each board revision?"
impact: high
impact_note: "Miscounting split accesses changes polling loops, DMA contention and watchdog recovery."
filed_from: "[CPS-3 research](../research/cps3/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5681 — CPS-3 Board bus

## Question

Which port widths, WAIT cycles, mirrors, clock sources and reset signals are wired on each board revision?

## Why it matters

Miscounting split accesses changes polling loops, DMA contention and watchdog recovery.

## What the references say

See the [CPS-3 source key](../research/cps3/README.md#references).
[D 258–265, 290–305, 340–348, 2123–2169, 2476] (single-source) identifies chips and logical ports. [H 83–96] (official for SH7604) leaves area widths and external waits to the board.

## How it could be settled

Trace chip selects, clock, reset, byte enables and WAIT on reads of each fitted device during diagnostics. Compare cold and warm starts, cache fills, empty sockets and concurrent DMA. Record strapping and BSC readback.

## Current implementation choice

No driver yet. Keep target waits configurable. Do not assign Sega timings, invented mirrors or a universal open-bus value.
