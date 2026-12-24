---
system: odyssey
component: "flip-flops and RESET"
question: "What sets and clears each flip-flop (coincidences, RESET of each player, wall), and in which state do they come up at power-on?"
impact: high
impact_note: "serve, bounce and first frame after a card is inserted"
filed_from: "[Odyssey hardware inventory](../research/odyssey/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4246 — Flip flop triggers and serve

- **Question** — In which state do the flip-flops come up at power-on, and what does a flip-flop do while both players hold RESET? The trigger inputs and the RESET contacts themselves are read from the schematic.
- **Why it matters** — The direction of the ball after a card is inserted, before anyone serves.
- **What the references say** — Sheets 6500-9 and 6500-10 (`inferred` from the drawing): a pulse on module pin 3 drives the output high and one on pin 5 drives it low; RESET grounds an input and lets the other side take over. Player 1 grounds pin 3 of the English flip-flop and player 2 grounds pin 5. On cards 8 and 11 player 1 grounds pin 5 of the ball flip-flop and player 2 grounds pin 3. With both inputs grounded neither lower transistor conducts and the output is not defined. Nothing on the sheet favours one state at power-on.
- **How it could be settled** — A real unit: insert a card many times and note the direction; hold both buttons and watch the ball.
- **Current implementation choice** — Pulses and RESET as read. When both inputs are pulsed on one line, the pulse that ends last decides. With both buttons held the state stays. The power-on state is a parameter of the power-on record, not a constant.
