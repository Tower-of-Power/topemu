---
system: odyssey
component: "crowbar and gate matrix"
question: "For each card, which coincidence fires the crowbar, which spots does it extinguish, and how is the touch of the two players detected?"
impact: low
impact_note: "chase games, submarine, volleyball net and the rifle"
filed_from: "[Odyssey hardware inventory](../research/odyssey/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4247 — Crowbar map

- **Question** — For each card, which coincidence fires the crowbar, which spots does it extinguish, and how is the touch of the two players detected? The thyristor latches on a gate pulse and pulls down whatever the card links to its anode (pin 23). The gate matrix handles ball coincidences; the two-player coincidence appears to use the summer diodes and pin 33.
- **Why it matters** — It is the only "memory" of the console besides the flip-flops, and the outcome of several games.
- **What the references say** — Service manual 6500-7 (`official` for the function). Read from sheets 6500-8 to 6500-10 (`inferred`): pin 33 is the free end of a diode AND gate. Cards 4 and 12 join both player signals to it with the pull-up of pin 18 (the players touch). Card 5 joins it to gate matrix pin 3, the ball-and-player-2 gate. Card 7 joins pin 27 to the ball-and-wall output. Cards 9 and 10 have no trigger but the rifle. Pin 23 is the thyristor anode, and the spots linked to it go dark.
- **How it could be settled** — A capture of cards 4, 5, 7, 9, 10 and 12, which would also show how much overlap the gate needs.
- **Current implementation choice** — As read. One tick of overlap is enough. A custom card that joins pin 33 to something that is not one coincidence gets no trigger and sets a flag.
