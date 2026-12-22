---
system: a7800
component: "Cartridge audio level and polarity against the TIA"
question: "How large is a cartridge POKEY against the TIA at the console audio node, with which polarity and frequency response?"
impact: medium
filed_from: "[S-A78-POKEY wiring specification](../../crates/top-core/src/a7800/sound.rs) (issue #585)"
---
# U-1836 — Cartridge audio level and polarity against the TIA

- System: `a7800`
- Component: audio mix
- Impact: **medium**

## Question

How large is a cartridge POKEY against the TIA at the console's audio node, with which relative polarity, and what response do the coupling capacitors and the RF modulator load give?

## Why it matters

The balance between music on the POKEY and effects on the TIA is audible in every such title, and decides whether the mix needs headroom.

## What the references say

- The console schematic C025231-001 Rev A couples the TIA through 18 kΩ and the external input through 6.8 kΩ, and the traced board C026461 adds 12 kΩ in series with POKEY AUD. Both pins have 1 kΩ pull-ups (period document). No source gives the two pin voltage swings.
- A7800@4dbf85ea routes TIA and each POKEY at unit gain (single-source, low).
- ProSystem and js7800 give one channel of each chip the same weight. The Atari7800 MiSTer core sums its own two scales.

See the [wiring specification](../../crates/top-core/src/a7800/sound.rs).

## How it could be settled

Record a test cartridge on hardware: one full-volume tone on the TIA, then the same tone on the POKEY, then both, at the composite or RF audio output.

## Current implementation choice

Unit gain on each source's full scale, both counted upward as volume, the sum halved and saturated.
