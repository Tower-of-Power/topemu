---
system: dc
component: "PowerVR2 renderer"
question: "How long does a render take from the start-render write to each end-of-render interrupt?"
impact: medium
impact_note: "frame pacing of programs that wait for the end-of-render interrupt"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5228 — PowerVR2: render duration

- **Question** — The delay from the start-render write to the end-of-ISP, end-of-TSP and end-of-video interrupts as a function of the scene (tiles, lists, fragments), and whether a second start-render during a render is queued, ignored or restarts.
- **Why it matters** — Programs pace themselves on these interrupts, and a render that ends too early or too late changes which frame is shown.
- **What the references say** — The system architecture document names the three interrupts, not their timing. It says that a start before the end-of-TSP interrupt needs a CORE reset (§8.4.2), not what happens without one.
- **Reference timing** — [R-03](../research/dc/pvr2.md#render-duration) pins Flycast's estimate (`single-source`). It schedules one deadline for all three interrupts based on TA byte count, in SH-4 cycles. A second request replaces the deadline. The offline picture reference has no cycle model.
- **How it could be settled** — Time all three interrupts on a console, varying tile count independently of TA byte count. Repeat with a second start before TSP completion.
- **Current implementation choice** — `top-machine-dc` ends all three stages after 1,024 bus clocks for each entry of the region array, one pixel per clock. The pixels are in memory from the start on. A start before the end of the TSP does nothing. A CORE reset ends the render without interrupts.
