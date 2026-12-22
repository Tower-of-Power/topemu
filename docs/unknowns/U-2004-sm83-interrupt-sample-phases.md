---
system: gb
component: "Interrupt dispatch"
question: "At which T-cycle is IE & IF sampled for the boundary decision, when are IE and IF re-read during the two push cycles, at which instant is the winning IF bit cleared,..."
impact: high
impact_note: "Timer, STAT and VBlank handlers that race the dispatch (single-cycle accuracy tests, `intr_timing`,..."
filed_from: "[SM83 CPU spec](../../crates/top-sm83/src/lib.rs) (issue #753) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2004 — Interrupt sampling and dispatch phases

- System — `gb`
- Impact — high
- Source keys and contract — SM83 CPU specification (`crates/top-sm83/src/lib.rs`), R-SM83 #753, M-GB epic #742

## Question

At which T-cycle is IE & IF sampled for the boundary decision, when are IE and IF re-read during the two push cycles, at which instant is the winning IF bit cleared, and what happens to a request that arrives during the five dispatch cycles?

## Why it matters

Timer, STAT and VBlank handlers that race the dispatch (single-cycle accuracy tests, `intr_timing`, `ie_push`) and any game that writes IE or IF from its handler entry depend on these edges.

## What the references say

SameBoy samples at the end of the previous M-cycle, re-reads IE after the high push and IF after the low push (or the value before the write when the low push targets IF), and clears the winning bit two T-cycles into the last push cycle (`Core/sm83_cpu.c:1621–1700`). ares latches half-way through each M-cycle and reads both after the high push (`ares/gb/cpu/memory.cpp:1–40`, `cpu.cpp:72–92`). Mesen2 samples after each cycle and reads both after the high push (`Core/Gameboy/GbCpu.cpp:52–105,140–166`). Mooneye `intr_timing` and `ie_push` claim hardware passes (headers, not run logs).

## How it could be settled

Mooneye and custom test ROMs that sweep a request across each T-cycle of the last instruction cycle and of the push cycles, on DMG and CGB hardware, with IF read back by the handler.

## Current implementation choice

SameBoy's phases as written in the SM83 spec §6.
