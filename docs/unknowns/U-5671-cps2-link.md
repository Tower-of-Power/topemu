---
system: arcade
component: "CPS-2 Tournament adapter"
question: "Which strap or strobe selects expansion RAM, and what are the link bit timing and simultaneous-transmit behaviour?"
impact: medium
impact_note: "Tournament Battle discovery and score storage"
filed_from: "[CPS-2 research](../research/cps2/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5671 — CPS-2 Tournament adapter

## Question

Which strap or strobe selects expansion RAM, and what are the link bit timing and
simultaneous-transmit behaviour?

## Why it matters

Reporting an absent adapter can make a cabinet wait for peers. Advertising RAM changes the
storage path.

## What the references say

See the [CPS-2 source key](../research/cps2/README.md#references).
[D 1239–1248, 1343–1345, 1364–1371] maps RAM regardless of readback and leaves 664000
unexplained. [L 5–58, 566–599, 707–720] describes a traced routing circuit but models
communication at a higher level. Bit timing and collisions are unverified.

## How it could be settled

Compare selects with and without the adapter, monitor 664000 and sample both serial
directions during discovery. Measure both clock selections, loopback and coincident
transmissions with known chain positions.

## Current implementation choice

Proposed for the first driver. Advertise neither option on baseline cabinets. Keep the
optional map separate, retain 664000 as a word in the adapter comparison and defer linked
play until timing can be replayed deterministically.
