---
system: md
component: "Activator 3-button mode"
question: "What selects the 3-button mode of the Activator, and how fast is its rapid fire?"
impact: low
impact_note: "ordinary games played on the ring"
filed_from: "[Activator specification](../../crates/top-io/src/activator.rs) (issue #158)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3656 — Activator 3-button mode

- **Question** — When does the ring answer as a 3-button pad instead of with its own protocol? Do
  the low beams of panels 3 and 7 add button B, what is the rapid-fire rate, and does A stay
  pressed while panels 4 and 6 together give Start?
- **Why it matters** — It decides how every ordinary game behaves with the ring.
- **What the references say** — The two official guides document the mode and its buttons, and
  disagree on the low beams of panels 3 and 7 (`official`). Protocol notes by an emulator author
  say that the level of D0 driven by the console selects the ring's own protocol (`single-source`).
  Forum notes suspect a time threshold.
- **How it could be settled** — Log a real unit with a 3-button game and a sixteen-sensor game, and
  change the direction and level of D0 step by step. Measure the rapid fire on the same setup.
- **Current implementation choice** — The ring is a pad while D0 is a console input, and speaks its
  own protocol while D0 is an output. The low beams of panels 3 and 7 add B. Panels 4 and 6
  together press A and Start. There is no rapid fire: the button stays held.
