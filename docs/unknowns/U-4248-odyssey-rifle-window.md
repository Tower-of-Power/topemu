---
system: odyssey
component: "rifle accessory"
question: "How long is the window the trigger opens, what light level fires it, and how does that level relate to the spot and the background on a display?"
impact: medium
impact_note: "the four rifle games"
filed_from: "[Odyssey hardware inventory](../research/odyssey/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4248 — Rifle window

- **Question** — How long is the window the trigger opens, what light level fires it, and how does that level relate to the spot and the background on a display? The rifle is a light dependent resistor and three transistors. It has no connection to the raster timing.
- **Why it matters** — The emulated rifle needs a rule for "the sensor saw enough light": the level under the pointer over a short time, plus the documented fact that any bright source counts.
- **What the references say** — Service manual 6500-15 and 6500-16: procedure, schematic, and the statement that a lamp extinguishes the target (`official`). The window solved from C3 (4.7 µF), R9 (27 kΩ) and R10 (100 kΩ) is 15.9 ms, and C3 empties with 0.47 s between shots, which fits the two seconds the manual asks for (`inferred`, `tools/odyssey_derive.py --spread`). More light lowers the resistance of the cell and raises the output (`inferred` from the drawing). The light level itself is set by the trimmer R11 against the room, and the cell has no data sheet.
- **How it could be settled** — The window is settled as far as the parts go. The light level needs a real rifle against a display of known luminance.
- **Current implementation choice** — The rifle model takes one input per trigger pull: the light the host reports for the aimed point, as a level. The threshold is a parameter with the bias trimmer of the manual as its meaning.
