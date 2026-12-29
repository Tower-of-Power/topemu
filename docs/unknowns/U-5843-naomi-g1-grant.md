---
system: arcade
component: "NAOMI G1 arbitration"
question: "At what edges do PIO, cartridge DMA and optional communication DMA acquire and release G1?"
impact: high
impact_note: "Polling loops, DMA completion and link contention"
filed_from: "[NAOMI hardware research](../research/naomi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5843 — NAOMI G1 arbitration

## Question

At what edges do PIO, cartridge DMA and optional communication DMA acquire and
release G1?

## Why it matters

A prematurely visible burst can release a polling loop while the endpoint
still owns G1. Link traffic can expose a tie that a standalone cartridge never
encounters.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[B 30–48] reports mutually exclusive modes. [G 117–166] moves bytes before an
estimated completion. [L 4–16,399–411] leaves G1 service incomplete.

## How it could be settled

Capture chip selects, read strobes and completion against SH-4 timer reads.
Sweep timing register values and interleave a comm request, RAM observer and
PIO poll at every burst boundary. Record first and last visibility and
cancellation.

## Current implementation choice

No NAOMI driver exists at filing. Use one saved owner and account per burst.
Treat 50 ns per byte as a reference estimate only.
