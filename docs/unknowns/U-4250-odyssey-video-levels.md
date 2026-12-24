---
system: odyssey
component: "summer"
question: "What are the luminance levels of the background and of each spot, and do overlapping spots get brighter?"
impact: low
impact_note: "picture and the light the rifle sees"
filed_from: "[Odyssey hardware inventory](../research/odyssey/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4250 — Video levels

- **Question** — What are the luminance levels of the background and of each spot, and do overlapping spots get brighter? The manual describes white spots on a dark grey background and marks the four summer input resistors as wire links. An early design used resistors there.
- **Why it matters** — The grey background is what lights a screen overlay. The levels also feed the rifle model.
- **What the references say** — Service manual 6500-2 and 6500-8 (`official`); hardware write-up on the summer straps (`single-source`).
- **How it could be settled** — A composite capture of a real unit.
- **Current implementation choice** — The video output is a list of spans with one of three levels (sync, background, spot). Overlap does not add. The session shows them as black, `#404040` and white (ADR-0047 §9).
