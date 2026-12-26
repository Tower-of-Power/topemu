---
system: arcade / cps_changer
component: "CPS-1 Audio timing"
question: "What are the measured latch, SS, analogue mix and Dash handshake timings?"
impact: medium
impact_note: "Sound synchronisation, pitch and stereo playback"
filed_from: "[CPS-1 research](../research/cps1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5620 — CPS-1 Audio timing

## Question

What are the measured latch, SS, analogue mix and Dash handshake timings?

## Why it matters

An early read can lose a sound command. Incorrect SS timing changes sample pitch.

## What the references say

See the [CPS-1 source key](../research/cps1/README.md#references).
Section 9, [D 290–312, 3966–3979, 4025–4029], [O 164–170] and [Q 10–26] (single-source). The
Dash interrupt rate comes from another system. Divider changes, coincident accesses,
unpopulated banks, ready latency and analogue gains need direct evidence.

## How it could be settled

Timestamp CPU strobes, timer IRQ, SS and ADPCM output around a command and a rate change.
Measure isolated FM and sample levels. On Dash separately count Z80 interrupts and time
command-to-ready transitions and invalid bank reads.

## Current implementation choice

No driver yet. Use rational chip clocks and keep external timing assumptions in each board
profile.
