---
system: pippin
component: "Pippin video"
question: "What are the dot clocks, line and frame totals and active windows of the VGA, NTSC and PAL outputs?"
impact: high
impact_note: "frame rate, blanking interrupt time, time base of the whole machine"
filed_from: "[Pippin board specification](../../crates/top-pippin/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5040 — Video timing

- **Question** — What are the dot clocks, line and frame totals and active windows of the VGA, NTSC and PAL outputs?
- **Why it matters** — Frame rate, blanking interrupt time, time base of the whole machine.
- **What the references say** — Secondary sources give 640x480 and the three outputs. The broadcast standards fix lines per frame and field rates only.
- **How it could be settled** — Research ticket R-CLK; measurements published by owners.
- **Current implementation choice** — `TvStandard` carries the standard line counts and field rates. No dot clock is chosen.
