---
system: dc
component: "Maple special controllers"
question: "Which identification fields, Twin Stick mask, fishing sensor scales and maraca hand assignments do retail units report?"
impact: low
impact_note: "three peripherals, a handful of titles"
filed_from: "[Maple research](../research/dc/maple.md) (#2908)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5272 — Maple special controllers: condition formats

- **Question** — Function definition words, identification strings and the meaning of each analogue byte for the fishing controller (reel, motion sensor), the maracas controller (position of each maraca, shake switches) and the twin stick.
- **Why it matters** — Titles identify these devices by their status block and read axes the standard controller does not have.
- **What the references say** — [R-06, references 17 and 18](../research/dc/maple.md#controllers-and-other-conditions). KOS and Flycast agree on the rod and maracas capability masks (`consensus`). The Twin Stick differs on C and Z. The product strings, motion axes and shake assignments are Flycast leads (`single-source`).
- **How it could be settled** — Record device and extended status by model. Poll each switch separately, including both stick triggers. Hold the rod still, turn the reel at known speeds, then tilt each axis independently. Move one maraca at a time through known positions, shake at rest and interrupt tracking for one hand.
- **Current implementation choice** — No special controller model yet.
