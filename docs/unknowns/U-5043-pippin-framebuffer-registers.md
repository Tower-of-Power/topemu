---
system: pippin
component: "Pippin video"
question: "Which registers hold the frame-buffer address, the row length and the pixel depth?"
impact: high
impact_note: "the first picture"
filed_from: "[Pippin board specification](../../crates/top-pippin/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5043 — Frame-buffer registers

- **Question** — Which registers hold the frame-buffer address, the row length and the pixel depth?
- **Why it matters** — The first picture.
- **What the references say** — Not stated in what was read. The frame buffer is 1 MB of main memory.
- **How it could be settled** — Research ticket R-MAP.
- **Current implementation choice** — `video::scan_out_line` takes the offset and depth as arguments.
