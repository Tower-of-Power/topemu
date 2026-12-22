---
system: snes
component: "Cx4 cache locks and DMA interlocks"
question: "How do forced fills and DMA respond to page locks, invalid targets and register writes during activity?"
impact: medium
impact_note: "affects page reuse, halt and partial transfer behavior."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3032 — Cx4 cache locks and DMA interlocks

- System — `snes`
- Impact — medium
- Source keys and contract — [Cx4 specification](../../crates/top-core/src/snes/chips/cx4.rs), behaviour 5 and 6, S-SNES-CX4 #913, M-SNES epic #651

## Question

Do explicit preloads override locks on hardware, and what happens when the host reconfigures cache or DMA registers before an operation completes?

## Why it matters

A particular program can reuse a locked page, replace it, halt, or fetch a different instruction depending on tag updates and lock timing. Invalid or interrupted DMA can also leave a partially changed buffer.

## What the references say

Mesen2 forces halted preloads into the selected page and updates its tag after the fill. It clears DMA activity on an invalid endpoint, same-kind transfer or ROM destination (`Cx4.cpp:132–249,361–396,413–416`). ares and bsnes v115 use ordinary tag lookup for preloads and leave DMA enable on the ROM/ROM and save-RAM/save-RAM fault paths (`hg51b.cpp:73–111` in ares and `hg51b.cpp:72–110` in bsnes). The published models do not settle the hardware's handling of mid-fill reconfiguration.

## How it could be settled

Use a bench probe with unique signatures per page. Force preload with both locks set, wrap at $FF, and vary register writes during the fill. For DMA, place distinguishable markers on both sides of a mapped boundary and poll status around the fault and recovery.

## Current implementation choice

Use the Mesen2 preload, replacement, wrap and DMA fault behavior in notes 5 and 6. Keep partial progress observable and use $7F53 for fault recovery.
