---
system: odyssey
component: "game card connector"
question: "Which signal does each of the 44 card connector pins carry, and which pins has nobody traced with confidence?"
impact: high
impact_note: "every card effect is derived from it"
filed_from: "[Odyssey hardware inventory](../research/odyssey/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4240 — Card connector net list

- **Question** — Which signal does each of the 44 card connector pins carry, and which pins has nobody traced with confidence? The twelve link sets are printed in the service manual and are certain. The meaning of a link depends on what each pin carries, and only pins 2, 4, 6, 21, 25, 30, 31, 34, 35 and 36 carry a printed label.
- **Why it matters** — Which spots a card shows, where the wall stands and how tall it is, and what each coincidence does, all follow from the net list. A wrong pin makes a whole card behave wrongly.
- **What the references say** — Service manual 6500, sheets 6500-8 to 6500-13 (`official` for the labelled pins). Every pin the twelve cards use has been followed line by line across the BLAK sheets (`inferred`): 9, 15 and 38 are RESET contacts to ground, 11 and 17 are the ball flip-flop inputs, 10 and 16 are wall height and width resistors, and 1, 7 and 43 are printed as not connected. The BK12 sheets have not been followed in the same way. By this reading card 3 has no wall supply (pin 14) and shows no wall; a hardware write-up says a centred line (`single-source`).
- **How it could be settled** — A continuity test on a real master board, and a capture of card 3 on a real console. For BK12, the same trace of sheets 6500-11 to 6500-13.
- **Current implementation choice** — `top-odyssey` stores the link sets as data and derives the effects from the pins of the BLAK trace. The wall shift of pin 12, the thinner wall of pin 16 and the glide capacitors of pins 3 and 26 are known and not modelled yet.
