---
system: gamecom
component: "SM8521 sound generator"
question: "What sequence does the noise channel produce, and how do its period and volume registers act on it?"
impact: medium
impact_note: "percussion and effects that use the noise channel are missing"
filed_from: "[Game.com research note](../research/gamecom/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4441 — Noise channel

- **Question** — What sequence does the noise channel produce, and how do its period and volume registers act on it?
- **Why it matters** — Titles that use the channel lose those effects.
- **What the references say** — Sharp's SM8521 data sheet (p. 41) calls the channel pseudo-noise, a rectangular wave at random, whose highest frequency is the main clock divided by the 12-bit time constant. It has the level register of the wave channels. The sequence is not given. MAME (commit `43299ee947b3`) produces no sound for it, and the Furnace tracker uses a sequence that it marks as invented.
- **How it could be settled** — A recording of a console with the channel running alone at a slow constant.
- **Current implementation choice** — The registers keep their values and the channel is silent.
