---
system: arcade
component: "NAOMI Optical comm board"
question: "Which events clock the 68000, swap communication banks and generate local and host interrupts on the optical link?"
impact: high
impact_note: "Node discovery, packet loss and synchronised play"
filed_from: "[NAOMI hardware research](../research/naomi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5881 — NAOMI Optical comm board

## Question

Which events clock the 68000, swap communication banks and generate local and
host interrupts on the optical link?

## Why it matters

A false completion can swap buffers while the transmitter still owns them. A
second station may then miss discovery or consume a partial packet.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[L 4–16,61–78,102–127,201–225] leaves the CPU rate and interrupt sources
provisional. [FL 249–303] models DMA and vertical callbacks without proving a
physical token cadence.

## How it could be settled

On two identified boards correlate oscillator, bus grants, IRQ lines and
optical TX/RX against vertical sync. Vary packet length, delay one node and
interrupt a frame. Compare bank selection on both sides.

## Current implementation choice

No NAOMI driver exists at filing. Keep a separate 68000, local RAM, link phase
and completion queue. Use the two references as distinct trace comparisons.
