---
system: arcade
component: "Atomiswave JAMMA bridge replies"
question: "What controller identities, condition bytes and reset delays does the bridge produce, including Service, Test and Tilt?"
impact: high
filed_from: "[Sammy Atomiswave hardware research](../research/atomiswave/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5920 — JAMMA bridge replies

## Question

What controller identities, condition bytes and reset delays does the bridge
produce, including Service, Test and Tilt?

## Why it matters

A retail pad can discard cabinet bits before the BIOS sees them.

## What the references say

S pp. 5,10–12 (official) shows five buttons and one Service pin. M 642–704
includes extra controls. F9 and F10 specify an AW controller profile.

See the [source key](../research/atomiswave/README.md#9-references).
M, C, G, F and W are `single-source` where cited.

## How it could be settled

Capture port enumeration and conditions for one pin at a time, including Tilt,
both players and SW-2 entry. Correlate board traces with descriptors and the
live I/O screen.

## Current implementation choice

No driver yet. Use §5's five-button mask, port 0 system switches and separate chute register.
Keep unconfirmed extra inputs released.
