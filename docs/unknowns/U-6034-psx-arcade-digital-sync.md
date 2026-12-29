---
system: arcade
component: "GX894 playback counters"
question: "When do frame and DAC counters advance, latch and restart during pause or starvation on different FPGA revisions?"
impact: high
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6034 — GX894 playback counters

- **Question** — When do frame and DAC counters advance, latch and restart during pause or starvation on different FPGA revisions?
- **Why it matters** — Rhythm input, lights and audio can disagree even with correct decoded samples.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. K 1001–1055,1092–1096,3814–3834 distinguishes frame sync, play request and sample clocks. R 81–131 estimates elapsed samples and treats Solo separately.
- **How it could be settled** — Feed authored silence and impulses. Capture request, frame sync, LRCK and counter reads across pause, starvation, split reads, resets and first valid data. Compare FPGA revisions.
- **Current implementation choice** — No driver yet. Keep integer clock phase and separate frame and sample counters. Qualify revisions independently before claiming synchronization.
