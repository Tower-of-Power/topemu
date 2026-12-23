---
system: odyssey
component: "crowbar and gate matrix"
question: "For each card, which coincidence fires the crowbar, which spots does it extinguish, and how is the touch of the two players detected?"
impact: medium
impact_note: "chase games, submarine, volleyball net and the rifle"
filed_from: "[Odyssey hardware inventory](../research/odyssey/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4247 — Crowbar map

- **Question** — For each card, which coincidence fires the crowbar, which spots does it extinguish, and how is the touch of the two players detected? The thyristor latches on a gate pulse and pulls down whatever the card links to its anode (pin 23). The gate matrix handles ball coincidences; the two-player coincidence appears to use the summer diodes and pin 33.
- **Why it matters** — It is the only "memory" of the console besides the flip-flops, and the outcome of several games.
- **What the references say** — Service manual 6500-7 (`official` for the function). The per-card table in the research note is read from the links (`inferred`).
- **How it could be settled** — The net list of U-4240, then a capture of cards 4, 5, 7, 9, 10 and 12.
- **Current implementation choice** — The crowbar is a latch with a victim mask taken from the links to pin 23 and a trigger set taken from the links to pins 27 and 33. Triggers through an untraced pin are not connected.
