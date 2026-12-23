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

- **Question** — What sets and clears each flip-flop (coincidences, RESET of each player, wall), and in which state do they come up at power-on? The block diagram routes RESET of both players to the ball flip-flop. The role of card pins 11 and 17 at the ball flip-flop, and of pins 9 and 38 at the reset contacts, is not settled.
- **Why it matters** — The serve direction after RESET, the bounce on the wall with cards 8 and 11, and the state after power-on (a card insertion) depend on it.
- **What the references say** — Service manual Figure 1 and the flip-flop schematic (`official` for the existence of the paths, `inferred` for the roles).
- **How it could be settled** — Trace of the flip-flop module pins on the large schematic; a real unit for the power-on state, which may be random.
- **Current implementation choice** — Both flip-flops are plain set/clear latches with named inputs. The card decides which input a coincidence reaches. The power-on state is a parameter of the power-on record, not a constant.
