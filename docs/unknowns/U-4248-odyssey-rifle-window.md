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
- **What the references say** — Service manual 6500-15 and 6500-16: procedure, schematic, and the statement that a lamp extinguishes the target (`official`). A window of about 0.07 s is an RC estimate (`inferred`, low).
- **How it could be settled** — Circuit simulation of board 703520; a real rifle against a display of known luminance.
- **Current implementation choice** — The rifle model takes one input per trigger pull: the light the host reports for the aimed point, as a level. The threshold is a parameter with the bias trimmer of the manual as its meaning.
