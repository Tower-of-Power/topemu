---
system: jag
component: "Presentation enhancements"
question: "Which source row belongs to a position between two output lines of a vertically scaled object?"
impact: low
impact_note: "vertical placement of an enhanced picture only"
filed_from: "[Jaguar presentation enhancements](../research/jag-presentation-enhancements.md) (issue #809)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3821 — Source row between two lines of a scaled object

- **Question** — What source position does the vertical remainder stand for between two output lines?
- **Why it matters** — A finer renderer has to choose a row for each extra line. A wrong phase moves the sprite by part of a line against unscaled objects.
- **What the references say** — The [Object Processor specification](../../crates/top-tom/src/op.rs), note 4, subtracts 32 from the remainder on each line and steps to a new row while it is negative (`official` for the fields, `single-source` for the step rule). With a scale of one and a remainder of zero, half a line is already enough to step. Dividing the subtraction therefore moves an unscaled picture. The hardware never evaluates such a position, so no measurement can answer this directly.
- **How it could be settled** — Collect the starting remainders that software writes. Compare the candidate phases on numbered source rows, at several scales, for alignment with an unscaled object.
- **Current implementation choice** — The enhanced renderer subdivides the integer row advance selected by the native remainder. At sample `y` of `S` it takes row `floor(y × advance / S)`, limited to the remaining image height. Advances of zero or one hold the native row. This is a presentation convention tested on numbered rows in `crates/top-enhance/src/jag.rs`. Alignment across released software remains unmeasured.
