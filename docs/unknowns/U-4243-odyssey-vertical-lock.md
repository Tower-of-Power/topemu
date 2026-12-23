---
system: odyssey
component: "sync generators"
question: "Is the vertical oscillator locked to the horizontal one, and how many lines does a field have on each board run?"
impact: medium
impact_note: "picture stability and the frame contract with the front end"
filed_from: "[Odyssey hardware inventory](../research/odyssey/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4243 — Vertical lock

- **Question** — Is the vertical oscillator locked to the horizontal one, and how many lines does a field have on each board run? The BLAK schematic shows two independent RC oscillators. The BK12 schematic adds a small network between them (R60, D9, C22, D10).
- **Why it matters** — With free oscillators the line count per field is not an integer and drifts; the vertical edges of a spot then move against the line structure from field to field. A locked pair gives a steady 262-line picture.
- **What the references say** — Service manual: 15,734 Hz and 60 Hz, which is about 262.2 lines (`official` frequencies, `inferred` ratio). Reading of the BK12 schematic (`inferred`, low).
- **How it could be settled** — Capture of a BLAK and of a BK12 unit over several seconds; or a simulation of the BK12 network.
- **Current implementation choice** — The default profile runs the vertical period as exactly 262 line periods. A free-running profile keeps two independent integer periods and is offered as a board option.
