---
system: arcade
component: "NAOMI 315-6146 MIE"
question: "Which instruction timings, buffer transitions and reset acknowledgement determine the Maple reply deadline?"
impact: high
impact_note: "Early BIOS discovery and intermittent JVS timeouts"
filed_from: "[NAOMI hardware research](../research/naomi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5860 — NAOMI 315-6146 MIE

## Question

Which instruction timings, buffer transitions and reset acknowledgement
determine the Maple reply deadline?

## Why it matters

Early boot programs can time out before the cabinet is detected. A faster CPU
can hide a missing buffer interrupt in one transaction and break another.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[N 3035–3045] reports inconsistent effective Z80 speeds and a faster
compatibility setting. [I 129–179,375–381] substitutes fixed delays and
questions reset clearing.

## How it could be settled

Timestamp Maple RX, IRQ, GPIO, UART and reply edges during short, continued
and reset transactions. Compare instruction mixes and vary host timeout.
Identify firmware by digest and record oscillator markings.

## Current implementation choice

The MIE model uses Z80 semantics at 16 MHz and a fixed 20 µs for each receive,
reset and reply part. The NAOMI driver runs it on one grid with the SH-4. Keep
the delay and rate as comparison inputs, without a BIOS-dependent speed change.
The Sega program runs at this rate. Its timing against a board is not checked.
The Maple host gets each part of a reply at its end and starts its timeout again
there (U-5271).
