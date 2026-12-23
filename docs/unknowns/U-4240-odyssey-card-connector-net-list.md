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
- **What the references say** — Service manual 6500, sheets 6500-8 to 6500-13 (`official` for the labelled pins). Two readings of the scans made for the research note agree on most pins (`inferred`); pins 9, 11, 15, 17 and 38 are low confidence and pin 7 was not traced. One reading says card 3 shows no wall; a hardware write-up says a centred line (`single-source`).
- **How it could be settled** — Trace the large single-sheet BLAK schematic and the BK12 sheets pin by pin and write the net list as a table; confirm with a continuity test on a real master board, and with a capture of each card on a real console.
- **Current implementation choice** — `top-odyssey` stores the link sets as data and names only the pins of the research table. A pin without an established function is `PinFunction::Untraced`, and the card effects that depend on it are not derived.
