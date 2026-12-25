---
system: intv
component: "Hand controller"
question: "What does the controller port read when several membrane contacts close at once, beyond the simple OR of their patterns?"
impact: low
impact_note: "rare input combinations"
filed_from: "[hardware research](../research/intv/hardware.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4307 — Hand controller: hand controller multiple contacts

- **Question** — What does the controller port read when several membrane contacts close at once, beyond the simple OR of their patterns?
- **Why it matters** — Rare input combinations.
- **What the references say** — The Intellivision Wiki and a second controller write-up give the per-input patterns and state that combinations cannot be decoded uniquely. They do not describe partial contact or resistance effects. The assignment of the two bottom-button patterns to the left and right buttons, and the compass direction of the first disc pattern, were derived from pin tables and not confirmed by a second source.
- **How it could be settled** — Measure a controller's lines with known combinations held.
- **Current implementation choice** — The port value is the bitwise OR of the patterns of every closed contact, inverted.
