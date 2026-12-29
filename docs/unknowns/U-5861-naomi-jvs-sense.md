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
[I 332–373] exposes status without measuring line turnaround.

## How it could be settled

Trace TX enable, differential data and upstream and downstream sense with two
named I/O revisions. Send two resets, assign addresses, truncate at an escape
and retry at increasing gaps. Include disconnect between polls.

## Current implementation choice

No NAOMI driver exists at filing. Keep a per-node parser, sense state and
serial phase. Use the documented comparison order for valid frames.
