---
system: arcade
component: "NAOMI DIMM mailbox"
question: "Which side may set or clear each active-low request when the two CPUs write status together?"
impact: high
impact_note: "Lost interrupts and stuck boot handshakes"
filed_from: "[NAOMI hardware research](../research/naomi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5850 — NAOMI DIMM mailbox

## Question

Which side may set or clear each active-low request when the two CPUs write
status together?

## Why it matters

One writer may erase the other processor's pending request. Either side can
then wait indefinitely for an acknowledgement.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[D 51–68] questions host assertion of bit 8. [D 607–618,675–709] applies both
directions from each writer and detects a reset edge separately.

## How it could be settled

Drive opposite mailbox writes with two synthetic test programs. Vary their
separation around one bridge grant. Capture both interrupt pins, parameter
readback and reset, then repeat with one side held in reset.

## Current implementation choice

No NAOMI driver exists at filing. Compare against the bidirectional status
model. Keep per-side requests and bus ordering observable.
