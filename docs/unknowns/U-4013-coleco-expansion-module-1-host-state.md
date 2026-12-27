---
system: coleco
component: "Expansion Module #1"
question: "While the 2600 adapter runs, is the console processor held, and where does the adapter take its clock from?"
impact: low
impact_note: "only the optional adapter ticket"
filed_from: "[top-coleco](../../crates/top-coleco/src/lib.rs) (issue #2818)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4013 — Console state while Expansion Module #1 runs

- **Question** — While the 2600 adapter runs, is the console processor held, and where does the adapter take its clock from?
- **Why it matters** — It decides what the console side must keep running when the adapter is a hosted machine.
- **What the references say** — The owner's documents describe a switch that hands picture and sound to the adapter. No source read says what the console processor does meanwhile. It cannot be seen from a 2600 program.
- **How it could be settled** — A schematic of the adapter, or a probe on the expansion connector.
- **Current implementation choice** — Keep the console at its cold cut while the switch selects the adapter. Run only the adapter, using the matching 2600 television clock ([U-4016](U-4016-coleco-em1-jacks-and-regions.md)). The electrical level of the Z80 reset line remains unverified.
