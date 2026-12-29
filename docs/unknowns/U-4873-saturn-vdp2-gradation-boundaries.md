---
system: saturn
component: "VDP2 gradation"
question: "Which samples and second-image ratio does gradation use at boundaries?"
impact: low
impact_note: "first two dots, transparent edges and second-image ratio selection"
filed_from: "[VDP2](../../crates/top-vdp2/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4873 — VDP2 gradation boundaries

- **Question** — What enters the horizontal filter before dot zero and
  when a selected layer has transparent dots? If the selected layer wins,
  does its filtered copy also supply the second-image ratio?
- **Why it matters** — The first two visible dots depend on the filter's
  history. Selecting the second ratio can change the entire shaded area.
- **What the references say** — Sega ST-058-R2-060194, printed pp. 235,
  238–241 (official), places the filtered colour second, warns against
  transparent dots and gives no initial history or explicit ratio example.
  [R-06, M9](../research/saturn/vdp2.md#form-the-second-colour) reports
  repetition of the leftmost sample and truncation at each average
  (single-source Mednafen).
- **How it could be settled** — Capture RGB at the start of a line with
  distinct first and last dots, then just after a transparent run with
  a non-black palette entry zero. Repeat with the selected layer first
  and second and set the two ratios to opposite extremes.
- **Current implementation choice** — Repeat the first sample, filter
  the decoded layer before priority and use the selected layer's ratio
  with its filtered colour. Transparent samples supply their decoded
  colours to the history but cannot win priority.
