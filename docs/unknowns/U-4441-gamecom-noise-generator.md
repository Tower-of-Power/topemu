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
- **What the references say** — MAME (commit `43299ee947b3`) stores the volume and period registers of the channel and produces no sound; its notes list the channel as not done. No other description was found.
- **How it could be settled** — The SM8521 datasheet, or a recording of a console with the channel running alone at a slow period.
- **Current implementation choice** — Nothing is implemented. The registers will be kept and the channel stays silent until the sequence is known.
