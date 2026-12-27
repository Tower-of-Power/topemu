---
system: intv
component: "ECS keyboard matrices"
question: "Which column carries C6, and what levels do the ECS ports sense in reverse scans and with conflicting drivers?"
impact: medium
impact_note: "highest music key and simultaneous computer keyboard presses"
filed_from: "[ECS keyboards](../../crates/top-intv/src/ecs/keyboard.rs) (#2861)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4317 — ECS keyboard contacts and scan direction

- **Question** — Does the highest C close A6 to B0 or B7? Do diodes isolate every music key? Which level wins when two computer keys connect one input to opposite outputs?
- **Why it matters** — A game may miss a note, lose a modifier or detect a different chord.
- **Evidence** — References 3 and 4 in the [matrix specification](../../crates/top-intv/src/ecs/keyboard.rs) place music key 48 at A6/B0 and describe diode isolation and high-dominant contention. Reference 5 puts C6 at A6/B7 and combines the selected rows without accounting for the opposing drivers. Both agree on the other 48 notes and the computer contacts. No physical measurement of these paths is available here.
- **Measurement** — With the music keyboard unplugged, measure continuity in both directions for each key, especially C6. Probe the port levels during a forward scan. Repeat with the computer keyboard, holding Left and comma together while selecting A0, A1 and then both. Compare a reverse scan with the same contacts. Check idle levels with both ports configured as inputs.
- **Current choice** — Follow jzIntv (plan D2, single-source). C6 uses B0. Music keys conduct only in the forward scan. A computer sense line shared by high and low outputs reads high. Undriven inputs read high. Output readback uses the AY latch, with no electrical model of two outputs shorted together.
