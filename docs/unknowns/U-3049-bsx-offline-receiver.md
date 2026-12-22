---
system: snes
component: "Satellaview receiver idle and time reply"
question: "What does a stock receiver drive with no RF signal, how does it handle an unserved channel, and does channel zero produce a time reply with the receiver offline?"
impact: medium
impact_note: "The station menus and guest polling code can observe status changes, packet framing and time availability."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3049 — Satellaview receiver idle and time reply

- System — snes
- Impact — medium
- Source keys and contract — [BS-X and Sufami Turbo specification](../../crates/top-core/src/snes/chips/bsx_st.rs), S-SNES-BSX-ST #918, M-SNES #651. Numbered references below use the specification's keys.

## Question

What does a stock receiver drive with no RF signal, how does it handle an unserved channel, and does channel zero produce a time reply with the receiver offline?

## Why it matters

The station menus and guest polling code can observe status changes, packet framing and time availability.

## What the references say

Mesen2 [2] supplies an empty-channel prefix indication and a 22-byte synthetic clock reply. ares, bsnes and MAME [3]–[5] use shorter time reads and different fixed registers. The system specification [11] resolves the board connection and leaves receiver protocol here. Hardware behavior without a signal remains unknown.

## How it could be settled

Trace both stream windows on a full-size board with a connected receiver, no tuner input and controlled power-on/reset sequences. Use a project-authored probe to record flags and reads at master-cycle offsets.

## Current implementation choice

Use the deterministic receiver baseline in note 7. The clock comes from an explicit seed and emulated cycles and the remaining channels stay unserved.
