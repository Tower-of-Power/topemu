---
system: coleco
component: "hand controller"
question: "Are the stick directions Up, Right, Down, Left on D0 to D3, or the reverse?"
impact: low
impact_note: "every title, if wrong"
filed_from: "[top-coleco](../../crates/top-coleco/src/controller.rs) (ColecoVision skeleton)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4010 — Direction bit order against a hardware read

- **Question** — Are the stick directions Up, Right, Down, Left on D0 to D3, or the reverse?
- **Why it matters** — A wrong order swaps directions in every game, so it would be seen at once; the entry exists because two documents disagree.
- **What the references say** — A trace of the logic board redraw gives Up on D0. The keypad table of the same second-hand manual that lists the reverse order agrees with the trace.
- **How it could be settled** — One port read on hardware, or the first game run.
- **Current implementation choice** — Up, Right, Down, Left on D0 to D3.
