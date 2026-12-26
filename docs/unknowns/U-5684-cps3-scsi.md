---
system: arcade
component: "CPS-3 SCSI installation"
question: "Which controller signals, target responses, sector layouts and transfer times does the original installer require?"
impact: high
impact_note: "Wrong phase transitions or an early interrupt can stall an otherwise valid installation."
filed_from: "[CPS-3 research](../research/cps3/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5684 — CPS-3 SCSI installation

## Question

Which controller signals, target responses, sector layouts and transfer times does the original installer require?

## Why it matters

Wrong phase transitions or an early interrupt can stall an otherwise valid installation.

## What the references say

See the [CPS-3 source key](../research/cps3/README.md#references).
[D 190–207, 296, 311–312, 2163, 2481–2483] (single-source) names a 4× drive and models two SCSI IDs. [W 497–663] and [L 35–90] support the register interface. Neither establishes the board clock, DREQ or target profile.

## How it could be settled

Record phase edges, controller status, IRQ, DREQ, command names, counts and timing for cold install, cancel, restart and missing disc. Compare track metadata and header digests by revision without retaining payloads.

## Current implementation choice

No driver yet. Use a separate initiator and a provisional asynchronous target profile. Do not declare a drive or unsupported track layout compatible on header identity alone.
