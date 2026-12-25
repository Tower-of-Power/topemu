---
system: psx
component: "GTE perspective transformation"
question: "Does RTPT run the depth-cue step for every vector or only for the last?"
impact: low
impact_note: "the MAC0 flags after RTPT"
filed_from: "[GTE specification](../../crates/top-gte/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4511 — Depth cue in RTPT

- **Question** — Does RTPT run the depth-cue step (MAC0, IR0 and their flags) for every vector or only for the last?
- **Why it matters** — MAC0 and IR0 end the same either way. FLAG keeps an overflow or a saturation that only an earlier vector caused.
- **What the references say** — The community hardware specification describes RTPT as RTPS repeated for three vectors without saying which steps repeat (`doc (psx-spx)`).
- **How it could be settled** — Run RTPT on hardware with a first vector whose depth-cue result saturates and a last one whose result does not, and read FLAG.
- **Current implementation choice** — The step runs for the last vector only.
