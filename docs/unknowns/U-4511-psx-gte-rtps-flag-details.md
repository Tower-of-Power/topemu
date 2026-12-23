---
system: psx
component: "GTE perspective transformation"
question: "In RTPS and RTPT, how does the IR3 saturation flag combine with the lm bit, and does RTPT run the depth-cue step for every vector or only for the last?"
impact: medium
impact_note: "FLAG contents after the most used command"
filed_from: "[GTE specification](../../crates/top-gte/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4511 — GTE flag details of RTPS and RTPT

- **Question** — How does the IR3 saturation flag combine with the `lm` bit, and does RTPT run the depth-cue step (MAC0, IR0 and their flags) for every vector or only for the last?
- **Why it matters** — Software reads FLAG after these commands to reject geometry. A flag set or missed by an earlier vector changes that test.
- **What the references say** — The community hardware specification states that the IR3 flag is set only when the third sum shifted right by 12 leaves `-0x8000..=0x7fff`, and describes this for `sf` clear (`doc (psx-spx)`). It does not state the lower bound used with `lm` set. It describes RTPT as RTPS repeated for three vectors without saying which steps repeat.
- **How it could be settled** — The published GTE test programs with hardware results cover RTPS and RTPT with every `sf` and `lm` combination; compare FLAG, MAC0 and IR0 after each.
- **Current implementation choice** — The IR3 flag is decided against the signed range for every `lm`; IR3 itself saturates with `lm`. The depth-cue step runs for the last vector only.
