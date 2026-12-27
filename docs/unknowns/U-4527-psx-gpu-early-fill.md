---
system: psx
component: graphics
question: "Where do displaced even columns land on GPU-0 fills of other widths and across the right edge?"
impact: low
impact_note: "fills whose starting column ends in hexadecimal F on the first boards"
filed_from: "[GPU note 5](../../crates/top-psx-gpu/src/lib.rs) (#2805)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4527 — Extent of the GPU-0 fill address fault

- **Question** — Does the even column of each pair always move one 16-pixel group forward, including at the end of a row?
- **Why it matters** — An unaligned clear can leave alternate columns untouched and reach the next image in video memory.
- **What the references say** — [PSX-SPX, GPU Versions](https://psx-spx.consoledev.net/graphicsprocessingunitgpu/#gpu-versions) shows 32 by 4 fills at x = 15 and 31 on the 160-pin chip. The even columns start 16 pixels late in both examples. Confidence is high for those footprints and lower for other widths and wrapping.
- **How it could be settled** — Prefill two neighbouring rows with a sentinel on PU-7, then read both back after fills at x = 15, 31 and 1023 with widths 1, 16, 17, 32, 33 and 1023. Repeat with the low nibble clear and on late PU-8.
- **Current implementation choice** — Shift the even columns of the rounded span by 16, wrapping within the same row. Keep the usual fill cost. GPU-2 ignores the low nibble.
