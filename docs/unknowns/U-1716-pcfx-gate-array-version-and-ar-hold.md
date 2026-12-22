---
system: pcfx
component: gate array
question: "What do the gate-array version register and the AR hold latches return?"
impact: low
filed_from: "[PC-FX board specification](../../crates/top-core/src/pcfx/board.rs) (S-FX-SYS #649) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1716 — What do the gate-array version register and the AR hold latches return

- System — `pcfx`
- Impact — low
- Source keys and contract — [PC-FX board specification](../../crates/top-core/src/pcfx/board.rs), S-FX-SYS #649, M-PCFX epic #856

## Question

What value does port 0CC0 read on each console revision, and how wide are the latches at 0C00 and 0C40?

## Why it matters

Firmware or an interrupt handler may branch on the version or restore a latched AR value.

## What the references say

- The pinned reference returns 0 for the version and keeps every written bit in the latches.
- The board manual defines a 4-bit version field, and says an AR value of 13 reads back as 03 from a latch (`official`).
- PCFXemu reports a console reading 0001 from 0CC0 (`hw-measured`, one project).

## How it could be settled

Read the three ports on several consoles.

## Current implementation choice

Follow the reference: version reads 0, latches keep the full value.
