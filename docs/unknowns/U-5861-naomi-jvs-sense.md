---
system: arcade
component: "NAOMI JVS chain"
question: "How long do address sense, bus turnaround and recovery take after reset or a truncated frame?"
impact: medium
impact_note: "Multiple I/O nodes, retries and hot disconnects"
filed_from: "[NAOMI hardware research](../research/naomi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5861 — NAOMI JVS chain

## Question

How long do address sense, bus turnaround and recovery take after reset or a
truncated frame?

## Why it matters

Two devices may claim the same address after a retry, or a stale byte may be
reported as a second node's reply.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[JD 40–105] models logical assignment. [JH 43–72,117–158] handles framing and
[I 332–373] exposes status without measuring line turnaround. The sense port
of the MIE is `single-source` too: [I 370–373] reads `8D` with no device, `8C`
while a device has no address and `8E` when all have one. Flycast has no such
port. It reports the chain in a status byte of its high-level reply, which
cannot confirm these values.

## How it could be settled

Trace TX enable, differential data and upstream and downstream sense with two
named I/O revisions. Send two resets, assign addresses, truncate at an escape
and retry at increasing gaps. Include disconnect between polls.

## Current implementation choice

Each node has its own parser, address and sense state. The MIE model reads the
three sense values above at port `91`. Each byte takes its time on the line at
115,200 bit/s, in both directions. The turnaround starts after the last byte of
the request or the edge that turns the driver off, whichever is later.
Turnaround and timeout are fixed inputs.
