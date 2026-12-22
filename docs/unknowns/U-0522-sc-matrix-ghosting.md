---
system: sg1000 / sc3000
component: "SC keyboard matrix"
question: "Which multi-contact combinations produce phantom keys and pad inputs?"
impact: unrated
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0522 · Which multi-contact combinations produce phantom keys and pad inputs?

**Why it matters.** Games accepting two directions, a modifier and a letter can observe a fourth switch.

**Evidence.** [MacDonald](https://github.com/franckverrot/EmulationResources/blob/master/consoles/sms-gg/Sega%20SC-3000%20hardware%20notes.txt) §5 observed false closures including row 7 (`hw-measured` for the symptom). Sega’s SC service manual fig. 4 gives contact positions (`official`), without a truth table for simultaneous closures.

**How to settle it.** Hold three corners of rectangles with and without modifiers and joystick contacts. Scan every row and record A/B on SC-3000, H and SK-1100 separately.

**Current choice.** Use documented contacts for single-key tests. Multi-contact results beyond known closures are unknown. Stage 1 only. No implementation or hack introduced.
