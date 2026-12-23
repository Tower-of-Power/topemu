---
system: 3do
component: "Presentation enhancements"
question: "What part of the displayed picture is drawn by CELs, and how often do CELs read a frame buffer as their source?"
impact: low
impact_note: "decides whether higher CEL resolution is worth building"
filed_from: "[3DO presentation enhancements](../research/tdo-presentation-enhancements.md) (issue #907)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3825 — Share of the picture drawn by CELs

- **Question** — What part of the displayed pixels was last written by a CEL, and what part by the CPU, DMA or a page copy? How many CELs use a frame buffer as their source? How many use point fill?
- **Why it matters** — Only pixels drawn by a CEL can be drawn finer. CELs that read a frame buffer lose detail unless the renderer follows its own pixels.
- **What the references say** — The [MADAM specification](../../crates/top-madam/src/lib.rs), notes 1, 5 and 9, and the [VRAM page transfers](../../crates/top-madam/src/sport.rs) define the paths (`official`). It does not say how software uses them, and no survey exists in this repository.
- **How it could be settled** — Add counters to the capture and run recorded sessions. Report the last writer of each displayed pixel for each program.
- **Current implementation choice** — None. No enhancement exists.
