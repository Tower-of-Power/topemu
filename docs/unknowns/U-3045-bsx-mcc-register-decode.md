---
system: snes
component: "BS-X MCC register decode and interrupt latches"
question: "Which offsets mirror each MCC register, what bits does a read drive, what commits pending writes, and what do $00, $01 and $0F do at reset and on access?"
impact: medium
impact_note: "Register probes, unusual mapper writes and ready interrupts can observe different results when the active map or bus latch changes."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3045 — BS-X MCC register decode and interrupt latches

- System — snes
- Impact — medium
- Source keys and contract — [BS-X and Sufami Turbo specification](../../crates/top-core/src/snes/chips/bsx_st.rs), S-SNES-BSX-ST #918, M-SNES #651. Numbered references below use the specification's keys.

## Question

Which offsets mirror each MCC register, what bits does a read drive, what commits pending writes, and what do $00, $01 and $0F do at reset and on access?

## Why it matters

Register probes, unusual mapper writes and ready interrupts can observe different results when the active map or bus latch changes.

## What the references say

Mesen2 [2] decodes $5000 only, preserves open-bus low bits and commits on any write to $0E:5000. ares and bsnes [3][4] decode $5xxx and commit with D7 set. The hardware accounts [6][7] disagree on the IRQ and $0F behavior and describe a broader address decode. The complete pin-level result is unknown.

## How it could be settled

On a named BSC-1A5B9P-01 board, preload the bus, sweep register aliases and D7, try opposite writes before commit, and correlate the captured map and /IRQ edges with flash ready transitions.

## Current implementation choice

Use the pinned Mesen2 comparison contract in note 2. Peripheral IRQ generation and any hidden map effects remain unverified.
