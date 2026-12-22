---
system: snes
component: "XBAND keyboard timing"
question: "Which clock/latch edges, delays and partial transactions govern real keyboard reads?"
impact: medium
impact_note: key events can be dropped, repeated or shifted
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3065 — What clocks and consumes a SNES XBAND keyboard packet?

- **System** — Super NES / Super Famicom XBAND.
- **Impact** — medium — key events can be dropped, repeated or shifted.
- **Source keys and contract** — [S-SNES-XBAND](../../crates/top-core/src/snes/xband.rs).
  Official Controller Port 2 installation and the Fullsnes USA BIOS polling sequence.

## Question

Is STB or a normal 16-clock poll needed before the IOBIT handshake, what controls the first data pair, and when are scancode bytes committed to removal?

## Why it matters

A correct scancode table will still fail if the CPU and keyboard disagree on the first pair or a short ID probe drains the queue.

## What the references say

The official manual specifies Controller Port 2. Fullsnes (single-source, nocash) describes an active-low pair read from $4017, ID $78, count and scancode payload, with an IOBIT change during the ID and preserved bytes on an ID-only probe. The electrical edge and setup interval are uncertain.

## How it could be settled

Trace STB, clock, IOBIT and both data pins on a retail keyboard while varying lead-in clocks, turnaround and inter-pair gaps. Interrupt the transaction at the ID, count and halfway through a byte, then compare the next scan. Repeat while toggling Caps Lock.

## Current implementation choice

Stage 1 only. Use the observed firmware transaction as the fixture contract and leave unobserved timing limits and overflow behavior open.
