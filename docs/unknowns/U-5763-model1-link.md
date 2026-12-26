---
system: arcade
component: "Model 1 Optical link"
question: "Which comm Z80 clock, DMA timing and optical framing apply to each cabinet?"
impact: medium
filed_from: "[Sega Model 1 hardware research](../research/model1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5763 — Optical link

## Question

Which comm Z80 clock, DMA timing and optical framing apply to each cabinet?

## Why it matters

Racing and Wing War cabinets must discover peers and retain synchronisation.

## What the references say

**Documented**, `single-source` [references](../research/model1/README.md#references).
[D 407–453] reports 4 MHz. [L 27–37, 63–125, 219–318] reports 8 MHz with a link
controller, DMA and vertical interrupt.

## How it could be settled

Record oscillator and Z80 pins by revision, then capture two boards from reset through
discovery, missing peer, reconnect and a simultaneous DMA and vertical event.

## Current implementation choice

No driver yet. Separate local reset and flag handling from the optional link. Require
timestamped traces before enabling peers.
